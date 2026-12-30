//! Worker-only, one closed render-sample census. A candidate is diagnostic:
//! never a draw ticket, activation flag, or independently verified Sim ID.
//! No proximity matching or assumption that the selected Sim owns a draw.
//! Passes may execute in a different order from their recording.
//!
//! Caller supplies a complete independent actor roster and all submissions
//! for the same census. Never construct actor poses from the draws being
//! tested. Missing, filtered or dropped observations invalidate the census.
use crate::{
    live_catalog::Binding,
    native_draw::{DrawArguments, ResourceIdentity},
    profile::{CasPart, DecodedGeometry, ProfileKey, ResourceKey},
    runtime::HairIdentity,
    skin::{self, Input, Morph, Scratch},
    solver::Vec3,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Cas,
    Live,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub mode: Mode,
    pub device: u64,
    pub lot: u64,
    pub frame: u64,
    pub tick: u64,
    /// Common generation of the complete independently sampled scene.
    pub scene: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asset {
    pub casp: ResourceKey,
    pub geom: ResourceKey,
    pub profile: ProfileKey,
    pub lod: u8,
    pub material: u64,
    pub rig: u64,
    pub topology: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pass {
    pub generation: u64,
    pub pipeline: ResourceIdentity,
    pub stage: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Exact submission with the current resource lifetimes and execution.
    Current {
        command_list: u64,
        execution: u64,
        context: u64,
        constant_owner: u64,
    },
    RecordedOnly,
    Historical,
}
#[derive(Clone, Copy, Debug)]
pub struct Submission {
    pub sample: Sample,
    pub ordinal: u64,
    pub source: Provenance,
    pub pass: Pass,
    pub asset: Asset,
    pub args: DrawArguments,
    /// Exact current IA resources in index, base and morph order.
    pub streams: [ResourceIdentity; 3],
    pub offsets: [u32; 3],
    pub pose_generation: u64,
}
pub struct Draw<'a> {
    submission: Submission,
    positions: &'a [Vec3],
    palette: u64,
    bones: &'a [u32; 60],
}
impl Draw<'_> {
    pub(crate) fn submission(&self) -> Submission { self.submission }
}
/// Source-verified native pose from the actor side of the adapter in the
/// exact GEOM order. A wardrobe snapshot alone cannot supply this evidence.
#[derive(Clone, Copy)]
pub struct Actor<'a> {
    pub sample: Sample,
    pub key: HairIdentity,
    pub asset: Asset,
    pub part: &'a CasPart,
    pub pose_generation: u64,
    pub positions: &'a [Vec3],
    pub palette: u64,
    pub bones: &'a [u32; 60],
    pub passes: &'a [Pass],
}
pub struct Scene<'a> {
    pub sample: Sample,
    pub actors: &'a [Actor<'a>],
    pub draws: &'a [Draw<'a>],
    /// Counts from a separate full-scene boundary, before collection limits.
    pub actor_count: usize,
    pub submission_count: usize,
    pub dropped: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    Incomplete,
    Stale,
    Historical,
    Unexecuted,
    ConstantOwner,
    Range,
    Source,
    Pose,
    Pass,
    Ambiguous,
    Missing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub actor_index: usize,
    pub draw_index: usize,
    pub pass_index: usize,
}
fn resource(r: ResourceIdentity, s: Sample) -> bool {
    r.handle != 0 && r.device_generation == s.device && r.generation != 0
}
fn pass(p: Pass, s: Sample) -> bool {
    resource(p.pipeline, s)
        && p.generation != 0
        && matches!(p.stage, 900 | 931 | 902 | 933 | 967 | 992)
}
fn valid_asset(a: Asset) -> bool {
    let p = a.profile;
    a.geom.kind == 0x015A1849
        && a.casp.kind == 0x034AEECB
        && [
            a.geom.instance,
            a.casp.instance,
            a.material,
            a.rig,
            a.topology,
            p.material_revision,
            p.morph_revision,
            p.game_build,
            p.profile_policy_revision,
        ]
        .iter()
        .all(|x| *x != 0)
        && [
            p.geometry_sha256,
            p.rig_sha256,
            p.scalp_sha256,
            p.semantic_qualification_sha256,
        ]
        .iter()
        .all(|x| *x != [0; 32])
}
impl Provenance {
    fn current(self) -> Result<(), Reject> {
        match self {
            Provenance::Historical => return Err(Reject::Historical),
            Provenance::RecordedOnly => return Err(Reject::Unexecuted),
            Provenance::Current {
                command_list,
                execution,
                context,
                constant_owner,
            } => {
                if command_list == 0 || execution == 0 {
                    return Err(Reject::Unexecuted);
                }
                if context == 0 || constant_owner != context {
                    return Err(Reject::ConstantOwner);
                }
            }
        }
        Ok(())
    }
}
impl Submission {
    fn validate(&self) -> Result<(), Reject> {
        let s = self.sample;
        self.source.current()?;
        if !pass(self.pass, s) {
            return Err(Reject::Pass);
        }
        if self.ordinal == 0
            || self.pose_generation == 0
            || !valid_asset(self.asset)
            || self.streams.iter().any(|&r| !resource(r, s))
            || self
                .streams
                .iter()
                .enumerate()
                .any(|(i, a)| self.streams[..i].iter().any(|b| a.handle == b.handle))
        {
            return Err(Reject::Source);
        }
        let a = self.args;
        if a.instance_count != 1
            || a.first_instance != 0
            || a.first_index != 0
            || a.vertex_offset != 0
            || a.index_count == 0
            || a.index_count % 3 != 0
            || self.offsets != [0; 3]
        {
            return Err(Reject::Range);
        }
        Ok(())
    }
}

