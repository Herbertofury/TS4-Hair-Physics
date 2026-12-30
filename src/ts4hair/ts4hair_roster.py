"""Read-only, bounded Live client outfit observations for the game thread.

A result can reject a proposed association. It never authorizes a renderer
write. Only the native owner can identify a current draw and pose.
"""
from collections import namedtuple
import operator
import threading


class Unavailable(ValueError):
    pass


def require(value):
    if not value:
        raise Unavailable('Missing or inconsistent client outfit evidence')


def number(value, lower=1, upper=(1 << 64) - 1):
    require(not isinstance(value, bool))
    n = operator.index(value)
    require(lower <= n <= upper)
    return n


Actor = namedtuple('Actor', 'sim actor form category index overridden parts')
Snapshot = namedtuple('Snapshot', 'zone revision actors')
Witness = namedtuple('Witness', 'actor part')


def read_actor(instance, infos, objects, hidden):
    sim = instance.sim_info
    sim_id = number(sim.id)
    actor_id = number(instance.id)
    require(infos.get(sim_id) is sim and objects.get(actor_id) is instance)
    require(sim.get_sim_instance(allow_hidden_flags=hidden) is instance)
    form = number(sim.current_occult_types, 0)
    category, index = sim.get_current_outfit()
    override = sim.appearance_tracker.appearance_override_sim_info
    client = sim._client_outfits
    require(client is (sim if override is None else override))
    outfit = client.get_outfit(category, index)
    parts = outfit.part_ids
    require(0 < len(parts) <= 512)
    ids = tuple(number(v) for v in parts)
    require(len(ids) == len(parts) and len(frozenset(ids)) == len(ids))
    actor = Actor(sim_id, actor_id, form, number(category, 0, 0xffffffff),
                  number(index, 0, 0xffffffff), override is not None, ids)
    return actor, instance, sim, client


class Observer:
    """Call on a lifecycle or wardrobe event, never a per-frame scan."""

    def __init__(self):
        self.thread = threading.get_ident()

    def _read(self, services, hidden, zone):
        require(services.current_zone() is zone and zone.is_zone_running is True and not zone.is_in_build_buy)
        infos = services.sim_info_manager()
        objects = services.object_manager()
        rows = {}
        owners = set()
        for instance in infos.instanced_sims_gen(allow_hidden_flags=hidden):
            row = read_actor(instance, infos, objects, hidden)
            actor = row[0]
            require(actor.actor not in rows and actor.sim not in owners and len(rows) < 256)
            rows[actor.actor] = row
            owners.add(actor.sim)
        # SimInfo and object-manager views must identify the same Live set.
        # Refuse hidden replacements and inconsistently removed actors.
        require(rows and len(objects) <= 100000)
        seen = set()
        for obj in objects.values():
            if obj.is_sim:
                key = number(obj.id)
                require(key not in seen and key in rows and rows[key][1] is obj)
                seen.add(key)
        require(seen == set(rows) and services.current_zone() is zone)
        return tuple(rows[key] for key in sorted(rows))

    def sample(self, services, hidden, revision):
        """Recheck identity, client override, form, outfit and all part IDs."""
        require(self.thread == threading.get_ident())
        zone = services.current_zone()
        require(zone is not None)
        zone_id = number(zone.id)
        before = self._read(services, hidden, zone)
        after = self._read(services, hidden, zone)
        require(len(before) == len(after) and services.current_zone() is zone and
                zone.id == zone_id and zone.is_zone_running is True and not zone.is_in_build_buy)
        for old, new in zip(before, after):
            require(old[0] == new[0] and all(a is b for a, b in zip(old[1:], new[1:])))
        return Snapshot(zone_id, number(revision), tuple(r[0] for r in after))


