//! Worker-side join of independently sampled actor, client and command
//! inventories. No C entry point can mint a ticket from caller-supplied flags.
//! The verifier cannot discover a game actor or establish a source's authority.
//! The host must supply the current, complete evidence and revoke on invalidation.
//! Ownership is necessary, never sufficient for deformation or contact.
use crate::ownership::{self, Mode, Provenance, Sample, Scene};
use std::{collections::BTreeMap, sync::RwLock};

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub owner_stamp: u64,
    pub sim: u64,
    pub hair: u64,
    pub actor: u64,
    pub zone: u64,
    pub revision: u64,
    pub outfit: u64,
    pub form: u64,
    pub geom: u64,
    pub lod: u64,
    pub frame: u64,
    pub tick: u64,
    pub pose: u64,
    pub topology: u64,
    pub palette: u64,
    pub device: u64,
    pub actor_generation: u64,
    pub contact: u64,
    pub stage_mask: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Pass {
    pub ordinal: u64,
    pub stage: u64,
    pub vs: u64,
    pub vs_generation: u64,
    pub vb: u64,
    pub vb_generation: u64,
    pub ib: u64,
    pub ib_generation: u64,
    pub morph: u64,
    pub morph_generation: u64,
    pub context: u64,
    pub command_list: u64,
    pub execution: u64,
    pub pass_generation: u64,
    pub vertices: u64,
    pub indices: u64,
}
const _: () = assert!(std::mem::size_of::<Stamp>() == 152 && std::mem::size_of::<Pass>() == 128);