/// Prepare once on a worker. The catalog and profile must be from the same
/// effective provider revision. Rebuild on palette or roster changes.
pub struct Prepared {
    asset: Asset,
    geometry: DecodedGeometry,
    binding: Binding,
}
impl Prepared {
    pub fn new(
        asset: Asset,
        entry: &crate::live_catalog::Entry<'_>,
        raw: &[u8],
        vb0: &[u8],
    ) -> Result<Self, Reject> {
        if !valid_asset(asset)
            || asset.geom != entry.mesh
            || asset.profile.geometry_sha256 != entry.geometry_sha256
            || entry.lod_mask & 1u32.checked_shl(asset.lod as u32).unwrap_or(0) == 0
        {
            return Err(Reject::Source);
        }
        entry.verify_geometry(raw).map_err(|_| Reject::Source)?;
        let geometry =
            crate::profile::decode_geom_resource(raw, &crate::classifier::Config::default())
                .map_err(|_| Reject::Source)?;
        let binding = entry
            .bind(vb0, entry.pattern_sha256)
            .map_err(|_| Reject::Source)?;
        binding
            .verify_source(&geometry, vb0)
            .map_err(|_| Reject::Source)?;
        Ok(Self {
            asset,
            geometry,
            binding,
        })
    }
    pub fn geometry(&self) -> &DecodedGeometry {
        &self.geometry
    }
    pub fn palette(&self) -> &[u8] {
        &self.binding.palette
    }
}

