//! Current-census ABI. Expensive parsing and joins run on the worker only.
//! Never feed sensor geometry from a diagnostic history or from a draw.
//! Borrowing and provenance requirements are in include/hair/witness_bridge.h.
use crate::{
    live_catalog::{sha256, Catalog, Digest},
    native_draw::{DrawArguments, ResourceIdentity},
    ownership::{self, Asset, Mode, Prepared, Provenance, Sample, Submission},
    profile::{self, ProfileKey, ResourceKey},
    render_witness::{
        thp_render_witness_drop_v1, ClientActor, ClientRoster, Handle, NativeOwner, Pass, Stamp,
        Witness,
    },
    runtime::HairIdentity,
    skin,
    solver::Vec3,
};
use std::{mem::size_of, panic::catch_unwind, ptr, slice, sync::Mutex};
const MAX_ACTORS: usize = 256;
const MAX_DRAWS: usize = 6 * MAX_ACTORS;
const MIB: usize = 1 << 20;
type R<T> = Result<T, ()>;
fn need(ok: bool) -> R<()> {
    if ok {
        Ok(())
    } else {
        Err(())
    }
}
macro_rules! record{
 ($name:ident{$($f:ident:$ty:ty),* $(,)?})=>{
 #[repr(C)]
 #[derive(Clone,Copy)]
 pub struct $name{$($f:$ty),*}
 }
}
record!(Span{data:*const u8,bytes:usize});
record!(Resource {
    kind: u32,
    group: u32,
    instance: u64,
    payload: Span,
    pin: Digest
});
#[derive(PartialEq, Eq, Default)]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Clock {
    epoch: u64,
    scene: u64,
    lot: u64,
    frame: u64,
    tick: u64,
    device: u64,
    zone: u64,
    revision: u64,
    mode: u64,
}
record!(Source {
    casp: Resource,
    geom: Resource,
    rig: Resource,
    scalp: Resource,
    material: u64,
    material_revision: u64,
    morph_revision: u64,
    topology: u64,
    lod: u64
});
record!(Client {
    sim: u64,
    actor: u64,
    form: u64,
    category: u32,
    index: u32,
    parts: Span
});
record!(Joint {
    slot: u32,
    bone_hash: u32,
    rows: [f32; 12]
});
record!(Actor {
    sample: Clock,
    stamp: Stamp,
    source: u64,
    world: [f32; 16],
    positions: Span,
    joints: Span,
    commands: Span
});
record!(Element {
    semantic: [u8; 16],
    index: u32,
    format: u32,
    offset: u32,
    slot: u32,
    per_instance: u32,
    step_rate: u32
});
record!(Constants {
    handle: u64,
    lifetime: u64,
    revision: u64,
    context: u64,
    offset: u64,
    data: Span
});
record!(Draw {
    sample: Clock,
    pass: Pass,
    source: u64,
    pose: u64,
    phase: u64,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
    instances: u32,
    ib_width: u32,
    vb_stride: u32,
    morph_stride: u32,
    shader_bytes: u32,
    ib_offset: u32,
    vb_offset: u32,
    morph_offset: u32,
    reserved: u32,
    shader_sha256: Digest,
    layout: Span,
    ib: Span,
    vb: Span,
    morph: Span,
    cb0: Constants,
    cb1: Constants,
    cb4: Constants
});
record!(Scene {
    abi_bytes: u32,
    version: u32,
    sample: Clock,
    client_sample: Clock,
    selected_owner: u64,
    expected_clients: u64,
    expected_actors: u64,
    expected_draws: u64,
    dropped: u64,
    game_sha256: Digest,
    content_sha256: Digest,
    catalog_sha256: Digest,
    catalog: Span,
    sources: Span,
    clients: Span,
    actors: Span,
    draws: Span
});
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<Clock>() == 72
        && size_of::<Source>() == 296
        && size_of::<Client>() == 48
        && size_of::<Actor>() == 344
        && size_of::<Joint>() == 56
        && size_of::<Element>() == 40
        && size_of::<Constants>() == 56
        && size_of::<Draw>() == 536
        && size_of::<Scene>() == 368
);

