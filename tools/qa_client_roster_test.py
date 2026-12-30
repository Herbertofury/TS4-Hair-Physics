"""Controlled client and stale-event tests on the packaged Python target."""
from pathlib import Path
from types import SimpleNamespace as NS
import hashlib
import json
import os
import sys
import unittest
import threading

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'src' / 'ts4hair'))
import ts4hair_roster as roster


class Manager(dict):
    def __init__(self):
        super().__init__()
        self.handlers = {}

    def register_callback(self, event, fn):
        self.handlers.setdefault(event, []).append(fn)

    def unregister_callback(self, event, fn):
        self.handlers[event].remove(fn)

    def emit(self, event, *values):
        for fn in tuple(self.handlers.get(event, ())):
            fn(*values)

    def instanced_sims_gen(self, allow_hidden_flags):
        for sim in self.values():
            yield sim.get_sim_instance(allow_hidden_flags=allow_hidden_flags)


class Tests(unittest.TestCase):
    def setUp(self):
        self.objects, self.infos, self.zones = Manager(), Manager(), Manager()
        self.zone = Manager()
        self.zone.id = 31
        self.zone.is_zone_running = True
        self.zone.is_in_build_buy = False
        self.zone.object_manager = self.objects
        services = NS(current_zone=lambda: self.zone, get_zone_manager=lambda: self.zones,
                      sim_info_manager=lambda: self.infos, object_manager=lambda: self.objects)
        self.source = roster.ClientSource(services, 255, NS(ON_OBJECT_ADD=1, ON_OBJECT_REMOVE=2),
                                          NS(RUNNING=3, SHUTDOWN_STARTED=4))
        self.source.attach()
        self.zone.emit(3)
        self.actor = self.add(41, 53, (67, 110))
        self.sim = self.actor.sim_info

    def add(self, sid, aid, parts):
        actor = NS(id=aid, is_sim=True)
        def current(allow_hidden_flags):
            self.assertEqual(allow_hidden_flags, 255)
            return actor
        info = NS(id=sid, get_sim_instance=current, get_current_outfit=lambda: (0, 0),
                  get_outfit=lambda c, i: NS(part_ids=parts), current_occult_types=0,
                  appearance_tracker=NS(appearance_override_sim_info=None))
        info._client_outfits = info
        actor.sim_info = info
        self.objects[aid] = actor
        self.infos[sid] = info
        self.objects.emit(1, actor)
        return actor

    def test_current_override_and_ambiguity(self):
        other = self.add(42, 54, (67,))
        value = self.source.read()
        self.assertEqual(len(roster.candidates(value, 31, value.revision, [67])), 2)
        with self.assertRaises(roster.Unavailable):
            self.source.resolve(31, [67])
        with self.assertRaises(roster.Unavailable):
            self.source.resolve(30, [110])
        replacement = NS(get_outfit=lambda c,i: NS(part_ids=[68]))
        self.sim.appearance_tracker.appearance_override_sim_info = replacement
        with self.assertRaises(roster.Unavailable):
            self.source.read()
        self.sim._client_outfits = replacement
        now = self.source.read()
        self.assertEqual(roster.candidates(now, 31, now.revision, [67])[0].actor.actor, other.id)
        self.assertTrue(roster.candidates(now, 31, now.revision, [68])[0].actor.overridden)
        with self.assertRaises(roster.Unavailable):
            roster.candidates(now, 31, value.revision, [67])

    def test_reuse_shutdown_and_no_foreign_thread_reads(self):
        snapshot = self.source.read()
        self.objects.emit(2, self.actor)
        self.add(41, 53, (67, 110))
        with self.assertRaises(roster.Unavailable):
            self.source.confirm(snapshot)
        results = []
        def foreign():
            with self.assertRaises(roster.Unavailable):
                self.source.read()
            results.append(True)
        t = threading.Thread(target=foreign)
        t.start()
        t.join()
        self.assertTrue(results)
        self.zone.emit(4)
        with self.assertRaises(roster.Unavailable):
            self.source.read()
        self.assertFalse(any(self.objects.handlers.values()))
        self.source.stop()
        self.assertFalse(any(self.zones.handlers.values()))

    def test_partial_unknown_changed(self):
        initial = self.source.read()
        self.sim.current_occult_types = 16
        with self.assertRaises(roster.Unavailable):
            self.source.confirm(initial)
        self.objects[66] = NS(id=66, is_sim=True)
        with self.assertRaises(roster.Unavailable):
            self.source.read()
        del self.objects[66]
        for ids in ([], [2,2], [0], [True], [1<<64], range(1, 514)):
            self.sim.get_outfit = lambda c,i: NS(part_ids=ids)
            with self.assertRaises(roster.Unavailable):
                self.source.read()
        ids = iter(([111], [112]))
        self.sim.get_outfit = lambda c,i: NS(part_ids=next(ids))
        with self.assertRaises(roster.Unavailable):
            self.source.read()

    @unittest.skipUnless(os.environ.get('THP_EA_SWATCH_TEST') == '1', 'Private CAS inventory')
    def test_real_wavy_shared_swatches(self):
        root = ROOT.parent / 'evidence' / 'ea-catalog'
        meta = json.loads((root / 'live-r1.json').read_bytes())
        raw = (root / 'links.json').read_bytes()
        self.assertEqual(hashlib.sha256(raw).hexdigest(), meta['inputs']['links.json'])
        choices = [int(part.split(':')[-1], 16)
                   for part, lod, *_ in json.loads(raw)['015A1849:0042018A:F9979C52826E14F1'] if lod == 0]
        self.assertEqual(len(set(choices)), 24)
        for choice in choices:
            self.sim.get_outfit = lambda c,i: NS(part_ids=[choice])
            pending, match = self.source.resolve(31, choices)
            self.assertEqual((match.actor.sim, match.part), (41, choice))
            sample = self.source.confirm(pending)
            candidates = roster.candidates(sample, 31, sample.revision, choices)
            self.assertEqual([m.part for m in candidates], [choice])
        self.add(42, 54, [choices[0]])
        sample = self.source.read()
        self.assertEqual(len(roster.candidates(sample, 31, sample.revision, choices)), 2)


if __name__ == '__main__':
    unittest.main()