/// Current whole 16-bit index stream only. Submit a previously authenticated
/// GEOM, palette binding and profile from one exact provider revision.
/// The decoder verifies the live 36 + 16 declaration, exact shader bytecode,
/// skin weights, palette slots and all position inputs. No digest-only route.
pub fn decode<'a>(
    scratch: &'a mut Scratch,
    submission: Submission,
    prepared: &'a Prepared,
    indices: &[u8],
    input: Input<'_>,
    morph: Morph<'_>,
) -> Result<Draw<'a>, Reject> {
    submission.validate()?;
    if submission.asset != prepared.asset {
        return Err(Reject::Source);
    }
    let source = &prepared.geometry;
    let binding = &prepared.binding;
    if indices.len() != submission.args.index_count as usize * 2
        || indices.len() != source.triangles.len() * 6
        || input.layout != skin::CAS_LAYOUT
        || morph.stride != 16
        || input.vertex_count != source.positions.len()
        || input.source_skin != source.skin
        || input.palette != binding.palette
    {
        return Err(Reject::Range);
    }
    for (actual, expected) in indices
        .chunks_exact(2)
        .zip(source.triangles.iter().flatten())
    {
        if u16::from_le_bytes([actual[0], actual[1]]) as u32 != *expected
            || *expected as usize >= input.vertex_count
        {
            return Err(Reject::Source);
        }
    }
    binding
        .verify_source(source, input.vertices)
        .map_err(|_| Reject::Source)?;
    let pose = scratch
        .decode_morph(input, morph)
        .map_err(|_| Reject::Pose)?;
    if pose.shader != submission.pass.stage {
        return Err(Reject::Pass);
    }
    if pose.used_palette != binding.used_palette {
        return Err(Reject::Source);
    }
    Ok(Draw {
        submission,
        positions: pose.positions,
        palette: pose.used_palette,
        bones: &binding.bone_hashes,
    })
}
fn same_pose(a: &[Vec3], b: &[Vec3]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.x.to_bits() == y.x.to_bits()
                && x.y.to_bits() == y.y.to_bits()
                && x.z.to_bits() == y.z.to_bits()
        })
}
fn matches(a: &Actor<'_>, d: &Draw<'_>) -> bool {
    // A recolor can have a distinct CASP and swatch but exactly the same
    // vertex stream. Only independently observed features can split owners.
    // Signed zero is not an independent spatial difference.
    a.asset.profile.geometry_sha256 == d.submission.asset.profile.geometry_sha256
        && a.palette == d.palette
        && (0..60).all(|i| a.palette & (1 << i) == 0 || a.bones[i] == d.bones[i])
        && a.positions.len() == d.positions.len()
        && a.positions
            .iter()
            .zip(d.positions)
            .all(|(x, y)| x.x == y.x && x.y == y.y && x.z == y.z)
}
fn validate_actor(a: &Actor<'_>, sample: Sample) -> Result<(), Reject> {
    let k = a.key;
    if a.sample != sample
        || k.device_generation != sample.device
        || k.lot_generation != sample.lot
        || k.sim == 0
        || k.instance_generation == 0
        || a.pose_generation == 0
    {
        return Err(Reject::Stale);
    }
    if !valid_asset(a.asset)
        || k.mesh != a.asset.geom.instance
        || k.rig != a.asset.rig
        || k.material != a.asset.material
        || k.lod != a.asset.lod
        || !a.part.links_hair(k.lod, a.asset.geom)
        || a.palette == 0
        || a.palette >> 60 != 0
    {
        return Err(Reject::Source);
    }
    if !(1..=250_000).contains(&a.positions.len()) || !a.positions.iter().all(|p| p.finite()) {
        return Err(Reject::Pose);
    }
    if !a
        .passes
        .iter()
        .any(|p| matches!(p.stage, 902 | 933 | 967 | 992))
    {
        return Err(Reject::Pass);
    }
    for (i, p) in a.passes.iter().enumerate() {
        if !pass(*p, sample) || a.passes[..i].iter().any(|q| q.generation == p.generation) {
            return Err(Reject::Pass);
        }
    }
    Ok(())
}
fn census(s: &Scene<'_>) -> Result<(), Reject> {
    let sample = s.sample;
    if sample.device == 0 || sample.lot == 0 || sample.frame == 0 || sample.scene == 0 {
        return Err(Reject::Stale);
    }
    if s.dropped != 0
        || s.actor_count != s.actors.len()
        || s.submission_count != s.draws.len()
        || s.actors.is_empty()
        || s.draws.is_empty()
    {
        return Err(Reject::Incomplete);
    }
    let mut required = 0usize;
    for (i, a) in s.actors.iter().enumerate() {
        validate_actor(a, sample)?;
        if s.actors[..i].iter().any(|other| other.key == a.key) {
            return Err(Reject::Ambiguous);
        }
        required = required
            .checked_add(a.passes.len())
            .ok_or(Reject::Incomplete)?;
    }
    if required != s.draws.len() {
        return Err(Reject::Incomplete);
    }
    for (i, d) in s.draws.iter().enumerate() {
        let sub = d.submission;
        sub.validate()?;
        if sub.sample != sample {
            return Err(Reject::Stale);
        }
        if s.draws[..i]
            .iter()
            .any(|o| o.submission.ordinal == sub.ordinal)
        {
            return Err(Reject::Ambiguous);
        }
    }
    Ok(())
}

