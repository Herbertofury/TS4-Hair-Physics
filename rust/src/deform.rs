//! Bounded transient post-skin deformation handoff. No renderer calls, asset
//! writes or guessed game identities. A supported adapter supplies verified
//! original pose, guide correspondence and the same pose generation.
use crate::{runtime::{activation, ActivationDecision, ActivationProof, HairIdentity}, solver::Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexBinding {
    pub guide_a: usize,
    pub guide_b: usize,
    pub blend: f32,
    /// Authored/inferred mobility; zero is bit-exact ordinary skinning.
    pub mobility: f32,
    pub rigid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoseKey {
    pub hair: HairIdentity,
    pub pose_generation: u64,
    pub topology_generation: u64,
}

impl PoseKey {
    pub(crate) fn valid(self) -> bool {
        let h = self.hair;
        ![h.sim, h.mesh, h.rig, h.material, h.lot_generation, h.device_generation,
          h.instance_generation, self.pose_generation, self.topology_generation].contains(&0)
    }
}

pub struct NativePose<'a> {
    pub key: PoseKey,
    pub vertices: &'a [Vec3],
    pub guides: &'a [Vec3],
}

pub struct SolvedPose<'a> {
    pub source: PoseKey,
    pub guides: &'a [Vec3],
    /// Must have been certified by the actual solver/contact path, not
    /// inferred from animation names or arbitrary geometry.
    pub accepted_contact: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeformResult {
    Applied { changed_vertices: usize },
    NativeUnverified,
    NativeStale,
    NativeInvalid,
    NativeContactFallback,
    NativeOutOfBounds,
}

fn bounded(v: Vec3) -> bool {
    v.finite() && v.x.abs() <= 1.0e6 && v.y.abs() <= 1.0e6 && v.z.abs() <= 1.0e6
}

fn delta(b: VertexBinding, original: &[Vec3], solved: &[Vec3]) -> Option<Vec3> {
    if !b.blend.is_finite() || !(0.0..=1.0).contains(&b.blend)
        || !b.mobility.is_finite() || !(0.0..=1.0).contains(&b.mobility) {
        return None;
    }
    if b.guide_a >= original.len() || b.guide_b >= original.len() { return None; }
    if b.rigid || b.mobility == 0.0 { return Some(Vec3::ZERO); }
    let a = *solved.get(b.guide_a)? - *original.get(b.guide_a)?;
    let c = *solved.get(b.guide_b)? - *original.get(b.guide_b)?;
    let d = (a * (1.0 - b.blend) + c * b.blend) * b.mobility;
    bounded(d).then_some(d)
}

/// Called on the worker with an adapter-owned, already allocated output.
/// The original post-skin vertices, UVs, materials, weights and topology are
/// unchanged. Every binding and candidate is checked before publishing even
/// one vertex. This is not a game draw until the native adapter proves identity.
/// The bounded clearance is calibrated by the caller from a real mesh profile,
/// not an invented constant. Invalid/stale/uncertified output stays untouched.
pub fn deform_transient(
    proof: ActivationProof, native: &NativePose<'_>, solved: &SolvedPose<'_>,
    bindings: &[VertexBinding], max_displacement: f32, out: &mut [Vec3],
) -> DeformResult {
    deform_transient_with_pins(proof,native,solved,bindings,&[0],max_displacement,out)
}

/// Every independently simulated chain root is exact; index zero alone is
/// insufficient for a multi-guide layout.
pub fn deform_transient_with_pins(
    proof: ActivationProof,
    native: &NativePose<'_>,
    solved: &SolvedPose<'_>,
    bindings: &[VertexBinding],
    pinned_guides: &[usize],
    max_displacement: f32,
    out: &mut [Vec3],
) -> DeformResult {
    if activation(proof) != ActivationDecision::EligibleCandidate {
        return DeformResult::NativeUnverified;
    }
    if native.key != solved.source { return DeformResult::NativeStale; }
    if !native.key.valid() { return DeformResult::NativeInvalid; }
    if !solved.accepted_contact { return DeformResult::NativeContactFallback; }
    if native.vertices.is_empty() || native.vertices.len() > 250_000
        || native.vertices.len() != bindings.len() || out.len() != bindings.len()
        || native.guides.len() < 2 || native.guides.len() > 4096
        || native.guides.len() != solved.guides.len()
        || !max_displacement.is_finite() || !(0.0..=1.0e3).contains(&max_displacement)
        || !native.guides.iter().chain(solved.guides).all(|&v| bounded(v)) {
        return DeformResult::NativeInvalid;
    }
    // The first guide is the pinned scalp anchor. A native pose generation
    // mismatch or wrong coordinate space must never move that anchor.
    if pinned_guides.is_empty() || pinned_guides[0]!=0 || pinned_guides.len()>native.guides.len()
        || pinned_guides.windows(2).any(|w|w[0]>=w[1]) || pinned_guides.iter().any(|&i|i>=native.guides.len()) {
        return DeformResult::NativeInvalid;
    }
    if pinned_guides.iter().any(|&i|native.guides[i]!=solved.guides[i]) {return DeformResult::NativeStale;}
    let mut changed = 0;
    for (&p, &b) in native.vertices.iter().zip(bindings) {
        if !bounded(p) { return DeformResult::NativeInvalid; }
        let Some(d) = delta(b, native.guides, solved.guides) else {
            return DeformResult::NativeInvalid;
        };
        if d.length() > max_displacement || !bounded(p + d) {
            return DeformResult::NativeOutOfBounds;
        }
        // A sub-ULP offset can vanish when added to post-skin coordinates.
        if p + d != p { changed += 1; }
    }
    for ((dst, &p), &b) in out.iter_mut().zip(native.vertices).zip(bindings) {
        // Copy rigid or zero-motion vertices literally (preserves signed zero).
        let d = delta(b, native.guides, solved.guides).expect("validated immutable binding");
        *dst = if d == Vec3::ZERO { p } else { p + d };
    }
    DeformResult::Applied { changed_vertices: changed }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(sim: u64) -> PoseKey {
        PoseKey { hair: HairIdentity { sim, mesh: 1, rig: 2, material: 3, outfit: 4,
            occult_form: 5, lot_generation: 6, device_generation: 7, instance_generation: 8, lod: 0 },
            pose_generation: 9, topology_generation: 10 }
    }
    fn proof() -> ActivationProof {
        ActivationProof { installed_patch_verified: true, renderer_verified: true,
            exact_hair_draw_verified: true, actual_pose_and_morph_generation_verified: true,
            exclusive_deformation_ownership_verified: true, ..ActivationProof::default() }
    }
    #[test]
    fn post_skin_delta_preserves_anchors_and_native_weights() {
        let vertices = [Vec3::new(-0.,3.,4.),Vec3::new(7.,8.,9.),Vec3::new(1.,2.,3.)];
        let base = [Vec3::ZERO,Vec3::new(0.,0.,-1.)];
        let solved = [Vec3::ZERO,Vec3::new(0.2,0.,-1.)];
        let b = [VertexBinding{guide_a:0,guide_b:1,blend:0.5,mobility:0.,rigid:false},
            VertexBinding{guide_a:0,guide_b:1,blend:1.,mobility:1.,rigid:true},
            VertexBinding{guide_a:0,guide_b:1,blend:1.,mobility:0.5,rigid:false}];
        let native=NativePose{key:key(1),vertices:&vertices,guides:&base};
        let frame=SolvedPose{source:key(1),guides:&solved,accepted_contact:true};
        let mut out=[Vec3::ZERO;3];
        assert_eq!(deform_transient(proof(),&native,&frame,&b,0.5,&mut out),DeformResult::Applied{changed_vertices:1});
        assert_eq!(out[0].x.to_bits(),vertices[0].x.to_bits());
        assert_eq!(out[1],vertices[1]);
        assert_eq!(out[2],Vec3::new(1.1,2.,3.));
        assert_eq!(vertices[2],Vec3::new(1.,2.,3.));
    }
    #[test]
    fn zero_identity_and_invalid_rigid_indices_do_not_publish_or_count_motion() {
        let v=[Vec3::new(100.,0.,0.)];
        let base=[Vec3::ZERO,Vec3::new(0.,0.,-1.)];
        let solved=[Vec3::ZERO,Vec3::new(1e-9,0.,-1.)];
        let b=VertexBinding{guide_a:0,guide_b:1,blend:1.,mobility:1.,rigid:false};
        let apply=|key,b,out:&mut[Vec3]|deform_transient(proof(),
            &NativePose{key,vertices:&v,guides:&base},
            &SolvedPose{source:key,guides:&solved,accepted_contact:true},&[b],1.,out);
        let mut out=[Vec3::ZERO];
        assert_eq!(apply(key(0),b,&mut out),DeformResult::NativeInvalid);
        assert_eq!(apply(key(1),VertexBinding{guide_b:2,rigid:true,..b},&mut out),DeformResult::NativeInvalid);
        assert_eq!(out,[Vec3::ZERO]);
        assert_eq!(apply(key(1),b,&mut out),DeformResult::Applied{changed_vertices:0});
        assert_eq!(out,v);
    }
    #[test]
    fn later_chain_root_cannot_move_even_when_first_root_is_correct(){
        let base=[Vec3::ZERO,Vec3::new(0.,0.,-1.),Vec3::new(1.,0.,0.),Vec3::new(1.,0.,-1.)];
        let solved=[base[0],base[1],Vec3::new(2.,0.,0.),base[3]];
        let v=[Vec3::new(1.,0.,-1.)];
        let b=[VertexBinding{guide_a:2,guide_b:3,blend:0.5,mobility:1.,rigid:false}];
        let native=NativePose{key:key(1),vertices:&v,guides:&base};
        let frame=SolvedPose{source:key(1),guides:&solved,accepted_contact:true};
        let mut out=[Vec3::new(9.,9.,9.)];
        assert_eq!(deform_transient_with_pins(proof(),&native,&frame,&b,&[0,2],2.,&mut out),DeformResult::NativeStale);
        assert_eq!(out,[Vec3::new(9.,9.,9.)]);
    }
    #[test]
    fn unknown_stale_or_bad_binding_leaves_entire_destination_untouched() {
        let v=[Vec3::ZERO;2];let base=[Vec3::ZERO,Vec3::new(0.,0.,-1.)];
        let solved=[Vec3::ZERO,Vec3::new(0.2,0.,-1.)];
        let native=NativePose{key:key(1),vertices:&v,guides:&base};
        let correct=SolvedPose{source:key(1),guides:&solved,accepted_contact:true};
        let stale=SolvedPose{source:key(2),guides:&solved,accepted_contact:true};
        let b=[VertexBinding{guide_a:0,guide_b:1,blend:0.5,mobility:1.,rigid:false},
            VertexBinding{guide_a:0,guide_b:999,blend:1.,mobility:1.,rigid:false}];
        let sentinel=[Vec3::new(11.,12.,13.);2];let mut out=sentinel;
        assert_eq!(deform_transient(ActivationProof::default(),&native,&correct,&b,1.,&mut out),DeformResult::NativeUnverified);
        assert_eq!(deform_transient(proof(),&native,&stale,&b,1.,&mut out),DeformResult::NativeStale);
        assert_eq!(deform_transient(proof(),&native,&correct,&b,1.,&mut out),DeformResult::NativeInvalid);
        assert_eq!(out,sentinel);
    }
}