/// Displayed client outfit, after resolving any appearance override. In
/// Live Mode these fields correspond to ts4hair_roster.Actor. A CAS census
/// needs its own independently sourced current client, never the Live cache.
#[derive(Clone, Copy)]
pub struct ClientActor<'a> {
    pub sim: u64,
    pub actor: u64,
    pub form: u64,
    pub category: u32,
    pub index: u32,
    pub parts: &'a [u64],
}
#[derive(Clone, Copy)]
pub struct ClientRoster<'a> {
    pub mode: Mode,
    pub zone: u64,
    pub revision: u64,
    pub actors: &'a [ClientActor<'a>],
}
/// Native actor owner and command inventory independent of the decoded draw
/// census. The palette and contact IDs are lifetime generations, not flags
/// or a substitute for the solver's own complete contact certificate.
#[derive(Clone, Copy)]
pub struct NativeOwner<'a> {
    pub sample: Sample,
    pub owner_stamp: u64,
    pub actor: u64,
    pub sim: u64,
    pub actor_generation: u64,
    pub zone: u64,
    pub client_revision: u64,
    pub outfit: u64,
    pub form: u64,
    pub casp: u64,
    pub palette: u64,
    pub contact: u64,
    pub passes: &'a [Pass],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    Client,
    Stale,
    Owner,
    Pass,
    Scene(ownership::Reject),
}
pub struct Witness {
    // Exact VS constant metadata only. No borrowed game arrays or COM objects.
    pub(crate) constants: Box<[[[u64; 5]; 3]]>,
    pub(crate) origin: Option<[[u8; 32]; 3]>,
    asset: ownership::Asset,
    stamp: Stamp,
    passes: Box<[Pass]>,
}
fn bit(stage: u64) -> Option<u64> {
    match stage {
        900 => Some(2),
        902 => Some(4),
        931 => Some(8),
        933 => Some(16),
        967 => Some(32),
        992 => Some(64),
        _ => None,
    }
}
fn client_check(s: &Scene<'_>, c: ClientRoster<'_>, o: NativeOwner<'_>) -> Result<(), Reject> {
    if s.sample != o.sample
        || c.mode != s.sample.mode
        || c.zone == 0
        || c.zone != o.zone
        || c.revision == 0
        || c.revision != o.client_revision
    {
        return Err(Reject::Stale);
    }
    if [
        o.owner_stamp,
        o.actor,
        o.sim,
        o.actor_generation,
        o.casp,
        o.palette,
        o.contact,
    ]
    .contains(&0)
    {
        return Err(Reject::Owner);
    }
    if c.actors.is_empty() {
        return Err(Reject::Client);
    }
    for (i, row) in c.actors.iter().enumerate() {
        if row.sim == 0
            || row.actor == 0
            || row.parts.is_empty()
            || c.actors[..i]
                .iter()
                .any(|r| r.sim == row.sim || r.actor == row.actor)
            || row
                .parts
                .iter()
                .enumerate()
                .any(|(j, &v)| v == 0 || row.parts[..j].contains(&v))
        {
            return Err(Reject::Client);
        }
    }
    // Other instantiated Sims may be offscreen or bald. Every candidate
    // hair on screen must be present on the corresponding displayed client.
    for a in s.actors {
        let row = c
            .actors
            .iter()
            .find(|v| v.sim == a.key.sim)
            .ok_or(Reject::Client)?;
        let outfit = (u64::from(row.category) << 32) | u64::from(row.index);
        if a.key.outfit != outfit
            || row.form != a.key.occult_form
            || !row.parts.contains(&a.asset.casp.instance)
        {
            return Err(Reject::Client);
        }
        if a.key.sim == o.sim && (o.actor != row.actor || o.form != row.form || o.outfit != outfit)
        {
            return Err(Reject::Owner);
        }
    }
    Ok(())
}
impl Witness {
    /// Consume every unique member of the independently required pass set.
    /// The caller must not synthesize NativeOwner or ClientRoster from Scene.
    pub fn mint(
        scene: &Scene<'_>,
        client: ClientRoster<'_>,
        owner: NativeOwner<'_>,
    ) -> Result<Self, Reject> {
        client_check(scene, client, owner)?;
        if owner.passes.is_empty() || owner.passes.len() > 6 {
            return Err(Reject::Pass);
        }
        let mut selected = None;
        let mut stage_mask = 0;
        for observed in owner.passes {
            let stage = bit(observed.stage).ok_or(Reject::Pass)?;
            // GPU consumers represent one draw per stage. A mask cannot silently
            // collapse two different passes using the same shader.
            if stage_mask & stage != 0 {
                return Err(Reject::Pass);
            }
            stage_mask |= stage;
            let hit = ownership::join(scene, observed.ordinal).map_err(Reject::Scene)?;
            if selected
                .replace(hit.actor_index)
                .is_some_and(|prior| prior != hit.actor_index)
            {
                return Err(Reject::Owner);
            }
            let actor = &scene.actors[hit.actor_index];
            if actor.passes.len() != owner.passes.len()
                || actor.key.sim != owner.sim
                || actor.key.instance_generation != owner.actor_generation
                || actor.asset.casp.instance != owner.casp
            {
                return Err(Reject::Owner);
            }
            let sub = scene.draws[hit.draw_index].submission();
            let Provenance::Current {
                context,
                command_list,
                execution,
                constant_owner,
            } = sub.source
            else {
                return Err(Reject::Pass);
            };
            if context != constant_owner {
                return Err(Reject::Pass);
            }
            let [ib, vb, morph] = sub.streams;
            let vs = sub.pass.pipeline;
            let exact = Pass {
                ordinal: sub.ordinal,
                stage: u64::from(sub.pass.stage),
                vs: vs.handle,
                vs_generation: vs.generation,
                vb: vb.handle,
                vb_generation: vb.generation,
                ib: ib.handle,
                ib_generation: ib.generation,
                morph: morph.handle,
                morph_generation: morph.generation,
                context,
                command_list,
                execution,
                pass_generation: sub.pass.generation,
                vertices: actor.positions.len() as u64,
                indices: u64::from(sub.args.index_count),
            };
            if observed != &exact {
                return Err(Reject::Pass);
            }
        }
        let actor = &scene.actors[selected.ok_or(Reject::Owner)?];
        let s = scene.sample;
        let stamp = Stamp {
            owner_stamp: owner.owner_stamp,
            sim: actor.key.sim,
            hair: actor.asset.casp.instance,
            actor: owner.actor,
            zone: client.zone,
            revision: client.revision,
            outfit: actor.key.outfit,
            form: actor.key.occult_form,
            geom: actor.asset.geom.instance,
            lod: u64::from(actor.key.lod),
            frame: s.frame,
            tick: s.tick,
            pose: actor.pose_generation,
            topology: actor.asset.topology,
            palette: owner.palette,
            device: s.device,
            actor_generation: actor.key.instance_generation,
            contact: owner.contact,
            stage_mask,
        };
        Ok(Self {
            stamp,
            constants: Box::new([]),
            origin: None,
            asset: actor.asset,
            passes: owner.passes.into(),
        })
    }
    pub fn matches(&self, expected: &Stamp) -> bool {
        self.stamp == *expected
    }
    pub fn matches_pass(&self, expected: &Stamp, pass: &Pass) -> bool {
        self.matches(expected) && self.passes.contains(pass)
    }
    /// Worker only. Publish an immutable, independently revalidated witness
    /// for narrow C ABI queries. A failed registration returns a null handle.
    pub fn into_raw(self) -> *mut Handle {
        let Ok(mut table) = REGISTRY.write() else {
            return std::ptr::null_mut();
        };
        let Some(key) = table.last.checked_add(1) else {
            return std::ptr::null_mut();
        };
        table.last = key;
        table.active.insert(key, self);
        key as *mut Handle
    }
}
// ABI handle values are non-recycling opaque IDs, never memory addresses.
// Unknown, null, already released or busy lookups always fall back. Query
// paths neither allocate nor block; retirement waits only on the worker.
#[repr(C)]
pub struct Handle {
    _opaque: [u8; 0],
}
struct Registry {
    last: usize,
    active: BTreeMap<usize, Witness>,
}
static REGISTRY: RwLock<Registry> = RwLock::new(Registry {
    last: 0,
    active: BTreeMap::new(),
});
fn inspect(handle: *const Handle, check: impl FnOnce(&Witness) -> bool) -> u32 {
    if handle.is_null() {
        return 0;
    }
    let Ok(table) = REGISTRY.try_read() else {
        return 0;
    };
    u32::from(table.active.get(&(handle as usize)).is_some_and(check))
}
/// Match recorded byte ranges, never the transient payload addresses.
#[no_mangle]
pub extern "C" fn thp_render_witness_buffer_v1(
    ticket: *const Handle,
    ordinal: u64,
    slot: u32,
    handle: u64,
    lifetime: u64,
    revision: u64,
    offset: u64,
    bytes: u64,
) -> u32 {
    let lane = match slot {
        0 => 0,
        1 => 1,
        4 => 2,
        _ => return 0,
    };
    inspect(ticket, |w| {
        w.passes.iter().zip(w.constants.iter()).any(|(p, cb)| {
            p.ordinal == ordinal && cb[lane] == [handle, lifetime, revision, offset, bytes]
        })
    })
}
/// # Safety
/// Caller provides the 96 readable profile origin bytes in CASP/game/content order.
#[no_mangle]
pub unsafe extern "C" fn thp_render_witness_origin_v1(
    handle: *const Handle,
    origin: *const [[u8; 32]; 3],
) -> u32 {
    if origin.is_null() {
        return 0;
    }
    inspect(handle, |w| w.origin.as_ref() == Some(unsafe { &*origin }))
}
/// # Safety
/// Non-null aligned expected must point to a stable initialized Stamp.
#[no_mangle]
pub unsafe extern "C" fn thp_render_witness_check_v1(
    handle: *const Handle,
    expected: *const Stamp,
) -> u32 {
    if expected.is_null() || !expected.is_aligned() {
        return 0;
    }
    // SAFETY: Caller guarantees expected remains valid until return.
    inspect(handle, |w| w.matches(unsafe { &*expected }))
}
/// # Safety
/// Caller guarantees an aligned stable stamp and three readable 32-byte digests.
#[no_mangle]
pub unsafe extern "C" fn thp_render_witness_asset_v1(
    handle: *const Handle,
    expected: *const Stamp,
    geom_group: u32,
    casp_group: u32,
    geom: *const u8,
    rig: *const u8,
    scalp: *const u8,
) -> u32 {
    if expected.is_null()
        || !expected.is_aligned()
        || geom.is_null()
        || rig.is_null()
        || scalp.is_null()
    {
        return 0;
    }
    // SAFETY: the caller keeps all four initialized inputs alive until return.
    inspect(handle, |w| unsafe {
        w.matches(&*expected)
            && w.asset.geom.group == geom_group
            && w.asset.casp.group == casp_group
            && w.asset.profile.geometry_sha256 == *geom.cast::<[u8; 32]>()
            && w.asset.profile.rig_sha256 == *rig.cast::<[u8; 32]>()
            && w.asset.profile.scalp_sha256 == *scalp.cast::<[u8; 32]>()
    })
}
/// # Safety
/// Non-null aligned inputs must be stable readable Stamp and Pass structs.
#[no_mangle]
pub unsafe extern "C" fn thp_render_witness_pass_v1(
    handle: *const Handle,
    expected: *const Stamp,
    pass: *const Pass,
) -> u32 {
    if expected.is_null() || !expected.is_aligned() || pass.is_null() || !pass.is_aligned() {
        return 0;
    }
    // SAFETY: Caller keeps the two initialized input records alive for this query.
    inspect(handle, |w| unsafe { w.matches_pass(&*expected, &*pass) })
}
#[no_mangle]
pub extern "C" fn thp_render_witness_drop_v1(handle: *mut Handle) {
    if let Ok(mut table) = REGISTRY.write() {
        table.active.remove(&(handle as usize));
    }
}
#[cfg(all(test, any(windows, target_os = "linux")))]
pub(crate) mod tests {
    use super::*;
    use crate::{
        live_catalog::Catalog,
        native_draw::{DrawArguments, ResourceIdentity},
        ownership::{Actor, Asset, Prepared, Submission},
        profile::{CasPart, ProfileKey, ResourceKey},
        runtime::HairIdentity,
        skin::{self, Input, Morph, Scratch},
        solver::Vec3,
    };