def candidates(snapshot, zone, revision, verified_parts):
    """Intersect a provider-verified GEOM/LOD reverse index with worn parts.

    The caller supplies only unambiguous effective CASP instance IDs. A
    shared asset can return several actors. No ordinal or proximity tie break.
    """
    require(snapshot.zone == number(zone) and snapshot.revision == number(revision))
    ids = frozenset(number(v) for v in verified_parts)
    require(ids and len(ids) == len(verified_parts))
    return tuple(Witness(actor, part) for actor in snapshot.actors
                 for part in actor.parts if part in ids)


class ClientSource:
    """Observe supported lifecycle notifications and read only on demand.

    An event is an invalidation, never a new owner. In particular the object
    removal notification can precede removal from the manager. There is no
    snapshot cache and no retained Sim or object-manager reference.
    """

    def __init__(self, services, hidden, callbacks, states):
        self.observer = Observer()
        self.services = services
        self.hidden = hidden
        self.callbacks = callbacks
        self.states = states
        self.revision = 0
        self.zone = None
        self.active = False
        self.registered = []
        self.manager = None

    def invalidate(self, *args, **kwargs):
        self.revision += 1

    def attach(self):
        manager = self.services.get_zone_manager()
        require(manager is not None and self.manager is None)
        manager.register_callback(self.callbacks.ON_OBJECT_ADD, self.created)
        self.manager = manager
        try:
            zone = self.services.current_zone()
            if zone is not None:
                self.created(zone)
        except Exception:
            self.stop()
            raise

    def resolve(self, expected_zone, verified_parts):
        """A fresh, single-use prescreen of provider-qualified part IDs."""
        value = self.read()
        require(value.zone == number(expected_zone))
        found = candidates(value, expected_zone, value.revision, verified_parts)
        require(len(found) == 1)
        return value, found[0]

    def stop(self):
        self.leave()
        manager, self.manager = self.manager, None
        if manager is not None:
            manager.unregister_callback(self.callbacks.ON_OBJECT_ADD, self.created)

    def created(self, zone):
        try:
            if zone is self.zone or not hasattr(zone, 'is_zone_running'):
                return
            self.leave()
            self.zone = zone
            zone.register_callback(self.states.SHUTDOWN_STARTED, lambda: self.shutdown(zone))
            zone.register_callback(self.states.RUNNING, lambda: self.ready(zone))
        except Exception:
            self.leave()

    def ready(self, zone):
        if zone is not self.zone or self.manager is None:
            return
        try:
            require(self.services.current_zone() is zone and zone.is_zone_running is True)
            manager = self.services.object_manager()
            require(manager is zone.object_manager)
            for event in (self.callbacks.ON_OBJECT_ADD, self.callbacks.ON_OBJECT_REMOVE):
                manager.register_callback(event, self.changed)
                self.registered.append(event)
            self.active = True
            self.invalidate()
        except Exception:
            self.leave()

    def changed(self, obj):
        if not self.active:
            return
        try:
            if obj.is_sim:
                self.invalidate()
        except Exception:
            self.invalidate()

    def shutdown(self, zone):
        if self.zone is zone:
            self.leave()

    def leave(self):
        zone, self.zone = self.zone, None
        self.active = False
        self.invalidate()
        registered, self.registered = self.registered, []
        if zone is not None:
            for event in registered:
                try:
                    zone.object_manager.unregister_callback(event, self.changed)
                except Exception:
                    # Already torn down. A late event can only invalidate.
                    pass

    def read(self):
        require(threading.get_ident() == self.observer.thread)
        require(self.active and self.zone is self.services.current_zone())
        self.invalidate()
        revision = self.revision
        value = self.observer.sample(self.services, self.hidden, revision)
        require(self.active and revision == self.revision and self.zone is self.services.current_zone())
        return value

    def confirm(self, value):
        """Resample the whole client source before accepting a pending observation."""
        require(value.revision == self.revision)
        now = self.read()
        require(now.zone == value.zone and now.actors == value.actors)
        return now


def install():
    import services
    from indexed_manager import CallbackTypes
    from zone_types import ZoneState
    from objects import ALL_HIDDEN_REASONS
    source = ClientSource(services, ALL_HIDDEN_REASONS, CallbackTypes, ZoneState)
    source.attach()
    return source
