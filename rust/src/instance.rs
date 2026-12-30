//! Per-instance worker transaction. Inputs must be qualified native post-skin
//! positions and actual collider samples in one linear interval.
use crate::{
    capsule::{Capsule, ProjectionConfig},
    deform::{deform_transient_with_pins, DeformResult, NativePose, PoseKey, SolvedPose},
    guide_builder::GuideLayout,
    mesh_contact::{certify_mesh_contact, MeshContactError, MeshContactLimits},
    native_draw::{DrawIdentity, FullMeshContactCertificate, NativeBindingProof},
    posed_surface::{
        certify_mixed_contact, certify_surface_contact, project_surface_step,
        stabilize_surface_step, SurfaceBvh, SurfaceEvidence,
    },
    runtime::{CompletedFrame, FrameMailbox, PublishResult},
    solver::{Config, DrivenError, DrivenGuide, StylePhysics, Vec3},
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct StepInput<'a> {
    pub draw: DrawIdentity,
    pub tick: u64,
    pub vertices: &'a [Vec3],
    pub inertia: Vec3,
    pub capsules: &'a [Capsule],
    pub surfaces: &'a [SurfaceBvh],
    pub cfg: &'a Config,
    /// Empty selects inferred defaults. Otherwise one style per chain.
    pub styles: &'a [StylePhysics],
    pub projection: &'a ProjectionConfig,
    pub evidence: SurfaceEvidence,
    pub limits: MeshContactLimits,
    pub max_displacement: f32,
    pub proof: NativeBindingProof,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FrameError {
    Unverified,
    Stale,
    Layout,
    Capacity,
    Busy,
    Guide(usize, DrivenError),
    Deform(DeformResult),
    Contact(MeshContactError),
}
pub struct PosedInstance {
    draw: DrawIdentity,
    layout: GuideLayout,
    source_vertices: Box<[Vec3]>,
    follower_links: Box<[usize]>,
    triangles: Vec<[u32; 3]>,
    shading_pairs: Box<[u8]>,
    guides: Vec<DrivenGuide>,
    previous: Vec<Vec3>,
    native: Vec<Vec3>,
    solved: Vec<Vec3>,
    current: Arc<CompletedFrame>,
    scratch: Arc<CompletedFrame>,
    spare: Arc<CompletedFrame>,
    certificate: Option<FullMeshContactCertificate>,
    changed: usize,
}

fn key(d: DrawIdentity) -> PoseKey {
    PoseKey {
        hair: d.hair,
        pose_generation: d.pose_generation,
        topology_generation: d.topology_generation,
    }
}
fn bounded(v: Vec3) -> bool {
    v.finite() && v.x.abs().max(v.y.abs()).max(v.z.abs()) <= 1e6
}

/// Exact copies of one bound follower (e.g. UV cuts) must receive the
/// same correction. Never join vertices by distance or positions alone.
pub(crate) fn follower_links(vertices: &[Vec3], bindings: &[crate::deform::VertexBinding]) -> Box<[usize]> {
    let mut next: Vec<_> = (0..vertices.len()).collect();
    let mut first = std::collections::BTreeMap::new();
    let bits = |x: f32| if x == 0. { 0 } else { x.to_bits() };
    for (i, (&p, b)) in vertices.iter().zip(bindings).enumerate() {
        if b.rigid || b.mobility == 0. {
            continue;
        }
        let key = (
            [p.x, p.y, p.z].map(bits),
            b.guide_a,
            b.guide_b,
            bits(b.blend),
            bits(b.mobility),
        );
        let j = *first.entry(key).or_insert(i);
        next.swap(i, j);
    }
    next.into_boxed_slice()
}

/// A thin triangle can invert between otherwise valid neighboring guide
/// samples. Constrain the signed projected area in the native tangent
/// plane, before any mesh contact certification. The inverse masses here
/// are the actual authored mobility values. No pinned follower can move.
fn preserve_winding(
    native: &[Vec3],
    out: &mut [Vec3],
    triangles: &[[u32; 3]],
    bindings: &[crate::deform::VertexBinding],
    links: &[usize],
    max_displacement: f32,
) -> Result<bool, FrameError> {
    let reject = FrameError::Deform(DeformResult::NativeOutOfBounds);
    let mut changed = false;
    for pass in 0..=8 {
        let mut pending = false;
        let mut valid = true;
        for &tri in triangles {
            let [a, b, c] = tri.map(|i| i as usize);
            let old = (native[b] - native[a]).cross(native[c] - native[a]);
            let new = (out[b] - out[a]).cross(out[c] - out[a]);
            if old == new {
                continue;
            }
            let area2 = old.dot(old);
            let signed = old.dot(new);
            valid &= signed > 0.;
            if !area2.is_finite() || area2 <= 0. || !signed.is_finite() {
                return Err(reject);
            }
            // Smoothly resist collapse before the winding reaches zero.
            // The final pass only verifies the unchanged packet criterion.
            if pass == 8 {
                if signed <= 0. {
                    return Err(reject);
                }
                continue;
            }
            let target = 0.25 * area2;
            if signed >= target {
                continue;
            }
            let ids = [a, b, c];
            let grad = [
                (out[b] - out[c]).cross(old),
                (out[c] - out[a]).cross(old),
                (out[a] - out[b]).cross(old),
            ];
            let mass = ids.map(|i| {
                if bindings[i].rigid {
                    0.
                } else {
                    bindings[i].mobility
                }
            });
            let denom = (0..3).map(|k| mass[k] * grad[k].dot(grad[k])).sum::<f32>();
            if !denom.is_finite() || denom <= 0. {
                return Err(reject);
            }
            let scale = (target - signed) / denom;
            for k in 0..3 {
                if mass[k] == 0. {
                    continue;
                }
                let offset = grad[k] * (scale * mass[k]);
                let mut v = ids[k];
                loop {
                    let next = out[v] + offset;
                    if !bounded(next) || (next - native[v]).length() > max_displacement {
                        return Err(reject);
                    }
                    pending |= next != out[v];
                    out[v] = next;
                    v = links[v];
                    if v == ids[k] {
                        break;
                    }
                }
            }
        }
        changed |= pending;
        if !pending {
            if !valid {
                return Err(reject);
            }
            break;
        }
    }
    Ok(changed)
}

impl PosedInstance {
    /// Bind an exact initial native pose. Replace on topology, owner or session
    /// changes, including teleports and device loss.
    pub fn new(
        draw: DrawIdentity,
        tick: u64,
        vertices: &[Vec3],
        layout: GuideLayout,
        triangles: Vec<[u32; 3]>,
        capacity: usize,
    ) -> Result<Self, FrameError> {
        if !draw.valid()
            || !key(draw).valid()
            || vertices.len() != draw.vertex_count as usize
            || vertices.len() > 250_000
            || !vertices.iter().copied().all(bounded)
            || triangles.len() > 500_000
            || triangles.len() * 3 != draw.args.index_count as usize
            || triangles
                .iter()
                .flatten()
                .any(|&i| i as usize >= vertices.len())
            || layout.chains.len() > 2048
        {
            return Err(FrameError::Layout);
        }
        let n = layout.chains.iter().map(Vec::len).sum::<usize>();
        if !(2..=4096).contains(&n)
            || layout.vertex_bindings.iter().any(|b| {
                b.guide_a >= n
                    || b.guide_b >= n
                    || !(0.0..=1.).contains(&b.mobility)
                    || !(0.0..=1.).contains(&b.blend)
            })
        {
            return Err(FrameError::Layout);
        }
        if layout.chains.len().saturating_mul(capacity) > 1_000_000 {
            return Err(FrameError::Capacity);
        }
        let mut previous = vec![Vec3::ZERO; n];
        if !layout.sample_native(vertices, &mut previous) {
            return Err(FrameError::Layout);
        }
        let mut guides = Vec::with_capacity(layout.chains.len());
        for ((c, &start), style) in layout.chains.iter().zip(&layout.roots).zip(&layout.chain_styles) {
            guides.push(
                DrivenGuide::new_styled(previous[start..start + c.len()].to_vec(), capacity, style.solver_kind())
                    .ok_or(FrameError::Layout)?,
            );
        }
        let frame = || {
            Arc::new(CompletedFrame {
                key: draw.hair,
                tick,
                pose_generation: draw.pose_generation,
                topology_generation: draw.topology_generation,
                collider_generation: draw.collider_generation,
                positions: vertices.into(),
            })
        };
        Ok(Self {
            draw,
            follower_links: follower_links(vertices,&layout.vertex_bindings),
            layout,
            source_vertices: vertices.into(),
            shading_pairs: crate::post_skin::shading_masks(&triangles, vertices.len()),
            triangles,
            guides,
            native: previous.clone(),
            solved: previous.clone(),
            previous,
            current: frame(),
            scratch: frame(),
            spare: frame(),
            certificate: None,
            changed: 0,
        })
    }
    pub fn frame(&self) -> &CompletedFrame {
        &self.current
    }
    /// Borrow current solver state for private deterministic replay.
    pub fn guides(&self) -> &[DrivenGuide] {
        &self.guides
    }
    /// A downstream instance may use these realized meshes as a moving
    /// hair surface after qualifying peer identity, ticks, space and ownership.
    /// Invalidated transactions never expose scratch as a usable prior pose.
    pub fn certified_interval(&self) -> Option<(&CompletedFrame, &CompletedFrame, &[[u32; 3]])> {
        self.certificate?;
        Some((&self.scratch, &self.current, &self.triangles))
    }
    pub(crate) fn shading_pairs(&self) -> &[u8] { &self.shading_pairs }
    pub(crate) fn stream_data(
        &self,
    ) -> (
        DrawIdentity,
        &Arc<CompletedFrame>,
        &[Vec3],
        &[[u32; 3]],
        &[crate::deform::VertexBinding],
    ) {
        (
            self.draw,
            &self.current,
            &self.source_vertices,
            &self.triangles,
            &self.layout.vertex_bindings,
        )
    }
    pub fn changed_vertices(&self) -> usize {
        self.changed
    }
    pub fn certificate(&self) -> Option<FullMeshContactCertificate> {
        self.certificate
    }
    pub fn publish_worker(&self, mailbox: &FrameMailbox) -> PublishResult {
        if self.certificate.is_none() {
            return PublishResult::Invalid;
        }
        mailbox.publish_worker(self.draw.hair, Arc::clone(&self.current))
    }

    pub fn step(&mut self, input: StepInput<'_>) -> Result<FullMeshContactCertificate, FrameError> {
        self.step_inner(input, None)
    }

    /// Resolve a single snapshot per worker transaction. The optional style
    /// ID must be a verified persistent hairstyle ID, never a mesh handle.
    /// Ok(None) means disabled: keep the native draw and rebind on resume.
    pub fn step_configured(
        &mut self,
        input: StepInput<'_>,
        style_id: Option<u64>,
        game_wetness: f32,
    ) -> Result<Option<FullMeshContactCertificate>, FrameError> {
        self.certificate = None;
        self.changed = 0;
        if input.draw.hair != self.draw.hair || style_id == Some(0) {
            return Err(FrameError::Stale);
        }
        let controls = crate::settings::current(self.draw.hair.sim, style_id.unwrap_or(0))
            .ok_or(FrameError::Busy)?;
        if controls.enabled == 0 || controls.strength == 0. {
            return Ok(None);
        }
        let wetness = controls.wetness_amount(game_wetness).ok_or(FrameError::Unverified)?;
        let cfg = controls.config(*input.cfg);
        let adjusted = StepInput {
            cfg: &cfg,
            inertia: input.inertia * (controls.inertia * controls.strength),
            ..input
        };
        self.step_inner(adjusted, Some((controls, wetness))).map(Some)
    }

    fn step_inner(
        &mut self, input: StepInput<'_>, controls: Option<(crate::settings::ThpSettings, f32)>,
    ) -> Result<FullMeshContactCertificate, FrameError> {
        self.certificate = None;
        self.changed = 0;
        let d = input.draw;
        if !input.proof.verified() {
            return Err(FrameError::Unverified);
        }
        if !d.valid()
            || !key(d).valid()
            || d.hair != self.draw.hair
            || d.context_generation != self.draw.context_generation
            || d.topology_generation != self.draw.topology_generation
            || d.vertex_count != self.draw.vertex_count
            || d.args.index_count != self.draw.args.index_count
            || input.tick <= self.current.tick
        {
            return Err(FrameError::Stale);
        }
        let e = input.evidence.mesh;
        if !e.exact_previous_and_current_realized_mesh
            || !e.exact_indexed_triangle_list
            || !e.same_verified_coordinate_space
            || !e.complete_relevant_collider_set
            || !e.linear_motion_samples_verified
            || e.collider_count == 0
            || Some(e.collider_count) != input.surfaces.len().checked_add(input.capsules.len())
            || e.previous_collider_generation != self.current.collider_generation
            || e.current_collider_generation != d.collider_generation
            || (!input.surfaces.is_empty() && !input.evidence.previous_side_verified)
        {
            return Err(FrameError::Contact(MeshContactError::Evidence));
        }
        if (!input.styles.is_empty() && input.styles.len() != self.guides.len())
            || !self.layout.sample_native(input.vertices, &mut self.native)
        {
            return Err(FrameError::Layout);
        }
        if Arc::get_mut(&mut self.scratch).is_none() {
            std::mem::swap(&mut self.scratch, &mut self.spare)
        }
        if Arc::get_mut(&mut self.scratch).is_none() {
            return Err(FrameError::Busy);
        }
        let mut advanced = 0;
        let result = self.prepare(input, &mut advanced, controls);
        match result {
            Ok((certificate, changed)) => {
                std::mem::swap(&mut self.previous, &mut self.native);
                std::mem::swap(&mut self.current, &mut self.scratch);
                self.source_vertices.copy_from_slice(input.vertices);
                self.draw = d;
                self.certificate = Some(certificate);
                self.changed = changed;
                Ok(certificate)
            }
            Err(error) => {
                for g in &mut self.guides[..advanced] {
                    g.rollback();
                }
                Err(error)
            }
        }
    }
    fn prepare(
        &mut self,
        input: StepInput<'_>,
        advanced: &mut usize,
        controls: Option<(crate::settings::ThpSettings, f32)>,
    ) -> Result<(FullMeshContactCertificate, usize), FrameError> {
        let d = input.draw;
        let surfaces = input.surfaces;
        let limits = MeshContactLimits {
            clearance: input.projection.margin,
            ..input.limits
        };
        for (index, guide) in self.guides.iter_mut().enumerate() {
            let start = self.layout.roots[index];
            let range = start..start + self.layout.chains[index].len();
            let style = input
                .styles
                .get(index)
                .copied()
                .unwrap_or_else(|| self.layout.chain_styles[index].parameters().solver);
            let style = match controls {
                Some((c, wet)) => c.style(style, wet).ok_or(FrameError::Unverified)?,
                None => style,
            };
            guide
                .step_posed(
                    &self.previous[range.clone()],
                    &self.native[range.clone()],
                    input.inertia,
                    input.capsules,
                    input.cfg,
                    &style,
                    input.projection,
                    |i, n, prev, x| {
                        surfaces.is_empty()
                            || project_surface_step(surfaces, limits, i, n, prev, x).is_ok()
                    },
                    |i, n, x, h, dt, c| {
                        surfaces.is_empty()
                            || stabilize_surface_step(surfaces, c, i, n, x, h, dt).is_ok()
                    },
                )
                .map_err(|err| FrameError::Guide(index, err))?;
            *advanced += 1;
            self.solved[range].copy_from_slice(guide.positions());
        }
        let frame = Arc::get_mut(&mut self.scratch).ok_or(FrameError::Busy)?;
        frame.tick = input.tick;
        frame.pose_generation = d.pose_generation;
        frame.collider_generation = d.collider_generation;
        let changed = match deform_transient_with_pins(
            input.proof.activation,
            &NativePose {
                key: key(d),
                vertices: input.vertices,
                guides: &self.native,
            },
            &SolvedPose {
                source: key(d),
                guides: &self.solved,
                accepted_contact: true,
            },
            &self.layout.vertex_bindings,
            &self.layout.roots,
            input.max_displacement,
            &mut frame.positions,
        ) {
            DeformResult::Applied { changed_vertices } => changed_vertices,
            error => return Err(FrameError::Deform(error)),
        };
        let changed = if preserve_winding(
            input.vertices,
            &mut frame.positions,
            &self.triangles,
            &self.layout.vertex_bindings,
            &self.follower_links,
            input.max_displacement,
        )? {
            frame
                .positions
                .iter()
                .zip(input.vertices)
                .filter(|(p, q)| p != q)
                .count()
        } else {
            changed
        };
        let report = if surfaces.is_empty() {
            certify_mesh_contact(
                d,
                &self.current,
                frame,
                &self.triangles,
                input.capsules,
                input.evidence.mesh,
                input.limits,
            )
        } else if input.capsules.is_empty() {
            certify_surface_contact(
                d,
                &self.current,
                frame,
                &self.triangles,
                surfaces,
                input.evidence,
                input.limits,
            )
        } else {
            certify_mixed_contact(
                d,
                &self.current,
                frame,
                &self.triangles,
                surfaces,
                input.capsules,
                input.evidence,
                input.limits,
            )
        }
        .map_err(FrameError::Contact)?;
        Ok((report.certificate, changed))
    }
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::*;
    use crate::{
        deform::VertexBinding,
        mesh_contact::MeshContactEvidence,
        native_draw::{DrawArguments, ResourceIdentity},
        profile::ProfileStyle,
        runtime::{ActivationProof, HairIdentity},
    };
    pub struct Fixture {
        pub draw: DrawIdentity,
        pub vertices: [Vec3; 4],
        pub layout: GuideLayout,
        pub triangles: Vec<[u32; 3]>,
        pub cfg: Config,
        pub projection: ProjectionConfig,
        pub surfaces: [SurfaceBvh; 1],
    }
    impl Fixture {
        pub fn new() -> Self {
            let r = |id| ResourceIdentity {
                handle: id,
                generation: 1,
                device_generation: 7,
            };
            let draw = DrawIdentity {
                hair: HairIdentity {
                    sim: 1,
                    mesh: 2,
                    rig: 3,
                    material: 4,
                    outfit: 5,
                    occult_form: 6,
                    lot_generation: 1,
                    device_generation: 7,
                    instance_generation: 2,
                    lod: 0,
                },
                context_generation: 3,
                original_vertex: r(10),
                original_index: r(11),
                pipeline: r(12),
                pass_generation: 4,
                pose_generation: 5,
                topology_generation: 6,
                collider_generation: 7,
                vertex_count: 4,
                position_slot: 0,
                stride: 24,
                position_offset: 0,
                args: DrawArguments {
                    index_count: 6,
                    instance_count: 1,
                    first_index: 0,
                    vertex_offset: 0,
                    first_instance: 0,
                },
            };
            let vertices = [
                Vec3::ZERO,
                Vec3::new(0., 0., -0.1),
                Vec3::new(0., 0., -0.2),
                Vec3::new(0., 0.04, -0.2),
            ];
            let bind = |i| VertexBinding {
                guide_a: i,
                guide_b: i,
                blend: 0.,
                mobility: if i == 0 { 0. } else { 1. },
                rigid: i == 0,
            };
            let layout = GuideLayout {
                chains: vec![vec![0, 1, 2]],
                roots: vec![0],
                chain_components: vec![0],
                chain_styles: vec![ProfileStyle::LongDrape],
                vertex_bindings: vec![bind(0), bind(1), bind(2), bind(2)],
                covered_mobile: 3,
                native_mobile_fallback: 0,
            };
            let triangles = vec![[0, 1, 3], [1, 2, 3]];
            let plane = |x| {
                [
                    Vec3::new(x, -0.05, -0.24),
                    Vec3::new(x, 0.05, -0.24),
                    Vec3::new(x, 0., -0.16),
                ]
            };
            let mut hand = SurfaceBvh::build(&[[0, 1, 2]], &plane(-0.006), 1).unwrap();
            hand.refit(&plane(-0.006), &plane(0.001), 1, 7, 8).unwrap();
            Self {
                draw,
                vertices,
                layout,
                triangles,
                cfg: Config {
                    gravity: 0.,
                    dt: 1. / 60.,
                    ..Config::default()
                },
                projection: ProjectionConfig::default(),
                surfaces: [hand],
            }
        }
        pub fn instance(&self) -> PosedInstance {
            PosedInstance::new(
                self.draw,
                1,
                &self.vertices,
                self.layout.clone(),
                self.triangles.clone(),
                1,
            )
            .unwrap()
        }
        pub fn input(&self) -> StepInput<'_> {
            let proof = NativeBindingProof {
                activation: ActivationProof {
                    installed_patch_verified: true,
                    renderer_verified: true,
                    exact_hair_draw_verified: true,
                    actual_pose_and_morph_generation_verified: true,
                    exclusive_deformation_ownership_verified: true,
                    ..ActivationProof::default()
                },
                evaluated_vertex_order: true,
                coordinate_space: true,
                position_and_normal_contract: true,
                all_required_passes: true,
                original_index_and_other_streams: true,
                mod_owned_stream: true,
                no_gpu_readback_or_wait: true,
                full_mesh_contact: None,
            };
            let evidence = SurfaceEvidence {
                previous_side_verified: true,
                mesh: MeshContactEvidence {
                    exact_previous_and_current_realized_mesh: true,
                    exact_indexed_triangle_list: true,
                    same_verified_coordinate_space: true,
                    complete_relevant_collider_set: true,
                    linear_motion_samples_verified: true,
                    previous_collider_generation: 7,
                    current_collider_generation: 8,
                    collider_count: 1,
                },
            };
            StepInput {
                draw: DrawIdentity {
                    pose_generation: 6,
                    collider_generation: 8,
                    ..self.draw
                },
                tick: 2,
                vertices: &self.vertices,
                inertia: Vec3::ZERO,
                capsules: &[],
                surfaces: &self.surfaces,
                cfg: &self.cfg,
                styles: &[],
                projection: &self.projection,
                evidence,
                limits: MeshContactLimits::default(),
                max_displacement: 0.1,
                proof,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::Fixture;
    use super::*;
    #[test]
    fn thin_follower_faces_keep_orientation_seam_and_anchors() {
        let v = Vec3::new;
        let native = [
            v(-0.03, 0., 0.),
            v(0.03, 0., 0.),
            v(0., 0.001, 0.),
            v(0., 0.001, 0.),
        ];
        let anchor = crate::deform::VertexBinding {
            guide_a: 0,
            guide_b: 0,
            blend: 0.,
            mobility: 0.,
            rigid: true,
        };
        let free = crate::deform::VertexBinding {
            guide_a: 0,
            guide_b: 1,
            blend: 1.,
            mobility: 1.,
            rigid: false,
        };
        let bindings = [anchor, anchor, free, free];
        let links = follower_links(&native, &bindings);
        let triangles = [[0, 1, 2], [2, 1, 0]];
        let folded = [
            native[0],
            native[1],
            v(0., -0.002, 0.001),
            v(0., -0.002, 0.001),
        ];
        let mut out = folded;
        assert!(preserve_winding(&native, &mut out, &triangles, &bindings, &links, 0.01).unwrap());
        assert_eq!(out[..2], native[..2]);
        assert_eq!(out[2], out[3]);
        assert!(out[2].y > 0.);
        assert_eq!(out[2].z, folded[2].z);
        assert_eq!(triangles, [[0, 1, 2], [2, 1, 0]]);
        assert!(preserve_winding(
            &native,
            &mut folded.clone(),
            &triangles,
            &[anchor; 4],
            &links,
            0.01
        )
        .is_err());
        assert!(preserve_winding(
            &native,
            &mut folded.clone(),
            &triangles,
            &bindings,
            &links,
            0.0001
        )
        .is_err());
    }
    #[test]
    fn certified_guides_reach_owned_mailbox_with_exact_pins_and_rollback() {
        let f = Fixture::new();
        let mut instance = f.instance();
        let mailbox = FrameMailbox::new(f.draw.hair);
        let mut input = f.input();
        assert_eq!(instance.publish_worker(&mailbox), PublishResult::Invalid);
        input.max_displacement = 0.;
        assert_eq!(
            instance.step(input),
            Err(FrameError::Deform(DeformResult::NativeOutOfBounds))
        );
        assert_eq!(&*instance.frame().positions, &f.vertices);
        assert_eq!(instance.frame().tick, 1);
        let certificate = instance.step(f.input()).unwrap();
        assert_eq!(certificate.frame_tick, 2);
        let (old, new, triangles) = instance.certified_interval().unwrap();
        assert_eq!((old.tick, new.tick), (1, 2));
        assert_eq!(&*old.positions, &f.vertices);
        assert_eq!(triangles, f.triangles);
        assert_eq!(instance.publish_worker(&mailbox), PublishResult::Accepted);
        let view = mailbox.try_read(f.draw.hair, 2, 0).unwrap();
        assert_eq!(view.positions[0], f.vertices[0]);
        assert!(view.positions[2].x >= 0.004 - 1e-6);
        assert_eq!(view.positions[3].x, view.positions[2].x);
        assert!(instance.changed_vertices() >= 2);
        let mut reference = f.instance();
        reference.step(f.input()).unwrap();
        assert_eq!(view.positions, reference.frame().positions);
        assert_eq!(instance.step(f.input()), Err(FrameError::Stale));
        assert!(instance.certified_interval().is_none());
        assert_eq!(instance.publish_worker(&mailbox), PublishResult::Invalid);
    }
    #[test]
    fn held_readers_cannot_be_overwritten_and_pool_recovers_without_allocating() {
        let f = Fixture::new();
        let mut instance = f.instance();
        let mailbox = FrameMailbox::new(f.draw.hair);
        let remote = Vec3::new(3., 0., 0.);
        let caps = [Capsule {
            previous_a: remote,
            previous_b: remote,
            current_a: remote,
            current_b: remote,
            radius: 0.02,
        }];
        let mut step = |tick: u64| {
            let mut input = f.input();
            input.tick = tick;
            input.draw.pose_generation = tick + 4;
            input.draw.collider_generation = tick + 6;
            input.evidence.mesh.previous_collider_generation = tick + 5;
            input.evidence.mesh.current_collider_generation = tick + 6;
            input.surfaces = &[];
            input.capsules = &caps;
            instance.step(input)?;
            assert_eq!(instance.publish_worker(&mailbox), PublishResult::Accepted);
            Ok(mailbox.try_read(f.draw.hair, tick, 0).unwrap())
        };
        let first = step(2).unwrap();
        let second = step(3).unwrap();
        let third = step(4).unwrap();
        assert!(matches!(step(5), Err(FrameError::Busy)));
        assert_eq!((first.tick, second.tick, third.tick), (2, 3, 4));
        let ptr = first.positions.as_ptr();
        drop(first);
        let recovered = step(5).unwrap();
        assert_eq!(recovered.positions.as_ptr(), ptr);
        assert_eq!(recovered.tick, 5);
    }
    #[test]
    fn later_chain_failure_restores_earlier_chain_before_retry() {
        let mut f = Fixture::new();
        f.layout.roots.push(3);
        f.layout.chains.push(vec![0, 1, 3]);
        f.layout.chain_components.push(0);
        f.layout.chain_styles.push(f.layout.chain_styles[0]);
        f.layout.vertex_bindings[3].guide_a = 5;
        f.layout.vertex_bindings[3].guide_b = 5;
        let mut instance = f.instance();
        let mut input = f.input();
        let mut styles = [f.layout.chain_styles[0].parameters().solver; 2];
        styles[1].damping_scale = f32::NAN;
        input.styles = &styles;
        assert_eq!(
            instance.step(input),
            Err(FrameError::Guide(1, DrivenError::Invalid))
        );
        assert_eq!(instance.guides[0].positions(), &f.vertices[..3]);
        assert_eq!(instance.frame().tick, 1);
    }
    #[test]
    fn rejects_changed_owner_missing_coverage_and_intersecting_follower() {
        let mut f = Fixture::new();
        f.layout.vertex_bindings[3].rigid = true;
        f.layout.vertex_bindings[3].mobility = 0.;
        f.vertices[3].y = 0.005;
        let mut instance = f.instance();
        let mut input = f.input();
        input.draw.hair.sim += 1;
        assert_eq!(instance.step(input), Err(FrameError::Stale));
        input = f.input();
        input.proof.position_and_normal_contract = false;
        assert_eq!(instance.step(input), Err(FrameError::Unverified));
        input = f.input();
        input.evidence.mesh.complete_relevant_collider_set = false;
        assert_eq!(
            instance.step(input),
            Err(FrameError::Contact(MeshContactError::Evidence))
        );
        assert_eq!(
            instance.step(f.input()),
            Err(FrameError::Contact(MeshContactError::Unresolved))
        );
        assert_eq!(instance.frame().tick, 1);
        assert_eq!(instance.guides[0].positions(), &f.vertices[..3]);
    }
}