    fn hash(s: &str) -> [u8; 32] {
        std::array::from_fn(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
    }
    pub(crate) struct Buffers<'a> {
        pub catalog: &'a [u8],
        pub geom: &'a [u8],
        pub ib: &'a [u8],
        pub vb: &'a [u8],
        pub morph: &'a [u8],
        pub cb: &'a [u8],
        pub cb1: &'a [u8],
        pub cb4: &'a [u8],
    }
    fn fixture(run: impl FnOnce(&Scene<'_>, ClientRoster<'_>, NativeOwner<'_>)) {
        with_buffers(|s, c, o, _| run(s, c, o))
    }
    pub(crate) fn with_buffers(
        run: impl FnOnce(&Scene<'_>, ClientRoster<'_>, NativeOwner<'_>, Buffers<'_>),
    ) {
        // Independently generated pins for an original three-vertex GEOM.
        let index = hash("90c2698921ca9fd02950be353f721888760e33ab5095a21e50f1e4360b6de1a0");
        let geom = hash("e317f9f8141741d5cd712422df8e2cab99e7bb8b804643b7b916837eca39df25");
        let pattern = hash("20a3c184873471b28b55265c64ce3553d873817be41356b7aec922d20b84ce9b");
        let mut data = [0u8; 580];
        data[..8].copy_from_slice(b"THPEA001");
        data[8] = 1;
        data[12..16].copy_from_slice(&460u32.to_le_bytes());
        data[16] = 1;
        data[20] = 2;
        data[24..56].fill(1);
        data[56..88].fill(2);
        data[88..120].copy_from_slice(&hash(
            "eb17066c5c53967f065cc14170d9576a2c9418f2ed4f379727cf2e4e5f508e1e",
        ));
        let row = &mut data[120..];
        row[..32].copy_from_slice(&index);
        row[32..64].copy_from_slice(&geom);
        row[64..96].copy_from_slice(&pattern);
        row[96..128].fill(4);
        row[128..132].copy_from_slice(&0x015a1849u32.to_le_bytes());
        row[136] = 43;
        row[144] = 3;
        row[148] = 3;
        row[152] = 1;
        row[156] = 1;
        row[158] = 1;
        row[220] = 19;
        let catalog = Catalog::open(&data, [1; 32], [2; 32]).unwrap();
        let entry = catalog.lookup(index, 3, 3).unwrap();
        let asset = Asset {
            casp: ResourceKey {
                kind: 0x034aeecb,
                group: 0,
                instance: 42,
            },
            geom: entry.mesh,
            profile: ProfileKey {
                geometry_sha256: geom,
                rig_sha256: [2; 32],
                scalp_sha256: [3; 32],
                semantic_qualification_sha256: [4; 32],
                material_revision: 1,
                morph_revision: 1,
                game_build: 1,
                profile_policy_revision: 1,
            },
            lod: 0,
            material: 33,
            rig: 44,
            topology: 3,
        };
        let mut raw = b"GEOM".to_vec();
        for n in [14u32, 0, 0, 0, 0, 0, 3, 3] {
            raw.extend(n.to_le_bytes());
        }
        for (kind, format, size) in [(1u32, 1u32, 12), (4, 2, 4), (5, 2, 4)] {
            raw.extend(kind.to_le_bytes());
            raw.extend(format.to_le_bytes());
            raw.push(size);
        }
        let mut vb = [0u8; 108];
        let mut extra = [0u8; 48];
        let positions = [
            Vec3::new(1., 0., 0.),
            Vec3::new(1., -1., 0.),
            Vec3::new(1., -1., 1.),
        ];
        for (i, (v, p)) in vb.chunks_exact_mut(36).zip(positions).enumerate() {
            for (axis, value) in [p.x, p.y, p.z].into_iter().enumerate() {
                raw.extend(value.to_le_bytes());
                v[axis * 2..axis * 2 + 2].copy_from_slice(&((value * 8192.) as i16).to_le_bytes());
            }
            raw.extend([0, 0, 0, 0, 255, 0, 0, 0]);
            v[8..11].copy_from_slice(&[128, 128, 255]);
            v[24] = 255;
            v[28..31].copy_from_slice(&[255, 128, 128]);
            extra[16 * i + 8..16 * i + 11].copy_from_slice(&[127, 127, 255]);
        }
        let ib = [0, 0, 1, 0, 2, 0];
        raw.extend([1, 0, 0, 0, 2, 3, 0, 0, 0]);
        raw.extend(ib);
        for n in [0u32, 0, 0, 1, 19, 0] {
            raw.extend(n.to_le_bytes());
        }
        let prepared = Prepared::new(asset, &entry, &raw, &vb).unwrap();
        let mut cb = [0u8; 3072];
        let mut cb1 = [0u8; 16];
        for (i, v) in [32767f32, 1., 1., 32767.].into_iter().enumerate() {
            cb1[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        for i in [0, 20, 40, 60, 64, 84, 104, 128, 148, 168] {
            cb[i..i + 4].copy_from_slice(&1f32.to_le_bytes());
        }
        let input = Input {
            shader_sha256: skin::VS992,
            shader_bytes: 4024,
            stride: 36,
            layout: &skin::CAS_LAYOUT,
            vertex_count: 3,
            vertices: &vb,
            cb0: &cb,
            cb1: &cb1,
            source_skin: &prepared.geometry().skin,
            palette: prepared.palette(),
        };
        let morph = Morph {
            vertices: &extra,
            stride: 16,
            cb4: &[0; 208],
        };
        let (mut x, mut y) = (Scratch::new(3).unwrap(), Scratch::new(3).unwrap());
        let sample = Sample {
            mode: Mode::Live,
            device: 1,
            lot: 2,
            scene: 3,
            frame: 4,
            tick: 5,
        };
        let res = |handle| ResourceIdentity {
            handle,
            generation: 7,
            device_generation: 1,
        };
        let required = [
            ownership::Pass {
                generation: 1,
                pipeline: res(8),
                stage: 992,
            },
            ownership::Pass {
                generation: 2,
                pipeline: res(9),
                stage: 931,
            },
        ];
        let sub = |i: usize| Submission {
            sample,
            ordinal: 10 + i as u64,
            source: Provenance::Current {
                command_list: 21,
                execution: 22,
                context: 23,
                constant_owner: 23,
            },
            pass: required[i],
            asset,
            args: DrawArguments {
                index_count: 3,
                instance_count: 1,
                first_index: 0,
                vertex_offset: 0,
                first_instance: 0,
            },
            streams: [res(1), res(2), res(3)],
            offsets: [0; 3],
            pose_generation: 6,
        };
        let draws = [
            ownership::decode(&mut x, sub(0), &prepared, &ib, input, morph).unwrap(),
            ownership::decode(
                &mut y,
                sub(1),
                &prepared,
                &ib,
                Input {
                    shader_sha256: skin::VS931,
                    shader_bytes: 1756,
                    ..input
                },
                morph,
            )
            .unwrap(),
        ];
        let part = CasPart {
            version: 1,
            body_type: 2,
            age_gender: 1,
            species: 1,
            occult_mask: None,
            region_map: asset.casp,
            lods: [(0, vec![asset.geom])].into(),
        };
        let actor = Actor {
            sample,
            key: HairIdentity {
                sim: 1,
                mesh: 43,
                rig: 44,
                material: 33,
                outfit: 0,
                occult_form: 5,
                lot_generation: 2,
                device_generation: 1,
                instance_generation: 8,
                lod: 0,
            },
            asset,
            part: &part,
            pose_generation: 6,
            positions: &positions,
            palette: 1,
            bones: &[19; 60],
            passes: &required,
        };
        let scene = Scene {
            sample,
            actors: &[actor],
            draws: &draws,
            actor_count: 1,
            submission_count: 2,
            dropped: 0,
        };
        let client = ClientRoster {
            mode: Mode::Live,
            zone: 7,
            revision: 8,
            actors: &[ClientActor {
                sim: 1,
                actor: 11,
                form: 5,
                category: 0,
                index: 0,
                parts: &[41, 42],
            }],
        };
        let first = Pass {
            ordinal: 10,
            stage: 992,
            vs: 8,
            vs_generation: 7,
            vb: 2,
            vb_generation: 7,
            ib: 1,
            ib_generation: 7,
            morph: 3,
            morph_generation: 7,
            context: 23,
            command_list: 21,
            execution: 22,
            pass_generation: 1,
            vertices: 3,
            indices: 3,
        };
        let second = Pass {
            ordinal: 11,
            stage: 931,
            vs: 9,
            pass_generation: 2,
            ..first
        };
        let owner = NativeOwner {
            sample,
            owner_stamp: 55,
            actor: 11,
            sim: 1,
            actor_generation: 8,
            zone: 7,
            client_revision: 8,
            outfit: 0,
            form: 5,
            casp: 42,
            palette: 33,
            contact: 44,
            passes: &[first, second],
        };
        run(
            &scene,
            client,
            owner,
            Buffers {
                catalog: &data,
                geom: &raw,
                ib: &ib,
                vb: &vb,
                morph: &extra,
                cb: &cb,
                cb1: &cb1,
                cb4: morph.cb4,
            },
        )
    }
    #[test]
    fn closed_pair_matches_exact_client_and_executions() {
        fixture(|s, c, o| {
            let w = Witness::mint(s, c, o).unwrap();
            let stamp = w.stamp;
            assert_eq!(stamp.stage_mask, 72);
            let geom = w.asset.profile.geometry_sha256;
            let handle = w.into_raw();
            assert!(!handle.is_null());
            // SAFETY: the fixture owns all data and keeps it alive across the queries.
            unsafe {
                assert_eq!(thp_render_witness_check_v1(handle, &stamp), 1);
                assert_eq!(
                    thp_render_witness_check_v1(
                        handle,
                        &Stamp {
                            revision: 9,
                            ..stamp
                        }
                    ),
                    0
                );
                assert_eq!(
                    thp_render_witness_check_v1(handle, &Stamp { tick: 6, ..stamp }),
                    0
                );
                for pass in o.passes {
                    assert_eq!(thp_render_witness_pass_v1(handle, &stamp, pass), 1);
                    assert_eq!(
                        thp_render_witness_pass_v1(
                            handle,
                            &stamp,
                            &Pass {
                                morph_generation: 10,
                                ..*pass
                            }
                        ),
                        0
                    );
                }
                let check = |g, h: &[u8; 32]| {
                    thp_render_witness_asset_v1(
                        handle,
                        &stamp,
                        g,
                        0,
                        h.as_ptr(),
                        [2; 32].as_ptr(),
                        [3; 32].as_ptr(),
                    )
                };
                assert_eq!(check(0, &geom), 1);
                assert_eq!(check(1, &geom), 0);
                assert_eq!(check(0, &[0; 32]), 0);
                thp_render_witness_drop_v1(handle);
                assert_eq!(thp_render_witness_check_v1(handle, &stamp), 0);
                assert_eq!(thp_render_witness_pass_v1(handle, &stamp, &o.passes[0]), 0);
            }
        })
    }
    #[test]
    fn refuse_missing_roster_wrong_outfit_stale_and_wrong_pass() {
        fixture(|s, c, o| {
            for row in [
                ClientActor {
                    form: 0,
                    ..c.actors[0]
                },
                ClientActor {
                    index: 1,
                    ..c.actors[0]
                },
                ClientActor {
                    parts: &[41],
                    ..c.actors[0]
                },
                ClientActor {
                    parts: &[42, 42],
                    ..c.actors[0]
                },
                ClientActor {
                    actor: 2,
                    ..c.actors[0]
                },
            ] {
                assert!(Witness::mint(
                    s,
                    ClientRoster {
                        actors: &[row],
                        ..c
                    },
                    o
                )
                .is_err());
            }
            assert!(Witness::mint(s, ClientRoster { actors: &[], ..c }, o).is_err());
            assert!(Witness::mint(s, ClientRoster { revision: 9, ..c }, o).is_err());
            assert!(Witness::mint(
                s,
                ClientRoster {
                    mode: Mode::Cas,
                    ..c
                },
                o
            )
            .is_err());
            assert!(Witness::mint(
                s,
                c,
                NativeOwner {
                    actor_generation: 10,
                    ..o
                }
            )
            .is_err());
            assert!(Witness::mint(
                s,
                c,
                NativeOwner {
                    passes: &o.passes[..1],
                    ..o
                }
            )
            .is_err());
            let p = o.passes[0];
            for bad in [
                Pass {
                    command_list: 3,
                    ..p
                },
                Pass { stage: 658, ..p },
                Pass { execution: 3, ..p },
                Pass { vb: 99, ..p },
                Pass { context: 99, ..p },
                o.passes[1],
            ] {
                assert!(Witness::mint(
                    s,
                    c,
                    NativeOwner {
                        passes: &[bad, o.passes[1]],
                        ..o
                    }
                )
                .is_err());
            }
        })
    }
    /// This symbol exists only in a dedicated test build. The production
    /// library has no C constructor, including in debug configurations.
    #[cfg(windows)]
    #[no_mangle]
    pub extern "C" fn thp_test_render_pair() -> *mut Handle {
        let mut handle = std::ptr::null_mut();
        fixture(|s, c, o| handle = Witness::mint(s, c, o).unwrap().into_raw());
        handle
    }
}