fn range(start: usize, len: usize) -> R<std::ops::Range<usize>> {
    need(start != 0 && len > 0 && len <= isize::MAX as usize)?;
    Ok(start..start.checked_add(len).ok_or(())?)
}
fn separate(a: Span, b: Span) -> R<()> {
    let a = range(a.data as usize, a.bytes)?;
    let b = range(b.data as usize, b.bytes)?;
    need(a.end <= b.start || b.end <= a.start)
}
struct Budget<'a> {
    _scene: &'a Scene,
    remaining: usize,
    out: Span,
    vertices: usize,
}
impl<'a> Budget<'a> {
    // Private: only instantiated within the trusted ABI call, with caller-owned
    // readable spans. Reject overflow and output overlap before dereferencing.
    fn array<T>(&mut self, s: Span, max: usize) -> R<&'a [T]> {
        let n = s.bytes / size_of::<T>();
        need(n <= max && n * size_of::<T>() == s.bytes && s.data.cast::<T>().is_aligned())?;
        separate(s, self.out)?;
        self.remaining = self.remaining.checked_sub(s.bytes).ok_or(())?;
        // SAFETY: the ABI requires initialized, stable readable spans for this call.
        Ok(unsafe { slice::from_raw_parts(s.data.cast::<T>(), n) })
    }
    fn asset(&mut self, r: Resource, kind: u32, max: usize) -> R<&'a [u8]> {
        need(r.kind == kind && r.instance != 0 && r.pin != [0; 32])?;
        let bytes = self.array::<u8>(r.payload, max)?;
        need(sha256(bytes).map_err(|_| ())? == r.pin)?;
        Ok(bytes)
    }
}
impl Resource {
    fn key(self) -> ResourceKey {
        ResourceKey {
            kind: self.kind,
            group: self.group,
            instance: self.instance,
        }
    }
}
impl Clock {
    fn parse(self) -> R<Sample> {
        need(
            ![
                self.epoch,
                self.scene,
                self.lot,
                self.device,
                self.frame,
                self.zone,
                self.revision,
            ]
            .contains(&0),
        )?;
        let mode = match self.mode {
            1 => Mode::Cas,
            2 => Mode::Live,
            _ => return Err(()),
        };
        Ok(Sample {
            mode,
            device: self.device,
            lot: self.lot,
            frame: self.frame,
            tick: self.tick,
            scene: self.scene,
        })
    }
}
struct Parsed<'a> {
    asset: Asset,
    part: profile::CasPart,
    rig: profile::DecodedRig,
    raw: &'a [u8],
}
fn source<'a>(budget: &mut Budget<'a>, r: Source, game: Digest) -> R<Parsed<'a>> {
    let raw = budget.asset(r.geom, 0x015a1849, 32 * MIB)?;
    let casp = budget.asset(r.casp, 0x034aeecb, 4 * MIB)?;
    let rig = profile::decode_rig(budget.asset(r.rig, 0x8eaf13de, 8 * MIB)?).map_err(|_| ())?;
    let scalp = budget.asset(r.scalp, 0x015a1849, 32 * MIB)?;
    let part = profile::decode_casp(casp).map_err(|_| ())?;
    need(
        r.lod < 32 && part.links_hair(r.lod as u8, r.geom.key()) && r.scalp.key() != r.geom.key(),
    )?;
    let _ = profile::decode_geom_resource(scalp, &crate::classifier::Config::default())
        .map_err(|_| ())?;
    let asset = Asset {
        casp: r.casp.key(),
        geom: r.geom.key(),
        rig: r.rig.instance,
        material: r.material,
        topology: r.topology,
        lod: r.lod as u8,
        profile: ProfileKey {
            geometry_sha256: r.geom.pin,
            rig_sha256: r.rig.pin,
            scalp_sha256: r.scalp.pin,
            semantic_qualification_sha256: r.casp.pin,
            material_revision: r.material_revision,
            morph_revision: r.morph_revision,
            game_build: u64::from_le_bytes(game[..8].try_into().map_err(|_| ())?),
            profile_policy_revision: 1,
        },
    };
    Ok(Parsed {
        asset,
        part,
        rig,
        raw,
    })
}
fn verify_layout(elements: &[Element]) -> R<()> {
    need(elements.len() == skin::CAS_LAYOUT.len())?;
    for (v, e) in elements.iter().zip(skin::CAS_LAYOUT) {
        let mut tag = [0; 16];
        tag[..e.semantic.len()].copy_from_slice(e.semantic.as_bytes());
        need(
            v.semantic.eq_ignore_ascii_case(&tag)
                && v.index == e.semantic_index
                && v.format == e.format
                && v.offset == e.offset
                && v.slot == e.slot
                && v.per_instance == 0
                && v.step_rate == 0,
        )?;
    }
    Ok(())
}
struct View<'a> {
    d: &'a Draw,
    ib: &'a [u8],
    vb: &'a [u8],
    morph: &'a [u8],
    cb0: &'a [u8],
    cb1: &'a [u8],
    cb4: &'a [u8],
    prepared: Prepared,
    scratch: skin::Scratch,
}
impl<'a> View<'a> {
    fn new(
        b: &mut Budget<'a>,
        d: &'a Draw,
        clock: Clock,
        catalog: &Catalog<'_>,
        sources: &[Parsed<'_>],
    ) -> R<Self> {
        let p = d.pass;
        need(
            d.sample == clock
                && d.phase == 1
                && d.reserved == 0
                && d.morph_stride == 16
                && d.vb_stride == 36
                && d.ib_width == 2
                && (1..=250000).contains(&p.vertices)
                && (3..=1500000).contains(&p.indices),
        )?;
        let n = p.vertices as usize;
        b.vertices = b.vertices.checked_sub(n).ok_or(())?;
        let src = sources
            .get(usize::try_from(d.source).map_err(|_| ())?)
            .ok_or(())?;
        verify_layout(b.array::<Element>(d.layout, 11)?)?;
        let ib = b.array::<u8>(d.ib, 2 * p.indices as usize)?;
        let vb = b.array::<u8>(d.vb, n * 36)?;
        let morph = b.array::<u8>(d.morph, n * 16)?;
        need(ib.len() == p.indices as usize * 2 && vb.len() == n * 36 && morph.len() == n * 16)?;
        let entry = catalog
            .lookup_stream(sha256(ib).map_err(|_| ())?, p.indices as u32, n as u32, vb)
            .ok_or(())?;
        let prepared = Prepared::new(src.asset, &entry, src.raw, vb).map_err(|_| ())?;
        src.rig.bind_palette(prepared.geometry()).map_err(|_| ())?;
        for c in [d.cb0, d.cb1, d.cb4] {
            need(
                c.handle != 0
                    && c.lifetime != 0
                    && c.revision != 0
                    && c.context == p.context
                    && c.offset % 16 == 0
                    && c.offset
                        .checked_add(c.data.bytes as u64)
                        .is_some_and(|end| end <= u32::MAX as u64),
            )?;
        }
        let cb0 = b.array::<u8>(d.cb0.data, 3072)?;
        let cb1 = b.array::<u8>(d.cb1.data, 256)?;
        let cb4 = b.array::<u8>(d.cb4.data, 256)?;
        let scratch = skin::Scratch::new(n).map_err(|_| ())?;
        Ok(Self {
            d,
            ib,
            vb,
            morph,
            cb0,
            cb1,
            cb4,
            prepared,
            scratch,
        })
    }
    fn decode(&mut self, sample: Sample, asset: Asset) -> R<ownership::Draw<'_>> {
        let d = self.d;
        let p = d.pass;
        let res = |handle, generation| ResourceIdentity {
            handle,
            generation,
            device_generation: sample.device,
        };
        let submission = Submission {
            sample,
            asset,
            ordinal: p.ordinal,
            pose_generation: d.pose,
            source: Provenance::Current {
                command_list: p.command_list,
                execution: p.execution,
                context: p.context,
                constant_owner: d.cb0.context,
            },
            pass: stage(p, sample.device)?,
            args: DrawArguments {
                index_count: p.indices as u32,
                instance_count: d.instances,
                first_index: d.first_index,
                vertex_offset: d.base_vertex,
                first_instance: d.first_instance,
            },
            streams: [
                res(p.ib, p.ib_generation),
                res(p.vb, p.vb_generation),
                res(p.morph, p.morph_generation),
            ],
            offsets: [d.ib_offset, d.vb_offset, d.morph_offset],
        };
        let input = skin::Input {
            shader_sha256: d.shader_sha256,
            shader_bytes: d.shader_bytes as usize,
            stride: d.vb_stride,
            layout: &skin::CAS_LAYOUT,
            vertex_count: p.vertices as usize,
            vertices: self.vb,
            cb0: self.cb0,
            cb1: self.cb1,
            source_skin: &self.prepared.geometry().skin,
            palette: self.prepared.palette(),
        };
        ownership::decode(
            &mut self.scratch,
            submission,
            &self.prepared,
            self.ib,
            input,
            skin::Morph {
                vertices: self.morph,
                stride: d.morph_stride,
                cb4: self.cb4,
            },
        )
        .map_err(|_| ())
    }
}
fn stage(p: Pass, device_generation: u64) -> R<ownership::Pass> {
    Ok(ownership::Pass {
        generation: p.pass_generation,
        pipeline: ResourceIdentity {
            handle: p.vs,
            generation: p.vs_generation,
            device_generation,
        },
        stage: u16::try_from(p.stage).map_err(|_| ())?,
    })
}
struct Sensor<'a> {
    a: &'a Actor,
    positions: &'a [Vec3],
    commands: &'a [Pass],
    passes: Vec<ownership::Pass>,
    bones: [u32; 60],
    mask: u64,
}
fn rows_equal(buf: &[u8], offset: usize, rows: &[f32]) -> bool {
    buf.get(offset..offset + rows.len() * 4).is_some_and(|s| {
        s.chunks_exact(4)
            .zip(rows)
            .all(|(b, r)| r.is_finite() && b == r.to_le_bytes())
    })
}
fn sensor<'a>(
    b: &mut Budget<'a>,
    a: &'a Actor,
    clock: Clock,
    src: &Parsed<'_>,
    views: &[View<'_>],
) -> R<Sensor<'a>> {
    let s = a.stamp;
    need(
        a.sample == clock
            && s.device == clock.device
            && s.zone == clock.zone
            && s.revision == clock.revision
            && s.frame == clock.frame
            && s.tick == clock.tick
            && s.geom == src.asset.geom.instance
            && s.hair == src.asset.casp.instance
            && s.lod == u64::from(src.asset.lod)
            && s.topology == src.asset.topology
            && ![
                s.owner_stamp,
                s.actor,
                s.sim,
                s.actor_generation,
                s.contact,
                s.palette,
                s.pose,
            ]
            .contains(&0),
    )?;
    let positions = b.array::<Vec3>(a.positions, 250000)?;
    let commands = b.array::<Pass>(a.commands, 6)?;
    let joints = b.array::<Joint>(a.joints, 60)?;
    let mut mask = 0u64;
    let mut bones = [0u32; 60];
    let mut passes = Vec::with_capacity(commands.len());
    for j in joints {
        need(
            j.slot < 60
                && j.bone_hash != 0
                && bones[j.slot as usize] == 0
                && !bones.contains(&j.bone_hash),
        )?;
        bones[j.slot as usize] = j.bone_hash;
        mask |= 1u64 << j.slot;
    }
    let mut stage_mask = 0;
    let mut first_streams = None;
    for p in commands {
        let v = views
            .iter()
            .find(|v| v.d.pass.ordinal == p.ordinal)
            .ok_or(())?;
        let data = v.d;
        // Same handles and posed positions do not guarantee identical
        // normal, tangent or morph lanes between command lists. Verify
        // the complete bound bytes before sharing a correction.
        let streams = (v.ib, v.vb, v.morph, v.cb1.get(..16).ok_or(())?);
        if let Some(first) = first_streams {
            need(streams == first)?;
        } else {
            first_streams = Some(streams);
        }
        need(
            *p == data.pass
                && data.source == a.source
                && data.pose == s.pose
                && positions.len() == p.vertices as usize,
        )?;
        for stream in [
            data.vb,
            data.morph,
            data.cb0.data,
            data.cb1.data,
            data.cb4.data,
            data.ib,
        ] {
            separate(stream, a.positions)?;
            separate(stream, a.joints)?;
        }
        let (stage_bit, start) = match p.stage {
            900 => (2, 64),
            902 => (4, 128),
            931 => (8, 64),
            933 => (16, 128),
            967 => (32, 128),
            992 => (64, 128),
            _ => return Err(()),
        };
        need(stage_mask & stage_bit == 0 && rows_equal(v.cb0, 0, &a.world))?;
        stage_mask |= stage_bit;
        for j in joints {
            need(rows_equal(v.cb0, start + 48 * j.slot as usize, &j.rows))?;
        }
        passes.push(stage(*p, s.device)?);
    }
    need(s.stage_mask == stage_mask)?;
    Ok(Sensor {
        a,
        positions,
        commands,
        passes,
        bones,
        mask,
    })
}
impl Sensor<'_> {
    fn actor<'a>(&'a self, sample: Sample, src: &'a Parsed<'_>) -> ownership::Actor<'a> {
        let s = self.a.stamp;
        ownership::Actor {
            sample,
            key: HairIdentity {
                sim: s.sim,
                mesh: s.geom,
                rig: src.asset.rig,
                material: src.asset.material,
                outfit: s.outfit,
                occult_form: s.form,
                lot_generation: sample.lot,
                device_generation: s.device,
                instance_generation: s.actor_generation,
                lod: src.asset.lod,
            },
            asset: src.asset,
            part: &src.part,
            pose_generation: s.pose,
            positions: self.positions,
            palette: self.mask,
            bones: &self.bones,
            passes: &self.passes,
        }
    }
    fn native(&self, sample: Sample) -> NativeOwner<'_> {
        let s = self.a.stamp;
        NativeOwner {
            sample,
            owner_stamp: s.owner_stamp,
            actor: s.actor,
            sim: s.sim,
            actor_generation: s.actor_generation,
            zone: s.zone,
            client_revision: s.revision,
            outfit: s.outfit,
            form: s.form,
            casp: s.hair,
            palette: s.palette,
            contact: s.contact,
            passes: self.commands,
        }
    }
}
fn verify(s: &Scene, b: &mut Budget) -> R<Witness> {
    let c = s.sample;
    let sample = c.parse()?;
    need(c == s.client_sample && s.dropped == 0 && s.selected_owner != 0)?;
    let catalog_bytes = b.array::<u8>(s.catalog, 64 * MIB)?;
    need(sha256(catalog_bytes).map_err(|_| ())? == s.catalog_sha256)?;
    let catalog = Catalog::open(catalog_bytes, s.game_sha256, s.content_sha256).map_err(|_| ())?;
    let clients = b.array::<Client>(s.clients, MAX_ACTORS)?;
    let actors = b.array::<Actor>(s.actors, MAX_ACTORS)?;
    let draws = b.array::<Draw>(s.draws, MAX_DRAWS)?;
    need(
        s.expected_clients == clients.len() as u64
            && s.expected_actors == actors.len() as u64
            && s.expected_draws == draws.len() as u64,
    )?;
    let roster = clients
        .iter()
        .map(|v| {
            Ok(ClientActor {
                sim: v.sim,
                actor: v.actor,
                form: v.form,
                category: v.category,
                index: v.index,
                parts: b.array::<u64>(v.parts, 512)?,
            })
        })
        .collect::<R<Vec<_>>>()?;
    let sources = b
        .array::<Source>(s.sources, actors.len())?
        .iter()
        .map(|&v| source(b, v, s.game_sha256))
        .collect::<R<Vec<_>>>()?;
    let mut views = draws
        .iter()
        .map(|d| View::new(b, d, c, &catalog, &sources))
        .collect::<R<Vec<_>>>()?;
    let mut sensors = Vec::with_capacity(actors.len());
    let mut used = vec![false; draws.len()];
    for (i, a) in actors.iter().enumerate() {
        need(
            !actors[..i]
                .iter()
                .any(|other| other.stamp.owner_stamp == a.stamp.owner_stamp),
        )?;
        let src = sources
            .get(usize::try_from(a.source).map_err(|_| ())?)
            .ok_or(())?;
        let row = roster.iter().find(|r| r.sim == a.stamp.sim).ok_or(())?;
        need(row.actor == a.stamp.actor)?;
        let actor = sensor(b, a, c, src, &views)?;
        for p in actor.commands {
            let at = draws
                .iter()
                .position(|d| d.pass.ordinal == p.ordinal)
                .ok_or(())?;
            need(!used[at])?;
            used[at] = true;
        }
        sensors.push(actor);
    }
    need(used.iter().all(|x| *x))?;
    let decoded = views
        .iter_mut()
        .map(|v| v.decode(sample, sources[v.d.source as usize].asset))
        .collect::<R<Vec<_>>>()?;
    let subjects = sensors
        .iter()
        .map(|v| v.actor(sample, &sources[v.a.source as usize]))
        .collect::<Vec<_>>();
    let scene = ownership::Scene {
        sample,
        actors: &subjects,
        draws: &decoded,
        actor_count: actors.len(),
        submission_count: draws.len(),
        dropped: 0,
    };
    let client = ClientRoster {
        mode: sample.mode,
        zone: c.zone,
        revision: c.revision,
        actors: &roster,
    };
    let selected = sensors
        .iter()
        .find(|a| a.a.stamp.owner_stamp == s.selected_owner)
        .ok_or(())?;
    let mut witness = Witness::mint(&scene, client, selected.native(sample)).map_err(|_| ())?;
    need(witness.matches(&selected.a.stamp))?;
    let mut pins = Vec::with_capacity(selected.commands.len());
    for command in selected.commands {
        let d = draws
            .iter()
            .find(|d| d.pass.ordinal == command.ordinal)
            .ok_or(())?;
        pins.push([d.cb0, d.cb1, d.cb4].map(|v| {
            [
                v.handle,
                v.lifetime,
                v.revision,
                v.offset,
                v.data.bytes as u64,
            ]
        }));
    }
    witness.constants = pins.into_boxed_slice();
    witness.origin = Some([
        sources[selected.a.source as usize]
            .asset
            .profile
            .semantic_qualification_sha256,
        s.game_sha256,
        s.content_sha256,
    ]);
    Ok(witness)
}
// Bound retained bridge state to a single frame. A frame label cannot be
// recycled or retagged to bypass a previous refusal. Retired IDs are never
// reused, including after the native consumer has already released them.
struct Gate {
    current: Option<Clock>,
    issued: Vec<(u64, usize)>,
}
static GATE: Mutex<Gate> = Mutex::new(Gate {
    current: None,
    issued: Vec::new(),
});
impl Gate {
    fn advance(&mut self, clock: Clock) -> R<()> {
        if let Some(old) = self.current {
            if clock == old {
                return Ok(());
            }
            need(
                clock.epoch > old.epoch
                    || (clock.epoch == old.epoch
                        && clock.frame > old.frame
                        && clock.tick >= old.tick
                        && clock.revision >= old.revision
                        && clock.scene >= old.scene
                        && clock.zone == old.zone
                        && clock.lot == old.lot
                        && clock.device == old.device
                        && clock.mode == old.mode),
            )?;
        }
        for (_, handle) in self.issued.drain(..) {
            thp_render_witness_drop_v1(handle as *mut Handle);
        }
        self.current = Some(clock);
        Ok(())
    }
}
unsafe fn prepare(input: *const Scene, out: *mut *mut Handle) -> R<*mut Handle> {
    let dst = Span {
        data: out.cast(),
        bytes: size_of::<*mut Handle>(),
    };
    need(input.is_aligned())?;
    separate(
        Span {
            data: input.cast(),
            bytes: size_of::<Scene>(),
        },
        dst,
    )?;
    // SAFETY: the caller owns an initialized, aligned, stable Scene for this call.
    let s = unsafe { &*input };
    need(s.abi_bytes as usize == size_of::<Scene>() && s.version == 1)?;
    s.sample.parse()?;
    let mut gate = GATE.lock().map_err(|_| ())?;
    gate.advance(s.sample)?;
    need(gate.issued.len() < MAX_ACTORS && !gate.issued.iter().any(|x| x.0 == s.selected_owner))?;
    let mut budget = Budget {
        _scene: s,
        remaining: 512 * MIB,
        out: dst,
        vertices: 2_000_000,
    };
    let witness = verify(s, &mut budget)?;
    gate.issued.try_reserve(1).map_err(|_| ())?;
    let handle = witness.into_raw();
    need(!handle.is_null())?;
    gate.issued.push((s.selected_owner, handle as usize));
    Ok(handle)
}
/// # Safety
/// The complete scene and all nested spans must be readable, initialized,
/// immutable x64 objects for the duration of the call. The aligned output
/// handle must be writable and disjoint from all inputs. Worker only.
#[no_mangle]
pub unsafe extern "C" fn thp_render_witness_prepare_v1(
    input: *const Scene,
    out: *mut *mut Handle,
) -> u32 {
    if out.is_null() || !out.is_aligned() || range(out as usize, size_of::<*mut Handle>()).is_err()
    {
        return 0;
    }
    if !input.is_null()
        && separate(
            Span {
                data: input.cast(),
                bytes: size_of::<Scene>(),
            },
            Span {
                data: out.cast(),
                bytes: size_of::<*mut Handle>(),
            },
        )
        .is_err()
    {
        return 0;
    }
    // SAFETY: caller guarantees the complete ABI memory contract above.
    let handle = catch_unwind(|| unsafe { prepare(input, out) })
        .ok()
        .and_then(Result::ok)
        .unwrap_or(ptr::null_mut());
    // SAFETY: output is writable and no input borrow survives prepare().
    unsafe {
        out.write(handle);
    }
    u32::from(!handle.is_null())
}
#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use crate::render_witness::{
        tests::with_buffers, thp_render_witness_check_v1, thp_render_witness_pass_v1,
    };
    fn span<T>(data: &[T]) -> Span {
        Span {
            data: data.as_ptr().cast(),
            bytes: std::mem::size_of_val(data),
        }
    }
    fn one<T>(data: &T) -> Span {
        span(slice::from_ref(data))
    }
    fn resource(kind: u32, instance: u64, data: &[u8]) -> Resource {
        Resource {
            kind,
            instance,
            group: 0,
            payload: span(data),
            pin: sha256(data).unwrap(),
        }
    }
    fn casp() -> Vec<u8> {
        let mut v = vec![0; 57];
        v[..4].copy_from_slice(&27u32.to_le_bytes());
        v.extend(2u32.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.extend(12408u32.to_le_bytes());
        v.extend([0; 10]);
        v.extend([1, 0, 0, 0, 0, 0, 0, 1, 1]);
        v.extend([0; 12]);
        let offset = (v.len() - 8) as u32;
        v[4..8].copy_from_slice(&offset.to_le_bytes());
        v.push(2);
        v.extend([0; 16]);
        v.extend(43u64.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.extend(0x015a1849u32.to_le_bytes());
        v
    }
    fn rig() -> Vec<u8> {
        let mut v = vec![];
        for n in [3u32, 1, 1] {
            v.extend(n.to_le_bytes());
        }
        for x in [0f32, 0., 0., 0., 0., 0., 1., 1., 1., 1.] {
            v.extend(x.to_le_bytes());
        }
        v.extend(1u32.to_le_bytes());
        v.push(b'A');
        for n in [u32::MAX, u32::MAX, 19, 0, 0] {
            v.extend(n.to_le_bytes());
        }
        v
    }
    #[test]
    fn real_layout_requires_complete_current_input() {
        with_buffers(|native, _, o, b| {
            let geom = b.geom;
            let casp = casp();
            let rig = rig();
            assert!(profile::decode_casp(&casp).is_ok());
            let mut scalp = geom.to_vec();
            scalp[20] = 1;
            let src = Source {
                casp: resource(0x034aeecb, 42, &casp),
                geom: resource(0x015a1849, 43, geom),
                rig: resource(0x8eaf13de, 44, &rig),
                scalp: resource(0x015a1849, 45, &scalp),
                material: 33,
                material_revision: 1,
                morph_revision: 1,
                topology: 3,
                lod: 0,
            };
            let sample = Clock {
                epoch: 1,
                scene: 3,
                lot: 2,
                frame: 4,
                tick: 5,
                device: 1,
                zone: 7,
                revision: 8,
                mode: 2,
            };
            let stamp = Stamp {
                owner_stamp: 55,
                sim: 1,
                hair: 42,
                actor: 11,
                zone: 7,
                revision: 8,
                outfit: 0,
                form: 5,
                geom: 43,
                lod: 0,
                frame: 4,
                tick: 5,
                pose: 6,
                topology: 3,
                palette: 33,
                device: 1,
                actor_generation: 8,
                contact: 44,
                stage_mask: 72,
            };
            let client = Client {
                sim: 1,
                actor: 11,
                form: 5,
                category: 0,
                index: 0,
                parts: span(&[41u64, 42]),
            };
            let joint = Joint {
                slot: 0,
                bone_hash: 19,
                rows: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            };
            let actor = Actor {
                sample,
                stamp,
                source: 0,
                world: [
                    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
                ],
                positions: span(native.actors[0].positions),
                joints: one(&joint),
                commands: span(o.passes),
            };
            let layout = skin::CAS_LAYOUT.map(|e| {
                let mut name = [0; 16];
                name[..e.semantic.len()].copy_from_slice(e.semantic.as_bytes());
                Element {
                    semantic: name,
                    index: e.semantic_index,
                    format: e.format,
                    offset: e.offset,
                    slot: e.slot,
                    per_instance: 0,
                    step_rate: 0,
                }
            });
            let cb = |handle, data| Constants {
                handle,
                lifetime: 1,
                revision: 1,
                context: 23,
                offset: 0,
                data,
            };
            let a = Draw {
                sample,
                pass: o.passes[0],
                source: 0,
                pose: 6,
                phase: 1,
                first_index: 0,
                base_vertex: 0,
                first_instance: 0,
                instances: 1,
                ib_width: 2,
                vb_stride: 36,
                morph_stride: 16,
                shader_bytes: 4024,
                ib_offset: 0,
                vb_offset: 0,
                morph_offset: 0,
                reserved: 0,
                shader_sha256: skin::VS992,
                layout: span(&layout),
                ib: span(b.ib),
                vb: span(b.vb),
                morph: span(b.morph),
                cb0: cb(31, span(b.cb)),
                cb1: cb(32, span(b.cb1)),
                cb4: cb(33, span(b.cb4)),
            };
            let shadow = Draw {
                pass: o.passes[1],
                shader_sha256: skin::VS931,
                shader_bytes: 1756,
                ..a
            };
            let draws = [a, shadow];
            let s = Scene {
                abi_bytes: size_of::<Scene>() as u32,
                version: 1,
                sample,
                client_sample: sample,
                selected_owner: 55,
                expected_clients: 1,
                expected_actors: 1,
                expected_draws: 2,
                dropped: 0,
                game_sha256: [1; 32],
                content_sha256: [2; 32],
                catalog_sha256: sha256(b.catalog).unwrap(),
                catalog: span(b.catalog),
                sources: one(&src),
                clients: one(&client),
                actors: one(&actor),
                draws: span(&draws),
            };

            let prepare = |scene: Scene| {
                let mut handle = ptr::null_mut();
                // SAFETY: all spans are borrowed from this live fixture through the call.
                let ok = unsafe { thp_render_witness_prepare_v1(&scene, &mut handle) };
                assert_eq!(ok, u32::from(!handle.is_null()));
                handle
            };
            for malformed in [
                Scene { dropped: 1, ..s },
                Scene {
                    expected_actors: 2,
                    ..s
                },
                Scene {
                    expected_draws: 1,
                    ..s
                },
                Scene {
                    catalog_sha256: [0; 32],
                    ..s
                },
                Scene {
                    expected_clients: 2,
                    ..s
                },
            ] {
                assert!(prepare(malformed).is_null());
            }
            let mut changed = joint;
            changed.rows[11] = 0.1;
            let mut points = native.actors[0].positions.to_vec();
            points[0].y = 0.001;
            let mut commands = o.passes.to_vec();
            commands[0].execution += 1;
            for bad in [
                Actor {
                    joints: one(&changed),
                    ..actor
                },
                Actor {
                    positions: span(&points),
                    ..actor
                },
                Actor {
                    commands: span(&commands),
                    ..actor
                },
                Actor {
                    stamp: Stamp {
                        revision: 7,
                        ..stamp
                    },
                    ..actor
                },
            ] {
                assert!(prepare(Scene {
                    actors: one(&bad),
                    ..s
                })
                .is_null());
            }
            // Positions and active weights still match here. The first
            // changed byte is tangent X, the second is a morph normal.
            let mut other_base = b.vb.to_vec();
            other_base[28] ^= 1;
            let mut other_morph = b.morph.to_vec();
            other_morph[8] ^= 1;
            for changed in [
                Draw {
                    vb: span(&other_base),
                    ..shadow
                },
                Draw {
                    morph: span(&other_morph),
                    ..shadow
                },
            ] {
                let mismatched = [a, changed];
                assert!(prepare(Scene {
                    draws: span(&mismatched),
                    ..s
                })
                .is_null());
            }
            let mut late = layout;
            late[1].format = 1;
            for bad in [
                Draw { phase: 2, ..a },
                Draw {
                    layout: span(&late),
                    ..a
                },
                Draw { vb_stride: 32, ..a },
                Draw {
                    morph_stride: 12,
                    ..a
                },
                Draw {
                    first_index: 1,
                    ..a
                },
                Draw {
                    cb0: Constants {
                        context: 67,
                        ..a.cb0
                    },
                    ..a
                },
                Draw {
                    morph: span(&[0u8; 16]),
                    ..a
                },
                Draw {
                    shader_sha256: skin::VS931,
                    ..a
                },
            ] {
                assert!(prepare(Scene {
                    draws: span(&[bad, shadow]),
                    ..s
                })
                .is_null());
            }
            let mut bad = src;
            bad.casp.pin[0] ^= 1;
            assert!(prepare(Scene {
                sources: one(&bad),
                ..s
            })
            .is_null());
            let handle = prepare(s);
            assert!(!handle.is_null());
            assert!(prepare(s).is_null());
            use crate::render_witness::thp_render_witness_origin_v1 as origin;
            let expected = [src.casp.pin, s.game_sha256, s.content_sha256];
            assert_eq!(unsafe { origin(handle, &expected) }, 1);
            for i in 0..3 {
                let mut stale = expected;
                stale[i][0] ^= 1;
                assert_eq!(unsafe { origin(handle, &stale) }, 0);
            }
            use crate::render_witness::thp_render_witness_buffer_v1 as check;
            for p in o.passes {
                for (slot, id, len) in [(0, 31, 3072), (1, 32, 16), (4, 33, 208)] {
                    assert_eq!(check(handle, p.ordinal, slot, id, 1, 1, 0, len), 1);
                    assert_eq!(check(handle, p.ordinal, slot, id, 2, 1, 0, len), 0);
                    assert_eq!(check(handle, p.ordinal, slot, id, 1, 2, 0, len), 0);
                    assert_eq!(check(handle, p.ordinal, slot, id, 1, 1, 16, len), 0);
                    assert_eq!(check(handle, p.ordinal, slot, id, 1, 1, 0, len + 16), 0);
                    assert_eq!(check(handle, p.ordinal, slot, id + 1, 1, 1, 0, len), 0);
                    assert_eq!(check(handle, p.ordinal + 2, slot, id, 1, 1, 0, len), 0);
                }
                assert_eq!(check(handle, p.ordinal, 3, 31, 1, 1, 0, 3072), 0);
            }
            // SAFETY: the four query structs are live for all calls.
            unsafe {
                for p in o.passes {
                    assert_eq!(thp_render_witness_pass_v1(handle, &stamp, p), 1);
                }
                // Frame 5: two different actor identities with identical hair,
                // topology, pose and shared resource handles. Even distinct
                // command reservations cannot establish geometric ownership.
                let later = Clock { frame: 5, ..sample };
                let first_stamp = Stamp { frame: 5, ..stamp };
                let second_stamp = Stamp {
                    owner_stamp: 56,
                    sim: 2,
                    actor: 12,
                    actor_generation: 9,
                    ..first_stamp
                };
                let second_client = Client { sim: 2, actor: 12, ..client };
                let second_passes = [o.passes[0], o.passes[1]].map(|p| Pass {
                    ordinal: p.ordinal + 10,
                    command_list: p.command_list + 10,
                    execution: p.execution + 10,
                    ..p
                });
                let actors = [
                    Actor { sample: later, stamp: first_stamp, ..actor },
                    Actor {
                        sample: later,
                        stamp: second_stamp,
                        commands: span(&second_passes),
                        ..actor
                    },
                ];
                let clients = [client, second_client];
                let all_draws = [
                    Draw { sample: later, ..a },
                    Draw { sample: later, pass: second_passes[0], ..a },
                    Draw { sample: later, ..shadow },
                    Draw { sample: later, pass: second_passes[1], ..shadow },
                ];
                let both = Scene {
                    sample: later,
                    client_sample: later,
                    expected_clients: 2,
                    expected_actors: 2,
                    expected_draws: 4,
                    clients: span(&clients),
                    actors: span(&actors),
                    draws: span(&all_draws),
                    ..s
                };
                assert!(prepare(both).is_null());
                assert!(prepare(Scene { selected_owner: 56, ..both }).is_null());
                assert_eq!(thp_render_witness_check_v1(handle, &stamp), 0);
                assert_eq!(thp_render_witness_pass_v1(handle, &stamp, &o.passes[0]), 0);
                // Preserve the direct malformed-clock check independently of
                // the complete, ambiguous two-owner census above.
                assert!(prepare(Scene { sample: later, ..s }).is_null());
                assert!(prepare(s).is_null());

                // Frame 6: A retired; B may reuse the same command-list
                // addresses and assets, but its execution and owner generation
                // remain distinct. These are synthetic producer records only.
                let next = Clock { frame: 6, tick: 6, ..later };
                let next_stamp = Stamp { frame: 6, tick: 6, ..second_stamp };
                let next_passes = [o.passes[0], o.passes[1]].map(|p| Pass {
                    execution: p.execution + 20,
                    ..p
                });
                let replacement = Actor {
                    sample: next,
                    stamp: next_stamp,
                    commands: span(&next_passes),
                    ..actor
                };
                let replacement_draws = [
                    Draw { sample: next, pass: next_passes[0], ..a },
                    Draw { sample: next, pass: next_passes[1], ..shadow },
                ];
                let current = Scene {
                    sample: next,
                    client_sample: next,
                    selected_owner: 56,
                    clients: one(&second_client),
                    actors: one(&replacement),
                    draws: span(&replacement_draws),
                    ..s
                };
                let next_handle = prepare(current);
                assert!(!next_handle.is_null());
                assert_ne!(handle, next_handle);
                assert_eq!(thp_render_witness_check_v1(next_handle, &next_stamp), 1);
                assert_eq!(thp_render_witness_check_v1(next_handle, &stamp), 0);
                assert_eq!(thp_render_witness_pass_v1(next_handle, &next_stamp, &o.passes[0]), 0);
                assert_eq!(thp_render_witness_pass_v1(next_handle, &next_stamp, &next_passes[0]), 1);
                assert!(prepare(both).is_null());
                assert!(prepare(current).is_null());
                thp_render_witness_drop_v1(next_handle);
                assert_eq!(thp_render_witness_check_v1(next_handle, &next_stamp), 0);
                assert!(prepare(current).is_null());
            }
        })
    }
}
