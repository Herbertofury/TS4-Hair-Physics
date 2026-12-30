//! Private opt-in QA capture for a single freshly initialized pose stream.
//! One segment per identity or continuity change. Serialize sampled positions,
//! not package files, names, saves or native pointers. Replay stays offline
//! and never returns draw permissions. Pin finished bytes externally by SHA256.
use crate::{
    capsule::{Capsule, ProjectionConfig},
    guide_builder::GuideLayout,
    instance::{FrameError, PosedInstance, StepInput},
    mesh_contact::{MeshContactEvidence, MeshContactLimits},
    native_draw::{
        DrawArguments, DrawIdentity, FullMeshContactCertificate, NativeBindingProof,
        ResourceIdentity,
    },
    posed_surface::{SurfaceBvh, SurfaceEvidence},
    runtime::{ActivationProof, CompletedFrame, HairIdentity},
    solver::{Config, StylePhysics, Vec3},
};
use std::io::{Cursor, Write};
pub const MAGIC: [u8; 8] = *b"HPOSED01";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub game_sha256: [u8; 32],
    pub artifact_sha256: [u8; 32],
    /// Exact geometry, ordered guide bindings and triangle topology.
    pub profile_sha256: [u8; 32],
}
impl Source {
    fn valid(self) -> bool {
        [self.game_sha256, self.artifact_sha256, self.profile_sha256]
            .iter()
            .all(|s| *s != [0; 32])
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Budget,
    Corrupt,
    WrongSource,
    Stale,
    Setup,
    Mismatch(u64),
}
type Result<T> = std::result::Result<T, Error>;
type Sink<'a> = Cursor<&'a mut [u8]>;
fn put(w: &mut Sink<'_>, bytes: &[u8]) -> Result<()> {
    w.write_all(bytes).map_err(|_| Error::Budget)
}
trait Wire: Sized {
    fn write(&self, w: &mut Sink<'_>) -> Result<()>;
    fn read(r: &mut &[u8]) -> Result<Self>;
}
impl<const N: usize> Wire for [u8; N] {
    fn write(&self, w: &mut Sink<'_>) -> Result<()> {
        put(w, self)
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        let (part, next) = r.split_at_checked(N).ok_or(Error::Corrupt)?;
        *r = next;
        part.try_into().map_err(|_| Error::Corrupt)
    }
}
macro_rules! primitives {
 ($($t:ty),*)=>{$(
 impl Wire for $t {
 fn write(&self,w:&mut Sink<'_>)->Result<()>{put(w,&self.to_le_bytes())}
 fn read(r:&mut &[u8])->Result<Self>{Ok(Self::from_le_bytes(Wire::read(r)?))}
 }
 )*}
}
primitives!(f32, u64, i32, u32, u8);
impl Wire for bool {
    fn write(&self, w: &mut Sink<'_>) -> Result<()> {
        (*self as u8).write(w)
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        match u8::read(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Corrupt),
        }
    }
}
impl Wire for usize {
    fn write(&self, w: &mut Sink<'_>) -> Result<()> {
        u32::try_from(*self).map_err(|_| Error::Budget)?.write(w)
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        Ok(u32::read(r)? as usize)
    }
}
impl Wire for [u32; 3] {
    fn write(&self, w: &mut Sink<'_>) -> Result<()> {
        for n in self {
            n.write(w)?;
        }
        Ok(())
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        Ok([u32::read(r)?, u32::read(r)?, u32::read(r)?])
    }
}
// Explicit little-endian schema. No padding or compiler layout assumptions.
macro_rules! fields {
 ($($name:ident{$($field:ident),+}),* $(,)?) => {$(
 impl Wire for $name {
 fn write(&self,w:&mut Sink<'_>)->Result<()>{$(self.$field.write(w)?;)+ Ok(())}
 fn read(r:&mut &[u8])->Result<Self>{Ok(Self{$($field:Wire::read(r)?),+})}
 }
 )*}
}
fields!(
    Source {
        game_sha256,
        artifact_sha256,
        profile_sha256
    },
    Capsule {
        previous_a,
        previous_b,
        current_a,
        current_b,
        radius
    },
    ProjectionConfig {
        margin,
        tolerance,
        max_correction,
        iterations,
        max_subdivision,
        max_samples
    },
    MeshContactEvidence {
        exact_previous_and_current_realized_mesh,
        exact_indexed_triangle_list,
        same_verified_coordinate_space,
        complete_relevant_collider_set,
        linear_motion_samples_verified,
        previous_collider_generation,
        current_collider_generation,
        collider_count
    },
    MeshContactLimits {
        clearance,
        max_checks,
        max_time_depth,
        max_face_depth
    },
    ResourceIdentity {
        handle,
        generation,
        device_generation
    },
    DrawArguments {
        index_count,
        instance_count,
        first_index,
        vertex_offset,
        first_instance
    },
    DrawIdentity {
        hair,
        context_generation,
        original_vertex,
        original_index,
        pipeline,
        pass_generation,
        pose_generation,
        topology_generation,
        collider_generation,
        vertex_count,
        position_slot,
        stride,
        position_offset,
        args
    },
    FullMeshContactCertificate {
        hair,
        pose_generation,
        topology_generation,
        collider_generation,
        frame_tick,
        vertex_count,
        index_count,
        every_displaced_vertex_and_face_verified,
        every_relevant_current_collider_verified,
        no_disallowed_penetration
    },
    NativeBindingProof {
        activation,
        evaluated_vertex_order,
        coordinate_space,
        position_and_normal_contract,
        all_required_passes,
        original_index_and_other_streams,
        mod_owned_stream,
        no_gpu_readback_or_wait,
        full_mesh_contact
    },
    SurfaceEvidence {
        mesh,
        previous_side_verified
    },
    HairIdentity {
        sim,
        mesh,
        rig,
        material,
        outfit,
        occult_form,
        lot_generation,
        device_generation,
        instance_generation,
        lod
    },
    ActivationProof {
        installed_patch_verified,
        renderer_verified,
        exact_hair_draw_verified,
        actual_pose_and_morph_generation_verified,
        exclusive_deformation_ownership_verified,
        body_physics_present,
        body_physics_pose_interop_verified
    },
    Vec3 { x, y, z },
    Config {
        dt,
        damping,
        gravity,
        stretch_compliance,
        bend_compliance,
        iterations
    },
    StylePhysics {
        stretch_scale,
        bend_scale,
        damping_scale,
        twist_compliance,
        shape_compliance,
        inverse_mass_scale,
        static_friction,
        dynamic_friction
    },
);
impl<T: Wire> Wire for Option<T> {
    fn write(&self, w: &mut Sink<'_>) -> Result<()> {
        self.is_some().write(w)?;
        if let Some(v) = self {
            v.write(w)?;
        }
        Ok(())
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        if bool::read(r)? {
            Ok(Some(T::read(r)?))
        } else {
            Ok(None)
        }
    }
}
fn slice<T: Wire>(w: &mut Sink<'_>, values: &[T]) -> Result<()> {
    values.len().write(w)?;
    for v in values {
        v.write(w)?;
    }
    Ok(())
}
trait ArrayItem: Wire {
    const SIZE: usize;
}
impl ArrayItem for Vec3 {
    const SIZE: usize = 12;
}
impl ArrayItem for [u32; 3] {
    const SIZE: usize = 12;
}
impl ArrayItem for Capsule {
    const SIZE: usize = 52;
}
impl ArrayItem for StylePhysics {
    const SIZE: usize = 32;
}
fn array<T: ArrayItem>(r: &mut &[u8], maximum: usize) -> Result<Vec<T>> {
    let n = usize::read(r)?;
    if n > maximum || n > r.len() / T::SIZE {
        return Err(Error::Budget);
    }
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Budget)?;
    for _ in 0..n {
        v.push(T::read(r)?);
    }
    Ok(v)
}
// Pseudonymize Sim and replace native handles with role ordinals.
fn private_draw(mut d: DrawIdentity) -> DrawIdentity {
    d.hair.sim = 1;
    d.original_vertex.handle = 1;
    d.original_index.handle = 2;
    d.pipeline.handle = 3;
    d
}
fn cert(mut c: FullMeshContactCertificate) -> FullMeshContactCertificate {
    c.hair.sim = 1;
    c
}
pub struct Recorder {
    bytes: Vec<u8>,
    used: usize,
    hair: HairIdentity,
    tick: u64,
    frames: u32,
    failed: bool,
}
// Distinguish fallback causes as well as accepted vs. rejected. In
// particular, a rejected certificate is never equivalent to stale input.
fn reason(result: &std::result::Result<FullMeshContactCertificate, FrameError>) -> (u8, usize) {
    use crate::mesh_contact::MeshContactError as M;
    use crate::solver::DrivenError as D;
    use FrameError::*;
    match result {
        Ok(_) => (0, 0),
        Err(Unverified) => (1, 0),
        Err(Stale) => (2, 0),
        Err(Layout) => (3, 0),
        Err(Capacity) => (4, 0),
        Err(Busy) => (5, 0),
        Err(Deform(_)) => (6, 0),
        Err(Contact(error)) => (
            match error {
                M::Invalid => 7,
                M::Evidence => 8,
                M::Penetration => 9,
                M::Unresolved => 10,
                M::Budget => 11,
            },
            0,
        ),
        Err(Guide(i, error)) => (
            match error {
                D::Invalid => 12,
                D::StaleRoot => 13,
                D::StalePose => 14,
                D::Capacity => 15,
                D::Surface(_) => 16,
                D::CorrectionLimit(_) => 17,
                D::VelocityLimit(_) => 18,
                D::Projection(..) => 19,
                D::Contact(..) => 20,
                D::Constraint(_) => 21,
            },
            *i,
        ),
    }
}
const MAX_BYTES: usize = 512 * 1024 * 1024;
impl Recorder {
    /// Allocate once off the render thread, before the first solver tick.
    pub fn new(
        budget: usize,
        source: Source,
        draw: DrawIdentity,
        initial: &CompletedFrame,
    ) -> Result<Self> {
        if !source.valid() {
            return Err(Error::WrongSource);
        }
        if budget > MAX_BYTES {
            return Err(Error::Budget);
        }
        if !draw.valid() || !matches_frame(draw, initial.tick, initial) {
            return Err(Error::Stale);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(budget).map_err(|_| Error::Budget)?;
        bytes.resize(budget, 0);
        let mut w = Cursor::new(bytes.as_mut_slice());
        MAGIC.write(&mut w)?;
        0u32.write(&mut w)?;
        source.write(&mut w)?;
        private_draw(draw).write(&mut w)?;
        initial.tick.write(&mut w)?;
        slice(&mut w, &initial.positions)?;
        let used = w.position() as usize;
        Ok(Self {
            bytes,
            used,
            hair: draw.hair,
            tick: initial.tick,
            frames: 0,
            failed: false,
        })
    }
    /// Worker only. Failed writes poison the entire segment. No partial clip.
    pub fn record(
        &mut self,
        input: StepInput<'_>,
        instance: &PosedInstance,
        result: &std::result::Result<FullMeshContactCertificate, FrameError>,
    ) -> Result<()> {
        let output = instance.frame();
        if self.failed {
            return Err(Error::Stale);
        }
        self.failed = true;
        if input.draw.hair != self.hair
            || !input.draw.valid()
            || input.tick <= self.tick
            || output.key != self.hair
            || instance.certificate() != result.as_ref().ok().copied()
            || result.as_ref().is_ok_and(|c| {
                c.hair != self.hair || !matches_frame(input.draw, input.tick, output)
            })
            || input
                .proof
                .full_mesh_contact
                .is_some_and(|c| c.hair != self.hair)
        {
            return Err(Error::Stale);
        }
        let mut w = Cursor::new(&mut self.bytes[self.used..]);
        private_draw(input.draw).write(&mut w)?;
        input.tick.write(&mut w)?;
        slice(&mut w, input.vertices)?;
        input.inertia.write(&mut w)?;
        slice(&mut w, input.capsules)?;
        input.surfaces.len().write(&mut w)?;
        for surface in input.surfaces {
            let (topology, prev_gen, current_gen, prev, current, faces) =
                surface.captured_motion().ok_or(Error::Stale)?;
            topology.write(&mut w)?;
            prev_gen.write(&mut w)?;
            current_gen.write(&mut w)?;
            slice(&mut w, prev)?;
            slice(&mut w, current)?;
            surface.triangle_count().write(&mut w)?;
            for tri in faces {
                tri.write(&mut w)?;
            }
        }
        input.cfg.write(&mut w)?;
        slice(&mut w, input.styles)?;
        input.projection.write(&mut w)?;
        input.evidence.write(&mut w)?;
        input.limits.write(&mut w)?;
        input.max_displacement.write(&mut w)?;
        let mut proof = input.proof;
        proof.full_mesh_contact = proof.full_mesh_contact.map(cert);
        proof.write(&mut w)?;
        let (code, guide) = reason(result);
        code.write(&mut w)?;
        guide.write(&mut w)?;
        result.as_ref().ok().copied().map(cert).write(&mut w)?;
        output.tick.write(&mut w)?;
        output.pose_generation.write(&mut w)?;
        output.topology_generation.write(&mut w)?;
        output.collider_generation.write(&mut w)?;
        instance.guides().len().write(&mut w)?;
        for guide in instance.guides() {
            slice(&mut w, guide.positions())?;
            let (history, dt) = guide.history();
            slice(&mut w, history)?;
            dt.write(&mut w)?;
        }
        slice(&mut w, &output.positions)?;
        self.used += w.position() as usize;
        self.tick = input.tick;
        self.frames += 1;
        self.failed = false;
        Ok(())
    }
    pub fn finish(mut self) -> Result<Vec<u8>> {
        if self.failed || self.frames == 0 {
            return Err(Error::Stale);
        }
        self.bytes[8..12].copy_from_slice(&self.frames.to_le_bytes());
        self.bytes.truncate(self.used);
        Ok(self.bytes)
    }
}
fn matches_frame(draw: DrawIdentity, tick: u64, frame: &CompletedFrame) -> bool {
    frame.key == draw.hair
        && frame.tick == tick
        && frame.pose_generation == draw.pose_generation
        && frame.topology_generation == draw.topology_generation
        && frame.collider_generation == draw.collider_generation
        && frame.positions.len() == draw.vertex_count as usize
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub accepted: u32,
    pub fallback: u32,
    pub changed_output_frames: u32,
    pub changed_decisions: u32,
}
fn surfaces(r: &mut &[u8]) -> Result<Vec<SurfaceBvh>> {
    let count = usize::read(r)?;
    if count > 4096 {
        return Err(Error::Budget);
    }
    let mut result = Vec::new();
    let mut face_budget = 2_000_000;
    let mut vertex_budget = 1_000_000;
    for _ in 0..count {
        let topology = u64::read(r)?;
        let first = u64::read(r)?;
        let second = u64::read(r)?;
        let previous = array::<Vec3>(r, vertex_budget)?;
        let current = array::<Vec3>(r, previous.len())?;
        let triangles = array::<[u32; 3]>(r, face_budget)?;
        vertex_budget -= previous.len();
        face_budget -= triangles.len();
        let mut bvh = SurfaceBvh::from_captured_order(&triangles, &previous, topology)
            .map_err(|_| Error::Corrupt)?;
        bvh.refit(&previous, &current, topology, first, second)
            .map_err(|_| Error::Corrupt)?;
        result.push(bvh);
    }
    Ok(result)
}
/// Replay a private clip through the production posed solver and contact
/// certificate. Match caller-supplied provenance before accepting any input.
/// Capsule capacity must match the recorded instance to reproduce rejections.
pub fn verify(
    bytes: &[u8],
    source: Source,
    layout: GuideLayout,
    triangles: Vec<[u32; 3]>,
    capacity: usize,
) -> Result<Report> {
    run(bytes, source, layout, triangles, capacity, None)
}
/// First verify the unmodified trajectory, then vary capsule positions only.
/// Compare actual geometry and decisions separately. A rejected replacement
/// does not establish any visible motion.
pub fn compare_capsules(
    bytes: &[u8],
    source: Source,
    layout: GuideLayout,
    triangles: Vec<[u32; 3]>,
    capacity: usize,
    change: &mut dyn FnMut(u64, &mut [Capsule]),
) -> Result<Report> {
    verify(bytes, source, layout.clone(), triangles.clone(), capacity)?;
    run(bytes, source, layout, triangles, capacity, Some(change))
}
type Edit<'a> = Option<&'a mut dyn FnMut(u64, &mut [Capsule])>;
fn run(
    mut bytes: &[u8],
    source: Source,
    layout: GuideLayout,
    triangles: Vec<[u32; 3]>,
    capacity: usize,
    mut change: Edit<'_>,
) -> Result<Report> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Budget);
    }
    let r = &mut bytes;
    if <[u8; 8]>::read(r)? != MAGIC {
        return Err(Error::Corrupt);
    }
    let n = u32::read(r)?;
    if n == 0 || n as usize > r.len() / 128 {
        return Err(Error::Corrupt);
    }
    if !source.valid() || Source::read(r)? != source {
        return Err(Error::WrongSource);
    }
    let initial = DrawIdentity::read(r)?;
    if !initial.valid() {
        return Err(Error::Corrupt);
    }
    let mut last = u64::read(r)?;
    let v = array::<Vec3>(r, 1_000_000)?;
    let guides = layout.chains.len();
    let mut engine = PosedInstance::new(initial, last, &v, layout, triangles, capacity)
        .map_err(|_| Error::Setup)?;
    let mut report = Report::default();
    for _ in 0..n {
        let draw = DrawIdentity::read(r)?;
        let tick = u64::read(r)?;
        if tick <= last || draw.hair != initial.hair || !draw.valid() {
            return Err(Error::Stale);
        }
        last = tick;
        let vertices = array::<Vec3>(r, 1_000_000)?;
        let inertia = Vec3::read(r)?;
        let mut capsules = array::<Capsule>(r, 1_000_000)?;
        if let Some(edit) = change.as_mut() {
            edit(tick, &mut capsules);
        }
        let surfaces = surfaces(r)?;
        let cfg = Config::read(r)?;
        let styles = array::<StylePhysics>(r, guides)?;
        let projection = ProjectionConfig::read(r)?;
        let input = StepInput {
            draw,
            tick,
            vertices: &vertices,
            inertia,
            capsules: &capsules,
            surfaces: &surfaces,
            cfg: &cfg,
            styles: &styles,
            projection: &projection,
            evidence: Wire::read(r)?,
            limits: Wire::read(r)?,
            max_displacement: Wire::read(r)?,
            proof: Wire::read(r)?,
        };
        let expected_reason = (u8::read(r)?, usize::read(r)?);
        let expected = Option::<FullMeshContactCertificate>::read(r)?;
        let generations = [u64::read(r)?, u64::read(r)?, u64::read(r)?, u64::read(r)?];
        let result = engine.step(input);
        let actual = result.ok();
        if actual.is_some() {
            report.accepted += 1;
        } else {
            report.fallback += 1;
        }
        let frame = engine.frame();
        if usize::read(r)? != engine.guides().len() {
            return Err(Error::Corrupt);
        }
        let decision_diff = actual != expected || reason(&result) != expected_reason;
        let mut state_diff = false;
        for guide in engine.guides() {
            state_diff |= compare_points(r, guide.positions())?;
            let (history, dt) = guide.history();
            state_diff |= compare_points(r, history)?;
            state_diff |= dt.to_bits() != f32::read(r)?.to_bits();
        }
        let motion_diff = compare_points(r, &frame.positions)?;
        if change.is_none()
            && (decision_diff
                || state_diff
                || motion_diff
                || frame.key != initial.hair
                || generations
                    != [
                        frame.tick,
                        frame.pose_generation,
                        frame.topology_generation,
                        frame.collider_generation,
                    ])
        {
            return Err(Error::Mismatch(tick));
        }
        report.changed_decisions += u32::from(decision_diff);
        report.changed_output_frames +=
            u32::from(motion_diff && actual.is_some() && expected.is_some());
    }
    if !r.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(report)
}
fn compare_points(r: &mut &[u8], positions: &[Vec3]) -> Result<bool> {
    if usize::read(r)? != positions.len() {
        return Err(Error::Corrupt);
    }
    let mut diff = false;
    for v in positions {
        let gold = Vec3::read(r)?;
        diff |= v.x.to_bits() != gold.x.to_bits()
            || v.y.to_bits() != gold.y.to_bits()
            || v.z.to_bits() != gold.z.to_bits();
    }
    Ok(diff)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::fixture::Fixture;
    const SOURCE: Source = Source {
        game_sha256: [1; 32],
        artifact_sha256: [2; 32],
        profile_sha256: [3; 32],
    };
    #[test]
    fn replay_surface_and_fallback_observes_exact_outputs() {
        let mut f = Fixture::new();
        f.draw.hair.sim = 0x8833118844227755;
        f.draw.original_vertex.handle = 0x7711993388555511;
        let mut instance = f.instance();
        let mut recorder = Recorder::new(16384, SOURCE, f.draw, instance.frame()).unwrap();
        let input = f.input();
        let outcome = instance.step(input);
        assert!(outcome.is_ok(), "{outcome:?}");
        recorder.record(input, &instance, &outcome).unwrap();
        let mut disabled = input;
        disabled.tick += 1;
        disabled.proof.activation.renderer_verified = false;
        let rejected = instance.step(disabled);
        assert!(rejected.is_err());
        recorder.record(disabled, &instance, &rejected).unwrap();
        let mut bytes = recorder.finish().unwrap();
        for id in [f.draw.hair.sim, f.draw.original_vertex.handle] {
            assert!(!bytes.windows(8).any(|s| s == id.to_le_bytes()));
        }
        let check = |b: &[u8], s: Source| verify(b, s, f.layout.clone(), f.triangles.clone(), 1);
        assert_eq!(
            check(&bytes, SOURCE),
            Ok(Report {
                accepted: 1,
                fallback: 1,
                ..Report::default()
            })
        );
        assert_eq!(
            check(
                &bytes,
                Source {
                    profile_sha256: [7; 32],
                    ..SOURCE
                }
            ),
            Err(Error::WrongSource)
        );
        assert!(check(&bytes[..bytes.len() - 1], SOURCE).is_err());
        bytes.push(0);
        assert_eq!(check(&bytes, SOURCE), Err(Error::Corrupt));
        bytes.pop();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(check(&bytes, SOURCE), Err(Error::Mismatch(3)));
    }
    #[test]
    fn budget_failure_never_publishes_a_partial_segment() {
        let f = Fixture::new();
        let mut instance = f.instance();
        let mut recorder = Recorder::new(512, SOURCE, f.draw, instance.frame()).unwrap();
        let input = f.input();
        let outcome = instance.step(input);
        assert_eq!(
            recorder.record(input, &instance, &outcome),
            Err(Error::Budget)
        );
        assert_eq!(recorder.finish(), Err(Error::Stale));
    }
    #[test]
    fn fixed_pose_changed_contact_moves_realized_vertices() {
        let f = Fixture::new();
        let mut instance = f.instance();
        let mut recorder = Recorder::new(8192, SOURCE, f.draw, instance.frame()).unwrap();
        let tip = |x| Vec3::new(x, 0., -0.2);
        let hand = Capsule {
            previous_a: tip(-0.037),
            previous_b: tip(-0.037),
            current_a: tip(-0.028),
            current_b: tip(-0.028),
            radius: 0.03,
        };
        let input = StepInput {
            surfaces: &[],
            capsules: &[hand],
            ..f.input()
        };
        let outcome = instance.step(input);
        assert!(outcome.is_ok(), "{outcome:?}");
        recorder.record(input, &instance, &outcome).unwrap();
        let bytes = recorder.finish().unwrap();
        let altered = compare_capsules(&bytes, SOURCE, f.layout, f.triangles, 1, &mut |_, c| {
            c[0].current_a = c[0].previous_a;
            c[0].current_b = c[0].previous_b;
        })
        .unwrap();
        assert_eq!(
            altered,
            Report {
                accepted: 1,
                changed_output_frames: 1,
                ..Report::default()
            }
        );
    }
}