/// Require a bijection across the entire census. Duplicate geometry on two
/// actors is supported only when their independently sampled posed streams
/// distinguish them. Scope this call to a closed census, never a log sample.
/// Returns indexes into that scene only. The batch cannot authorize rendering.
pub fn join(s: &Scene<'_>, ordinal: u64) -> Result<Candidate, Reject> {
    census(s)?;
    let mut result = None;
    for (draw_index, d) in s.draws.iter().enumerate() {
        let mut owners = s.actors.iter().enumerate().filter(|(_, a)| matches(a, d));
        let (actor_index, a) = owners.next().ok_or(Reject::Missing)?;
        if owners.next().is_some() {
            return Err(Reject::Ambiguous);
        }
        // Unique spatial association still requires exact bits and the full
        // asset contract before it can be reported as a diagnostic candidate.
        if a.asset != d.submission.asset || !same_pose(a.positions, d.positions) {
            return Err(Reject::Missing);
        }
        if a.pose_generation != d.submission.pose_generation {
            return Err(Reject::Stale);
        }
        let pass_index = a
            .passes
            .iter()
            .position(|p| *p == d.submission.pass)
            .ok_or(Reject::Pass)?;
        for prior in &s.draws[..draw_index] {
            if prior.submission.asset != a.asset || !matches(a, prior) {
                continue;
            }
            if prior.submission.pass.generation == d.submission.pass.generation {
                return Err(Reject::Ambiguous);
            }
            if prior.submission.streams != d.submission.streams
                || prior.submission.args != d.submission.args
            {
                return Err(Reject::Range);
            }
        }
        if d.submission.ordinal == ordinal {
            result = Some(Candidate {
                actor_index,
                draw_index,
                pass_index,
            });
        }
    }
    // Each draw now owns exactly one distinct required pass. Equal census
    // counts imply no actor was starved and no required pass was omitted.
    result.ok_or(Reject::Missing)
}
#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: Sample = Sample {
        mode: Mode::Cas,
        device: 1,
        lot: 2,
        scene: 3,
        frame: 4,
        tick: 5,
    };
    const BONES: [u32; 60] = [19; 60];
    const A: [Vec3; 3] = [
        Vec3 {
            x: 1.,
            y: 0.,
            z: 0.,
        },
        Vec3 {
            x: 1.,
            y: -1.,
            z: 0.,
        },
        Vec3 {
            x: 1.,
            y: -1.,
            z: 1.,
        },
    ];
    const B: [Vec3; 3] = [
        Vec3 {
            x: 2.,
            y: 0.,
            z: 0.,
        },
        Vec3 {
            x: 2.,
            y: -1.,
            z: 0.,
        },
        Vec3 {
            x: 2.,
            y: -1.,
            z: 1.,
        },
    ];
    const fn res(id: u64) -> ResourceIdentity {
        ResourceIdentity {
            handle: id,
            generation: 1,
            device_generation: 1,
        }
    }
    const PASSES: [Pass; 2] = [
        Pass {
            generation: 1,
            pipeline: res(7),
            stage: 992,
        },
        Pass {
            generation: 2,
            pipeline: res(8),
            stage: 931,
        },
    ];
    const ASSET: Asset = Asset {
        casp: ResourceKey {
            kind: 0x034aeecb,
            group: 0,
            instance: 42,
        },
        geom: ResourceKey {
            kind: 0x015a1849,
            group: 0,
            instance: 43,
        },
        profile: ProfileKey {
            geometry_sha256: [1; 32],
            rig_sha256: [2; 32],
            scalp_sha256: [3; 32],
            semantic_qualification_sha256: [4; 32],
            material_revision: 55,
            morph_revision: 66,
            game_build: 77,
            profile_policy_revision: 1,
        },
        lod: 0,
        material: 33,
        rig: 44,
        topology: 3,
    };
    fn part() -> CasPart {
        CasPart {
            version: 1,
            body_type: 2,
            age_gender: 1,
            species: 1,
            occult_mask: None,
            region_map: ASSET.casp,
            lods: [(0, vec![ASSET.geom])].into(),
        }
    }
    fn actor<'a>(part: &'a CasPart, sim: u64, positions: &'a [Vec3]) -> Actor<'a> {
        Actor {
            sample: SAMPLE,
            key: HairIdentity {
                sim,
                mesh: 43,
                rig: 44,
                material: 33,
                outfit: 4,
                occult_form: 5,
                lot_generation: 2,
                device_generation: 1,
                instance_generation: sim + 7,
                lod: 0,
            },
            asset: ASSET,
            part,
            pose_generation: 6,
            positions,
            palette: 1,
            bones: &BONES,
            passes: &PASSES,
        }
    }
    fn draw(n: u64, p: usize, positions: &[Vec3]) -> Draw<'_> {
        Draw {
            submission: Submission {
                sample: SAMPLE,
                ordinal: n,
                source: Provenance::Current {
                    command_list: n,
                    execution: 10 - n,
                    context: 11,
                    constant_owner: 11,
                },
                pass: PASSES[p],
                asset: ASSET,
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
            },
            positions,
            palette: 1,
            bones: &BONES,
        }
    }
    fn scene<'a>(actors: &'a [Actor<'a>], draws: &'a [Draw<'a>]) -> Scene<'a> {
        Scene {
            sample: SAMPLE,
            actors,
            draws,
            actor_count: actors.len(),
            submission_count: draws.len(),
            dropped: 0,
        }
    }
    #[test]
    #[ignore = "Needs private EA catalog, pinned game/content and a direct observer log"]
    fn historical_full_draw_pairs_never_supply_current_ownership() {
        use crate::live_catalog::Catalog;
        use std::collections::BTreeMap;
        fn digest(s: &str) -> [u8; 32] {
            assert_eq!(s.len(), 64);
            std::array::from_fn(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
        }
        let env = |k| std::env::var(k).unwrap();
        let bytes = std::fs::read(env("THP_EA_CATALOG")).unwrap();
        let catalog = Catalog::open(
            &bytes,
            digest(&env("THP_GAME_SHA")),
            digest(&env("THP_CONTENT_SHA")),
        )
        .unwrap();
        let log = std::fs::read_to_string(env("THP_HISTORY_LOG")).unwrap();
        let fields = |line: &str| {
            line.split_ascii_whitespace()
                .skip(1)
                .filter_map(|p| p.split_once('=').map(|(a, b)| (a.to_owned(), b.to_owned())))
                .collect::<BTreeMap<_, _>>()
        };
        let key = |row: &BTreeMap<String, String>| {
            ["ordinal", "batch", "exec", "vs"].map(|k| row[k].parse::<u64>().unwrap())
        };
        let mut poses = BTreeMap::new();
        for l in log.lines().filter(|l| l.starts_with("THP_POSE ")) {
            let p = fields(l);
            if p["rc"] == "0" {
                assert!(poses.insert(key(&p), p).is_none());
            }
        }
        let mut groups = BTreeMap::<_, Vec<u64>>::new();
        let (mut listed, mut rejected, mut owner_unknown) = (0, 0, 0);
        for l in log.lines().filter(|l| l.starts_with("THP_HISTORY ")) {
            let d = fields(l);
            let ticket = key(&d);
            let Some(p) = poses.remove(&ticket) else {
                continue;
            };
            if d["index_sha"].len() != 64 {
                continue;
            }
            let n = p["vertices"].parse::<u32>().unwrap();
            let count = d["count"].parse::<u32>().unwrap();
            let Some(entry) = catalog.lookup(digest(&d["index_sha"]), count, n) else {
                continue;
            };
            listed += 1;
            assert_eq!(d["width"], "2");
            assert_eq!(d["ib_bytes"], (count * 2).to_string());
            assert_eq!(d["vb_bytes"], (n * 36).to_string());
            assert_eq!(d["morph_stride"], "16");
            assert_eq!(d["morph_bytes"], (n * 16).to_string());
            assert_eq!(d["current"], "0");
            assert_eq!(p["current"], "0");
            assert_eq!(d["identity_unqualified"], "1");
            if d["weight_pattern"].len() != 64
                || digest(&d["weight_pattern"]) != entry.pattern_sha256
            {
                continue;
            }
            let signature = (
                entry.mesh,
                digest(&d["vertex_sha"]),
                digest(&d["morph_sha"]),
                p["palette"].clone(),
                p["digest"].clone(),
            );
            groups.entry(signature).or_default().push(ticket[3]);
            owner_unknown += usize::from(d["cb_owner"] == "0");
            rejected += usize::from(Provenance::Historical.current() == Err(Reject::Historical));
        }
        // A two-pass signature match is a diagnostic count, not proof of
        // common frame or owner. No merging by time/order/proximity.
        let mut pair_count = 0;
        for stages in groups.values_mut() {
            stages.sort_unstable();
            if stages.as_slice() == [931, 992] {
                pair_count += 1;
            }
        }
        let n: usize = groups.values().map(Vec::len).sum();
        println!("index_candidates={listed} exact_weight={n} distinct_signatures={} vs931_992_pairs={pair_count} unknown_cb_owner={owner_unknown} historical_rejections={rejected}",groups.len());
        assert!(pair_count > 0);
        assert_eq!(n, rejected);
    }
    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn whole_stream_visible_and_shadow_join_without_digest_shortcut() {
        use crate::profile::SkinWeights;
        // Independent fixed pins for a one-bone, one-triangle catalog entry.
        let mut blob = [0u8; 580];
        blob[..8].copy_from_slice(b"THPEA001");
        blob[8] = 1;
        blob[12..16].copy_from_slice(&460u32.to_le_bytes());
        blob[16] = 1;
        blob[20] = 2;
        blob[24..56].fill(1);
        blob[56..88].fill(2);
        blob[88..120].copy_from_slice(&[
            34, 92, 70, 123, 128, 13, 218, 208, 175, 48, 221, 217, 20, 98, 31, 222, 38, 126, 219,
            223, 246, 233, 90, 15, 123, 58, 214, 253, 144, 210, 152, 132,
        ]);
        let row = &mut blob[120..];
        let index = [
            144, 194, 105, 137, 33, 202, 159, 208, 41, 80, 190, 53, 63, 114, 24, 136, 118, 14, 51,
            171, 80, 149, 162, 30, 80, 241, 228, 54, 11, 109, 225, 160,
        ];
        row[..32].copy_from_slice(&index);
        row[32..64].fill(1);
        row[64..96].copy_from_slice(&[
            32, 163, 193, 132, 135, 52, 113, 178, 139, 85, 38, 92, 100, 206, 53, 83, 216, 115, 129,
            123, 228, 19, 86, 183, 174, 201, 34, 210, 11, 132, 206, 155,
        ]);
        row[96..128].fill(4);
        row[128..132].copy_from_slice(&ASSET.geom.kind.to_le_bytes());
        row[136] = 43;
        row[144] = 3;
        row[148] = 3;
        row[152] = 1;
        row[156] = 1;
        row[158] = 1;
        row[220] = 19;
        let catalog = crate::live_catalog::Catalog::open(&blob, [1; 32], [2; 32]).unwrap();
        let entry = catalog.lookup(index, 3, 3).unwrap();
        let mut vb = [0u8; 108];
        let mut extra = [0u8; 48];
        for (i, v) in vb.chunks_exact_mut(36).enumerate() {
            v[0..2].copy_from_slice(&8192i16.to_le_bytes());
            if i >= 1 {
                v[2..4].copy_from_slice(&(-8192i16).to_le_bytes());
            }
            if i == 2 {
                v[4..6].copy_from_slice(&8192i16.to_le_bytes());
            }
            v[8..11].copy_from_slice(&[128, 128, 255]);
            v[24] = 255;
            v[28..31].copy_from_slice(&[255, 128, 128]);
            extra[16 * i + 8..16 * i + 11].copy_from_slice(&[127, 127, 255]);
        }
        let prepared = Prepared {
            asset: ASSET,
            binding: entry.bind(&vb, entry.pattern_sha256).unwrap(),
            geometry: DecodedGeometry {
                version: 15,
                shader_hash: 0,
                merge_group: 0,
                sort_order: 0,
                positions: vec![[0.; 3]; 3],
                triangles: vec![[0, 1, 2]],
                skin: vec![
                    SkinWeights {
                        palette_indices: [0; 4],
                        weights: [1., 0., 0., 0.]
                    };
                    3
                ],
                palette_hashes: vec![19],
                weight_encoding: None,
            },
        };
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
            source_skin: &prepared.geometry.skin,
            palette: prepared.palette(),
        };
        let morph = Morph {
            vertices: &extra,
            stride: 16,
            cb4: &[0; 208],
        };
        let (mut x, mut y) = (Scratch::new(3).unwrap(), Scratch::new(3).unwrap());
        let (first, second) = (draw(1, 0, &A).submission, draw(2, 1, &A).submission);
        let ib = [0, 0, 1, 0, 2, 0];
        assert!(matches!(
            decode(&mut x, first, &prepared, &[0, 0, 2, 0, 1, 0], input, morph),
            Err(Reject::Source)
        ));
        assert!(matches!(
            decode(&mut x, second, &prepared, &ib, input, morph),
            Err(Reject::Pass)
        ));
        assert!(matches!(
            decode(
                &mut x,
                first,
                &prepared,
                &ib,
                input,
                Morph {
                    stride: 12,
                    ..morph
                }
            ),
            Err(Reject::Range)
        ));
        let visible = decode(&mut x, first, &prepared, &ib, input, morph).unwrap();
        let shadow = decode(
            &mut y,
            second,
            &prepared,
            &ib,
            Input {
                shader_sha256: skin::VS931,
                shader_bytes: 1756,
                ..input
            },
            morph,
        )
        .unwrap();
        let part = part();
        assert!(join(&scene(&[actor(&part, 1, &A)], &[visible, shadow]), 1).is_ok());
    }
    #[test]
    fn identical_style_shared_buffers_interleaved_passes() {
        let p = part();
        let mut roster = [actor(&p, 1, &A), actor(&p, 2, &B)];
        let draws = [
            draw(1, 1, &B),
            draw(2, 0, &A),
            draw(3, 0, &B),
            draw(4, 1, &A),
        ];
        assert_eq!(
            join(&scene(&roster, &draws), 3),
            Ok(Candidate {
                actor_index: 1,
                draw_index: 2,
                pass_index: 0
            })
        );
        assert_eq!(
            join(&scene(&roster, &draws), 4),
            Ok(Candidate {
                actor_index: 0,
                draw_index: 3,
                pass_index: 1
            })
        );
        roster[1].positions = &A;
        let identical = [
            draw(1, 1, &A),
            draw(2, 0, &A),
            draw(3, 0, &A),
            draw(4, 1, &A),
        ];
        assert_eq!(join(&scene(&roster, &identical), 2), Err(Reject::Ambiguous));
    }
    #[test]
    fn recolor_and_signed_zero_cannot_identify_an_owner() {
        let p = part();
        let mut other = A;
        other[0].z = -0.0;
        let mut actors = [actor(&p, 1, &A), actor(&p, 2, &other)];
        actors[1].asset.casp.instance += 1;
        actors[1].asset.material += 1;
        actors[1].key.material = actors[1].asset.material;
        let mut draws = [
            draw(1, 0, &A),
            draw(2, 1, &A),
            draw(3, 0, &other),
            draw(4, 1, &other),
        ];
        for d in &mut draws[2..] {
            d.submission.asset = actors[1].asset;
        }
        assert_eq!(join(&scene(&actors, &draws), 1), Err(Reject::Ambiguous));
        // Even with only one owner, signed zero cannot relax bit verification.
        actors[0].positions = &other;
        assert_eq!(
            join(&scene(&actors[..1], &draws[..2]), 1),
            Err(Reject::Missing)
        );
    }

    #[test]
    fn wrong_pass_missing_or_stale_never_joins() {
        let p = part();
        let roster = [actor(&p, 1, &A)];
        let try_pair = |d: Draw<'_>| join(&scene(&roster, &[draw(1, 0, &A), d]), 1);
        let mut d = draw(2, 1, &A);
        d.submission.pass.stage = 992;
        assert_eq!(try_pair(d), Err(Reject::Pass));
        let mut d = draw(2, 1, &A);
        d.submission.pass.stage = 5634;
        assert_eq!(try_pair(d), Err(Reject::Pass));
        let mut d = draw(2, 1, &A);
        d.submission.sample.frame += 1;
        assert_eq!(try_pair(d), Err(Reject::Stale));
        let mut d = draw(2, 1, &A);
        d.submission.streams[1].generation += 1;
        assert_eq!(try_pair(d), Err(Reject::Range));
        let mut d = draw(2, 1, &A);
        d.submission.args.first_index = 1;
        assert_eq!(try_pair(d), Err(Reject::Range));
        let mut d = draw(2, 1, &A);
        d.submission.source = Provenance::RecordedOnly;
        assert_eq!(try_pair(d), Err(Reject::Unexecuted));
        let mut d = draw(2, 1, &A);
        d.submission.source = Provenance::Historical;
        assert_eq!(try_pair(d), Err(Reject::Historical));
        let mut d = draw(2, 1, &A);
        d.submission.source = Provenance::Current {
            command_list: 1,
            execution: 3,
            context: 22,
            constant_owner: 0,
        };
        assert_eq!(try_pair(d), Err(Reject::ConstantOwner));
        let mut d = draw(2, 1, &A);
        d.submission.asset.profile.morph_revision += 1;
        assert_eq!(try_pair(d), Err(Reject::Missing));
        let mut d = draw(2, 1, &A);
        d.submission.asset.profile.rig_sha256 = [5; 32];
        assert_eq!(try_pair(d), Err(Reject::Missing));
        let mut d = draw(2, 1, &A);
        d.submission.pose_generation += 1;
        assert_eq!(try_pair(d), Err(Reject::Stale));
        assert_eq!(try_pair(draw(2, 0, &A)), Err(Reject::Ambiguous));
        let mut points = A;
        points[2].y = f32::from_bits(points[2].y.to_bits() + 1);
        assert_eq!(try_pair(draw(2, 1, &points)), Err(Reject::Missing));
        assert_eq!(
            join(&scene(&roster, &[draw(1, 0, &A)]), 1),
            Err(Reject::Incomplete)
        );
        let draws = [draw(1, 0, &A), draw(2, 1, &A)];
        let mut s = scene(&roster, &draws);
        s.dropped = 1;
        assert_eq!(join(&s, 1), Err(Reject::Incomplete));
        let mut bad = part();
        bad.body_type = 4;
        assert_eq!(
            join(&scene(&[actor(&bad, 1, &A)], &draws), 1),
            Err(Reject::Source)
        );
    }
}
