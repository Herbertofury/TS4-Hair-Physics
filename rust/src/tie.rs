//! Worker-only evidence of a bound lock. A narrow shape alone is insufficient:
//! require a ring, identical weighted seam vertices on both sides, real scalp
//! attachment on the proximal side, and multiple independently hanging locks.
//! The components stay separate. No vertex or index welding is performed.
use crate::{
    classifier::Config,
    profile::{DecodedGeometry, GeneratedProfile, ProfileStatus},
    solver::Vec3,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistalClass {
    FlaredTail,
    CoherentBundle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TieEvidence {
    pub component: usize,
    pub anchors: Vec<u32>,
    pub distal: Vec<u32>,
    pub band_components: Vec<usize>,
    pub proximal_components: Vec<usize>,
    pub class: DistalClass,
    pub neck_radius: f32,
    pub distal_length: f32,
}

fn point(g: &DecodedGeometry, v: u32) -> Vec3 {
    let [x, y, z] = g.positions[v as usize];
    Vec3::new(x, y, z)
}
fn bounds(g: &DecodedGeometry, vertices: &[u32]) -> (Vec3, Vec3) {
    let mut lo = point(g, vertices[0]);
    let mut hi = lo;
    for &v in vertices {
        let p = point(g, v);
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    (lo, hi)
}

type Seam = ([u32; 3], [(u32, u32); 4]);
fn seam(g: &DecodedGeometry, i: usize) -> Option<Seam> {
    let skin = &g.skin[i];
    let mut weights = [(0, 0); 4];
    let mut head = 0.;
    let mut sum = 0.;
    for (lane, (&j, &w)) in skin.palette_indices.iter().zip(&skin.weights).enumerate() {
        if w == 0. {
            continue;
        }
        if !w.is_finite() || !(0.0..=1.0).contains(&w) {
            return None;
        }
        let bone = *g.palette_hashes.get(j as usize)?;
        if bone == 0x0f97b21b {
            head += w;
        }
        sum += w;
        weights[lane] = (bone, w.to_bits());
    }
    if !(0.98..=1.02).contains(&sum) || head < 0.85 * sum {
        return None;
    }
    weights.sort_unstable();
    Some((
        g.positions[i].map(|x| if x == 0. { 0 } else { x.to_bits() }),
        weights,
    ))
}

fn ring(g: &DecodedGeometry, ids: &[u32], scale: f32) -> Option<(Vec3, f32)> {
    if ids.len() < 16 {
        return None;
    }
    let (lo, hi) = bounds(g, ids);
    let center = (hi + lo) * 0.5;
    let points = || ids.iter().map(|&v| point(g, v) - center);
    let largest = |a: &Vec3, b: &Vec3| a.dot(*a).total_cmp(&b.dot(*b));
    let diameter = points().max_by(largest)?;
    let radius = diameter.length();
    if !(0.10 * scale..=0.41 * scale).contains(&radius) {
        return None;
    }
    let x = diameter / radius;
    let side = points().map(|p| p - x * x.dot(p)).max_by(largest)?;
    if side.length() < 0.68 * radius {
        return None;
    }
    let y = side / side.length();
    let fits = |x: Vec3, y: Vec3, thickness: f32| {
        let z = x.cross(y);
        let mut sectors = 0u8;
        let mut sum = 0.;
        let mut sum2 = 0.;
        for p in points() {
            let (a, b) = (p.dot(x), p.dot(y));
            let radial = (a * a + b * b).sqrt() / radius;
            if radial < 0.40 || p.dot(z).abs() > thickness * radius {
                return false;
            }
            sum += radial;
            sum2 += radial * radial;
            let octant = ((a < 0.) as u8) * 4 + ((b < 0.) as u8) * 2 + (a.abs() < b.abs()) as u8;
            sectors |= 1 << octant;
        }
        let n = ids.len() as f32;
        sectors.count_ones() >= 7 && sum2 / n - (sum / n).powi(2) < 0.13f32.powi(2)
    };
    if fits(x, y, 0.65) {
        return Some((center, radius));
    }
    // Wide bands have long diagonals that do not lie in the cross-section
    // plane. Test the independent principal and diagonal section planes.
    for axis in [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 1., 0.],
        [1., -1., 0.],
        [1., 0., 1.],
        [1., 0., -1.],
        [0., 1., 1.],
        [0., 1., -1.],
        [1., 1., 1.],
        [1., 1., -1.],
        [1., -1., 1.],
        [1., -1., -1.],
    ] {
        let z = Vec3::new(axis[0], axis[1], axis[2]);
        let z = z / z.length();
        let v = if z.x.abs() < 0.9 {
            z.cross(Vec3::new(1., 0., 0.))
        } else {
            z.cross(Vec3::new(0., 1., 0.))
        };
        let v = v / v.length();
        if fits(v, z.cross(v), 0.78) {
            return Some((center, radius));
        }
    }
    None
}

/// Run only on the already verified same-bind scalp and the corresponding
/// complete profile. A distal card may have no direct scalp root of its own.
pub fn detect_ties(
    g: &DecodedGeometry,
    distances: &[f32],
    profile: &GeneratedProfile,
    cfg: Config,
) -> Vec<TieEvidence> {
    let n = g.positions.len();
    if !profile.original_skinning_unchanged
        || matches!(
            profile.status,
            ProfileStatus::Invalid | ProfileStatus::Unqualified
        )
        || n == 0
        || n > cfg.maximum_vertices
        || g.skin.len() != n
        || distances.len() != n
        || profile.anchors.len() != n
        || !cfg.full_mobility_distance.is_finite()
        || cfg.full_mobility_distance <= 0.
        || !cfg.root_proximity.is_finite()
        || cfg.root_proximity < 0.
        || g.positions.iter().flatten().any(|x| !x.is_finite())
        || distances.iter().any(|x| !x.is_finite() || *x < 0.)
    {
        return Vec::new();
    }
    let parts = &profile.components;
    let mut owner = vec![usize::MAX; n];
    let mut contacts: BTreeMap<Seam, Vec<(usize, u32)>> = BTreeMap::new();
    let mut eligible = BTreeSet::new();
    let scale = cfg.full_mobility_distance;
    for (i, c) in parts.iter().enumerate() {
        let mut candidate = !c.protected_or_ambiguous && c.vertex_indices.len() >= 8;
        for &v in &c.vertex_indices {
            let j = v as usize;
            if j >= n || owner[j] != usize::MAX {
                return Vec::new();
            }
            owner[j] = i;
            if c.protected_or_ambiguous {
                continue;
            }
            if let Some(key) = seam(g, j) {
                contacts.entry(key).or_default().push((i, v));
            } else {
                candidate = false;
            }
        }
        if candidate {
            let (lo, hi) = bounds(g, &c.vertex_indices);
            if (hi - lo).length() <= scale {
                eligible.insert(i);
            }
        }
    }
    if owner.contains(&usize::MAX) {
        return Vec::new();
    }
    // Join evidence only across repeated exact weighted seam samples.
    // Extremely high coincident incidence is ambiguous and never expands
    // into a quadratic all-pairs search.
    let mut seams = BTreeMap::<(usize, usize), usize>::new();
    for members in contacts.values() {
        if members.len() > 16 {
            continue;
        }
        let mut seen = BTreeSet::new();
        for &(i, _) in members {
            if !eligible.contains(&i) || !seen.insert(i) {
                continue;
            }
            for &j in seen.range(..i) {
                *seams.entry((j, i)).or_default() += 1;
            }
        }
    }
    let mut sets = Vec::new();
    let mut adj = vec![Vec::new(); parts.len()];
    for ((a, b), count) in seams {
        if count >= 3 {
            adj[a].push(b);
            adj[b].push(a);
            sets.push(vec![a, b]);
        }
    }
    let mut seen = BTreeSet::new();
    for &start in &eligible {
        sets.push(vec![start]);
        if !seen.insert(start) {
            continue;
        }
        let mut group = vec![start];
        let mut j = 0;
        while j < group.len() {
            for &k in &adj[group[j]] {
                if seen.insert(k) {
                    group.push(k);
                }
            }
            j += 1;
        }
        if group.len() > 2 {
            group.sort_unstable();
            sets.push(group);
        }
    }
    let mut answers = BTreeMap::<usize, TieEvidence>::new();
    let mut ambiguous = BTreeSet::new();
    for group in sets {
        let ids: Vec<_> = group
            .iter()
            .flat_map(|&i| parts[i].vertex_indices.iter().copied())
            .collect();
        let Some((center, radius)) = ring(g, &ids, scale) else {
            continue;
        };
        let mut neighbors = BTreeMap::<usize, BTreeSet<u32>>::new();
        for &v in &ids {
            let Some(key) = seam(g, v as usize) else {
                continue;
            };
            let entries = &contacts[&key];
            if entries.len() > 16 {
                continue;
            }
            for &(i, x) in entries {
                if group.binary_search(&i).is_err() {
                    neighbors.entry(i).or_default().insert(x);
                }
            }
        }
        let mut scalp = 0;
        let mut proximal_components = Vec::new();
        let mut locks = Vec::new();
        let mut tips = Vec::new();
        for (i, mut anchors) in neighbors {
            let part = &parts[i];
            if part.protected_or_ambiguous || part.vertex_indices.len() < 8 {
                continue;
            }
            let mut proximal = 0;
            let shared = anchors.len();
            let mut far = 0;
            let mut away = 0;
            let mut tip = center;
            let mut length = 0f32;
            for &v in &part.vertex_indices {
                let p = point(g, v);
                let d = (p - center).length();
                if d > length {
                    length = d;
                    tip = p;
                }
                if profile.anchors[v as usize] == 1 {
                    anchors.insert(v);
                    if d > 2. * radius && distances[v as usize] <= cfg.root_proximity {
                        proximal += 1;
                    }
                }
                if d > 2. * radius {
                    far += 1;
                    if distances[v as usize] > cfg.root_proximity + 0.2 * scale {
                        away += 1;
                    }
                }
            }
            if proximal >= 3 {
                scalp += 1;
                // A single shared point can be incidental. Pin only strips
                // with a proven multi-point seam and no free hanging ends.
                if shared >= 2 && away * 5 <= far && proximal * 3 >= far {
                    proximal_components.push(i);
                }
                continue;
            }
            if proximal != 0
                || far < 4
                || away * 2 < far
                || length < scale.max(3. * radius)
                || center.y - tip.y < 2. * radius
                || (tip - center).length() > 20. * scale
            {
                continue;
            }
            let distal: Vec<_> = part
                .vertex_indices
                .iter()
                .copied()
                .filter(|v| !anchors.contains(v))
                .collect();
            if distal.len() < cfg.minimum_mobile_vertices as usize {
                continue;
            }
            tips.push((tip - center) / length);
            locks.push((i, anchors.into_iter().collect::<Vec<_>>(), distal, length));
        }
        if scalp < 2 || locks.len() < 2 {
            continue;
        }
        let axis = tips.iter().copied().fold(Vec3::ZERO, |a, b| a + b);
        if axis.length() < tips.len() as f32 * 0.80 {
            continue;
        }
        let axis = axis / axis.length();
        if tips.iter().any(|v| v.dot(axis) < 0.55) {
            continue;
        }
        let class = if tips.iter().any(|v| v.dot(axis) < 0.96) {
            DistalClass::FlaredTail
        } else {
            DistalClass::CoherentBundle
        };
        for (component, anchors, distal, distal_length) in locks {
            if let Some(prev) = answers.get(&component) {
                if !prev.band_components.iter().any(|i| group.contains(i)) {
                    ambiguous.insert(component);
                    continue;
                }
                if prev.band_components.len() >= group.len() {
                    continue;
                }
            }
            answers.insert(
                component,
                TieEvidence {
                    component,
                    anchors,
                    distal,
                    band_components: group.clone(),
                    proximal_components: proximal_components.clone(),
                    class,
                    neck_radius: radius,
                    distal_length,
                },
            );
        }
    }
    answers
        .into_values()
        .filter(|a| !ambiguous.contains(&a.component))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{
        decode_geom_resource, decode_rig, classify_components, scalp_distances, AuthorStyle,
        ProfileEvidence, RegionEvidence,
    };

    // Two scalp strips and two locks share exact seams with a separate band.
    // Keep every index independent to exercise UV-split topology.
    fn assembly() -> (DecodedGeometry, Vec<f32>) {
        use crate::profile::{SkinWeights, WeightEncoding};
        let mut positions = Vec::new();
        let mut triangles = Vec::new();
        let mut distances = Vec::new();
        for level in 0..2 {
            for k in 0..16 {
                let a = std::f32::consts::TAU * k as f32 / 16.;
                positions.push([0.02 * a.cos(), level as f32 * 0.004, 0.02 * a.sin()]);
                distances.push(0.023);
                if level == 0 {
                    let next = (k + 1) % 16;
                    triangles.extend([[k, next, 16 + k], [next, next + 16, k + 16]]);
                }
            }
        }
        for (offset, head) in [(16, true), (24, true), (0, false), (8, false)] {
            for step in 0..5 {
                let i = positions.len() as u32;
                for j in 0..2 {
                    let mut p = positions[offset + j];
                    if head {
                        p[2] += step as f32 * 0.022;
                    } else {
                        p[1] -= step as f32 * 0.035;
                    }
                    positions.push(p);
                    distances.push(if step == 0 {
                        0.023
                    } else if head {
                        0.001
                    } else {
                        step as f32 * 0.035
                    });
                }
                if step != 4 {
                    triangles.extend([[i, i + 1, i + 2], [i + 1, i + 3, i + 2]]);
                }
            }
        }
        let skin = vec![
            SkinWeights {
                palette_indices: [0; 4],
                weights: [1., 0., 0., 0.]
            };
            positions.len()
        ];
        (
            DecodedGeometry {
                version: 15,
                shader_hash: 0,
                merge_group: 0,
                sort_order: 0,
                positions,
                triangles,
                skin,
                palette_hashes: vec![0x0f97b21b, 123],
                weight_encoding: Some(WeightEncoding::NormalizedU8),
            },
            distances,
        )
    }

    #[test]
    fn exact_seams_distinguish_a_hanging_pair_from_an_ornament() {
        use crate::profile::{BoneRole, RigBone};
        let (mut g, d) = assembly();
        let cfg = Config::default();
        let roles = [
            RigBone {
                hash: 0x0f97b21b,
                role: BoneRole::Scalp,
            },
            RigBone {
                hash: 123,
                role: BoneRole::Other,
            },
        ];
        let profile = |g, d| {
            classify_components(
                g,
                d,
                ProfileEvidence {
                    trusted_casp_hair: true,
                    exact_rig_binding: true,
                    exact_scalp_bind_space: true,
                    rig_bones: &roles,
                    regions: RegionEvidence::VerifiedHairOnly,
                    authored_style: AuthorStyle::Unspecified,
                },
                cfg,
            )
        };
        // Check both phases. The public result has already reconnected UV
        // seams and cannot substitute for the original island evidence.
        let finished=crate::profile::generate_profile(&g,&d,ProfileEvidence{
            trusted_casp_hair:true, exact_rig_binding:true, exact_scalp_bind_space:true,
            rig_bones:&roles,regions:RegionEvidence::VerifiedHairOnly,
            authored_style:AuthorStyle::Unspecified,
        },cfg);
        assert!(finished.anchors[..52].iter().all(|&v|v==1));
        for start in [52,62] {
            assert_eq!(finished.anchors[start..start+2],[1,1]);
            assert!(finished.mobility[start+2..start+10].iter().all(|&x|x>0.));
        }
        let mut p = profile(&g, &d);
        let ties = detect_ties(&g, &d, &p, cfg);
        assert_eq!(ties.len(), 2);
        for (i, t) in ties.iter().enumerate() {
            assert_eq!(t.component, i + 3);
            assert_eq!(t.anchors, vec![(52 + 10 * i) as u32, (53 + 10 * i) as u32]);
            assert_eq!(t.band_components, [0]);
            assert_eq!(t.proximal_components, [1, 2]);
            assert_eq!(t.distal.len(), 8);
        }
        assert!(detect_ties(&g, &vec![0.1; d.len()], &p, cfg).is_empty());
        p.components[0].protected_or_ambiguous = true;
        assert!(detect_ties(&g, &d, &p, cfg).is_empty());
        p.components[0].protected_or_ambiguous = false;
        for v in [52, 53] {
            g.positions[v][0] += 1.0e-5;
        }
        assert!(detect_ties(&g, &d, &p, cfg).is_empty());
        let (mut g, d) = assembly();
        for v in [52, 53] {
            g.skin[v].palette_indices[0] = 1;
        }
        assert!(detect_ties(&g, &d, &p, cfg).is_empty());
    }

    /// Stream a local static neutral-head matrix. No original asset bytes
    /// leave the process. This makes no active-instance claim.
    #[test]
    #[ignore = "requires local EA rig, head and length-prefixed test meshes"]
    fn static_qa() {
        use std::io::Read;
        let mut stream = std::io::stdin().lock();
        let mut read = || {
            let mut bytes = [0u8; 4];
            stream.read_exact(&mut bytes).unwrap();
            let n = u32::from_le_bytes(bytes) as usize;
            assert!((1..=128 * 1024 * 1024).contains(&n));
            let mut raw = vec![0; n];
            stream.read_exact(&mut raw).unwrap();
            raw
        };
        let rig = decode_rig(&read()).unwrap();
        let cfg = Config::default();
        let head = decode_geom_resource(&read(), &cfg).unwrap();
        let mut observed = Vec::new();
        for label in std::env::var("THP_TIE_MATRIX").unwrap().split(',') {
            let mesh = decode_geom_resource(&read(), &cfg).unwrap();
            rig.bind_palette(&mesh).unwrap();
            let d =
                scalp_distances(&mesh.positions, &head.positions, &head.triangles, true).unwrap();
            let p = classify_components(
                &mesh,
                &d,
                ProfileEvidence {
                    trusted_casp_hair: true,
                    exact_rig_binding: true,
                    exact_scalp_bind_space: true,
                    rig_bones: rig.roles(),
                    regions: RegionEvidence::VerifiedHairOnly,
                    authored_style: AuthorStyle::Unspecified,
                },
                cfg,
            );
            let ties = detect_ties(&mesh, &d, &p, cfg);
            println!(
                "fixture {label} locks {} bands {:?} anchors {} distal {}",
                ties.len(),
                ties.iter()
                    .map(|t| &t.band_components)
                    .collect::<BTreeSet<_>>(),
                ties.iter().map(|t| t.anchors.len()).sum::<usize>(),
                ties.iter().map(|t| t.distal.len()).sum::<usize>()
            );
            for t in &ties {
                assert!(t.anchors.iter().all(|v| !t.distal.contains(v)));
                assert_eq!(
                    t.anchors.len() + t.distal.len(),
                    p.components[t.component].vertex_indices.len()
                );
            }
            observed.push((label.to_owned(), ties.len()));
        }
        for (label, count) in observed {
            if label.starts_with('+') {
                assert!(count > 0, "missed expected tie: {label}");
            }
            if label.starts_with('-') {
                assert_eq!(count, 0, "unexpected tie: {label}");
            }
        }
    }
}
