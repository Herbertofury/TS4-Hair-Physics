//! Reconnect UV cuts in the guide graph only. A single common point,
//! unrelated overlapping sheets, different weights, and non-manifold
//! junctions are not sufficient evidence of surface continuity.
use crate::{
    classifier::{self, Config, Reason, Vertex},
    guide_builder::{self, GuideBuildError, GuideLayout, GuideLimits},
    profile::{ComponentProfile, DecodedGeometry, GeneratedProfile, ProfileStatus, ProfileStyle},
};
use std::collections::{BTreeMap, BTreeSet};

type Key = ([u32; 3], [(u32, u32); 4]);
fn key(g: &DecodedGeometry, i: usize) -> Option<Key> {
    let skin = g.skin.get(i)?;
    let mut weights = [(0, 0); 4];
    let mut sum = 0.;
    for ((&bone, &amount), slot) in skin
        .palette_indices
        .iter()
        .zip(&skin.weights)
        .zip(&mut weights)
    {
        if amount == 0. {
            continue;
        }
        if !(0.0..=1.).contains(&amount) {
            return None;
        }
        *slot = (*g.palette_hashes.get(bone as usize)?, amount.to_bits());
        sum += amount;
    }
    if !(0.98..=1.02).contains(&sum) {
        return None;
    }
    weights.sort_unstable();
    Some((
        g.positions[i].map(|x| if x == 0. { 0 } else { x.to_bits() }),
        weights,
    ))
}
fn find(a: &mut [usize], mut i: usize) -> usize {
    while a[i] != i {
        a[i] = a[a[i]];
        i = a[i];
    }
    i
}
fn join(a: &mut [usize], i: usize, j: usize) {
    let i = find(a, i);
    let j = find(a, j);
    a[i.max(j)] = i.min(j);
}
fn equivalence(g: &DecodedGeometry, owner: &[usize], p: &GeneratedProfile) -> Option<Vec<usize>> {
    let n = g.positions.len();
    let mut ids = Vec::with_capacity(n);
    let mut unique = BTreeMap::new();
    for (i, &part) in owner.iter().enumerate() {
        let label = if p.components.get(part)?.protected_or_ambiguous {
            i
        } else if let Some(k) = key(g, i) {
            *unique.entry(k).or_insert(i)
        } else {
            i
        };
        ids.push(label);
    }
    if ids.iter().enumerate().all(|(i, &k)| i == k) {
        return None;
    }
    let mut groups: Vec<_> = (0..n).collect();
    let mut edges = BTreeMap::new();
    for &[a, b, c] in &g.triangles {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            let (i, j) = (a as usize, b as usize);
            let (x, y) = (*ids.get(i)?, *ids.get(j)?);
            if x == y {
                continue;
            }
            let (count, first, next) =
                edges
                    .entry((x.min(y), x.max(y)))
                    .or_insert((0u32, (i, j), (i, j)));
            *count += 1;
            if *count == 2 {
                *next = (i, j);
            }
            let _ = first;
        }
    }
    for (count, (a, b), (c, d)) in edges.into_values() {
        if count != 2
            || ids[a] != ids[d]
            || ids[b] != ids[c]
            || (a == d && b == c)
            || owner[a] != owner[b]
            || owner[c] != owner[d]
        {
            continue;
        }
        join(&mut groups, a, d);
        join(&mut groups, b, c);
    }
    collar(g, &ids, &mut groups);
    for i in 0..n {
        groups[i] = find(&mut groups, i);
    }
    groups
        .iter()
        .enumerate()
        .any(|(i, &k)| i != k)
        .then_some(groups)
}

// Some braided meshes close a narrow tip with a separately triangulated
// collar. Require an entire common non-collinear cross-section and no
// substantial axial overlap. Never join two stacked cards by proximity.
fn collar(g: &DecodedGeometry, keys: &[usize], groups: &mut [usize]) {
    let n = keys.len();
    let mut island = groups.to_vec();
    for &[i, j, k] in &g.triangles {
        join(&mut island, i as usize, j as usize);
        join(&mut island, j as usize, k as usize);
    }
    let mut spans = vec![(f32::INFINITY, f32::NEG_INFINITY); n];
    let mut crossing = BTreeMap::<usize, Vec<(usize, usize)>>::new();
    for (i, &key) in keys.iter().enumerate() {
        let part = find(&mut island, i);
        let s = &mut spans[part];
        s.0 = s.0.min(g.positions[i][1]);
        s.1 = s.1.max(g.positions[i][1]);
        let entries = crossing.entry(key).or_default();
        if entries.len() < 16 {
            entries.push((part, i));
        }
    }
    let mut shared = BTreeMap::<(usize, usize), Vec<Vec<(usize, usize)>>>::new();
    for samples in crossing.into_values() {
        if !(2..16).contains(&samples.len()) {
            continue;
        }
        let a = samples[0].0;
        let Some(&(b, _)) = samples.iter().find(|&&(i, _)| i != a) else {
            continue;
        };
        if samples.iter().any(|&(i, _)| i != a && i != b) {
            continue;
        }
        shared
            .entry((a.min(b), a.max(b)))
            .or_default()
            .push(samples);
    }
    for ((a, b), hits) in shared {
        if hits.len() < 3 {
            continue;
        }
        let l = spans[a];
        let r = spans[b];
        let short = (l.1 - l.0).min(r.1 - r.0);
        if short <= 0.0 || l.1.min(r.1) - l.0.max(r.0) > short * 0.08 {
            continue;
        }
        let pos = |k: usize| {
            let [x, y, z] = g.positions[hits[k][0].1];
            crate::solver::Vec3::new(x, y, z)
        };
        let base = pos(0);
        let edge = pos(1) - base;
        if !(2..hits.len()).any(|k| edge.cross(pos(k) - base).length() > short * short * 1e-5) {
            continue;
        }
        for samples in hits {
            for &(_, v) in &samples[1..] {
                join(groups, samples[0].1, v);
            }
        }
    }
}

fn style_for(
    vertices: &[usize],
    g: &DecodedGeometry,
    groups: &[usize],
    p: &GeneratedProfile,
    distances: &[f32],
    cfg: Config,
) -> ProfileStyle {
    let mut parts = BTreeSet::new();
    let mut dist = Vec::new();

    for &i in vertices {
        if p.anchors[i] != 0 {
            continue;
        }
        parts.insert(groups[i]);
        dist.push(distances[i]);
    }
    for style in [
        ProfileStyle::CoherentPonytail,
        ProfileStyle::CoherentBraid,
        ProfileStyle::AlphaCard,
        ProfileStyle::Curled,
    ] {
        if parts.iter().any(|&i| p.components[i].style == style) {
            return style;
        }
    }
    if dist.is_empty() {
        return ProfileStyle::ShortAnchored;
    }
    let q = (dist.len() - 1) * 95 / 100;
    let extent = *dist.select_nth_unstable_by(q, f32::total_cmp).1;
    if extent < cfg.full_mobility_distance {
        return if extent <= cfg.root_proximity + cfg.minimum_geodesic_length {
            ProfileStyle::ShortAnchored
        } else {
            ProfileStyle::Loose
        };
    }
    // Repeated short connected strips that taper into a single narrow
    // envelope bend as one bundle. Compare all distances to the physical
    // length, not a particular tessellation, part name, or CASP identifier.
    if parts.len() >= 12 && extent >= cfg.full_mobility_distance {
        let mut y0 = f32::INFINITY;
        let mut y1 = f32::NEG_INFINITY;
        for &i in vertices {
            y0 = y0.min(g.positions[i][1]);
            y1 = y1.max(g.positions[i][1]);
        }
        let height = y1 - y0;
        if height >= 3. * cfg.full_mobility_distance {
            let mut distal = BTreeSet::new();
            let mut bins = [([f32::INFINITY; 2], [f32::NEG_INFINITY; 2], 0usize); 6];
            for &i in vertices {
                let [x, y, z] = g.positions[i];
                let f = (y - y0) / height;
                if f >= 0.5 {
                    continue;
                }
                distal.insert(groups[i]);
                let (lo, hi, n) = &mut bins[(f * 12.) as usize];
                for (axis, v) in [x, z].into_iter().enumerate() {
                    lo[axis] = lo[axis].min(v);
                    hi[axis] = hi[axis].max(v);
                }
                *n += 1;
            }
            let compact = distal
                .iter()
                .filter(|&&c| {
                    let mut lo = f32::INFINITY;
                    let mut hi = f32::NEG_INFINITY;
                    for &v in &p.components[c].vertex_indices {
                        let y = g.positions[v as usize][1];
                        lo = lo.min(y);
                        hi = hi.max(y);
                    }
                    hi - lo < 0.2 * height
                })
                .count();
            let width = bins.map(|(lo, hi, n)| {
                if n >= 3 {
                    (hi[0] - lo[0]).hypot(hi[1] - lo[1]) / height
                } else {
                    f32::INFINITY
                }
            });
            let taper = width.windows(2).filter(|w| w[0] <= w[1] * 1.05).count();
            if distal.len() >= 12
                && compact * 3 >= distal.len() * 2
                && taper >= 4
                && width.iter().all(|&w| w < 0.34)
                && width[0] < 0.8 * width[5]
            {
                return ProfileStyle::CoherentBraid;
            }
        }
    }
    ProfileStyle::LongDrape
}

/// Rebuild guide connectivity with matched edge pairs. Preserve original
/// vertex and face indices in the result. No source buffer is rewritten.
pub(crate) fn connect(
    g: &DecodedGeometry,
    p: &mut GeneratedProfile,
    distances: &[f32],
    cfg: Config,
) {
    let n = g.positions.len();
    if n == 0
        || n > cfg.maximum_vertices
        || p.components.is_empty()
        || p.components
            .iter()
            .any(|c| c.protected_or_ambiguous || c.style == ProfileStyle::AlphaCard)
    {
        return;
    }
    let mut owner = vec![usize::MAX; n];
    for (i, c) in p.components.iter().enumerate() {
        for &v in &c.vertex_indices {
            owner[v as usize] = i;
        }
    }
    let Some(ids) = equivalence(g, &owner, p) else {
        return;
    };
    let mut pinned = p.anchors.clone();
    for (i, &j) in ids.iter().enumerate() {
        pinned[j] |= p.anchors[i];
    }
    for (i, &j) in ids.iter().enumerate() {
        pinned[i] = pinned[j];
    }
    let graph: Vec<_> = g
        .triangles
        .iter()
        .map(|t| t.map(|v| ids[v as usize] as u32))
        .collect();
    let points: Vec<_> = g
        .positions
        .iter()
        .enumerate()
        .map(|(i, &[x, y, z])| Vertex {
            x,
            y,
            z,
            rigid: false,
            scalp_distance: if pinned[i] != 0 { 0. } else { f32::MAX },
        })
        .collect();
    let result = classifier::classify(&points, &graph, true, cfg);
    if !result.has_mobile() {
        return;
    }
    let mut islands: Vec<_> = (0..n).collect();
    for &[a, b, c] in &graph {
        let (a, b, c) = (a as usize, b as usize, c as usize);
        if a == b || b == c || c == a {
            continue;
        }
        join(&mut islands, a, b);
        join(&mut islands, a, c);
    }
    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, &k) in ids.iter().enumerate() {
        members.entry(find(&mut islands, k)).or_default().push(i);
    }

    // Split the mobile graph at every actual pin. This keeps bangs
    // independent even if they join a tied tail through the same scalp.
    let mut branches = ids.clone();
    for &[a, b, c] in &graph {
        for (i, j) in [(a, b), (b, c), (a, c)] {
            let (i, j) = (i as usize, j as usize);
            if result.weights[i] > 0. && result.weights[j] > 0. {
                join(&mut branches, i, j);
            }
        }
    }
    let mut tail = vec![false; n];
    for (i, &id) in ids.iter().enumerate() {
        if p.components[owner[i]].style == ProfileStyle::CoherentPonytail && p.mobility[i] > 0. {
            tail[find(&mut branches, id)] = true;
        }
    }
    let mut merged = Vec::with_capacity(members.len());
    let mut mobility = vec![0.; n];
    let mut anchors = vec![0u8; n];
    let mut reasons = vec![Reason::InvalidInput; n];
    let mut any_mobile = false;
    for group in members.values() {
        let style = style_for(group, g, &owner, p, distances, cfg);
        let mut roots = Vec::new();
        let mut mobile = 0;
        for &v in group {
            let k = ids[v];
            anchors[v] = pinned[k];
            if anchors[v] != 0 {
                roots.push(v as u32);
            }
            let mut m = result.weights[k];
            if style == ProfileStyle::ShortAnchored {
                let d = ((distances[k] - cfg.root_proximity) / cfg.full_mobility_distance)
                    .clamp(0., 1.);
                m *= 0.15 + 0.85 * d * d * (3. - 2. * d);
            }
            if m > 0. {
                mobile += 1;
                any_mobile = true;
            }
            mobility[v] = m;
            reasons[v] = if m > 0. && tail[find(&mut branches, k)] {
                Reason::TiedMobile
            } else if pinned[k] != 0 && p.classification_reasons[v] != Reason::ScalpRoot {
                Reason::RigidAnchor
            } else {
                result.reasons[k]
            };
        }
        merged.push(ComponentProfile {
            vertex_indices: group.iter().map(|&i| i as u32).collect(),
            anchor_indices: roots,
            style,
            parameters: style.parameters(),
            mobile_vertices: mobile,
            protected_or_ambiguous: false,
        });
    }
    if !any_mobile {
        return;
    }
    let status = if merged.iter().any(|g| g.mobile_vertices == 0) {
        ProfileStatus::Partial
    } else {
        ProfileStatus::Candidate
    };
    p.components = merged;
    p.anchors = anchors;
    p.mobility = mobility;
    p.classification_reasons = reasons;
    p.status = status;
}
/// Binding work happens only on a cache miss. Every render vertex receives
/// its own source attributes but all copies of a seam share one displacement.
pub fn bindings(
    g: &DecodedGeometry,
    p: &GeneratedProfile,
    limits: GuideLimits,
) -> Result<GuideLayout, GuideBuildError> {
    let n = g.positions.len();
    if p.anchors.len() != n
        || p.mobility.len() != n
        || g.skin.len() != n
        || p.components
            .iter()
            .any(|c| c.protected_or_ambiguous || c.style == ProfileStyle::AlphaCard)
    {
        return guide_builder::build_guides(g, p, limits);
    }
    let mut owner = vec![usize::MAX; n];
    for (i, c) in p.components.iter().enumerate() {
        for &v in &c.vertex_indices {
            *owner.get_mut(v as usize).ok_or(GuideBuildError::Invalid)? = i;
        }
    }
    let Some(ids) = equivalence(g, &owner, p) else {
        return guide_builder::build_guides(g, p, limits);
    };
    let mut q = p.clone();
    for (i, &j) in ids.iter().enumerate() {
        if i == j {
            continue;
        }
        if owner[i] != owner[j] || p.anchors[i] != p.anchors[j] || p.mobility[i] != p.mobility[j] {
            return Err(GuideBuildError::Unqualified);
        }
        q.mobility[i] = 0.;
        q.anchors[i] = 0;
    }
    for c in &mut q.components {
        c.anchor_indices.retain(|&v| q.anchors[v as usize] != 0);
        c.mobile_vertices = c
            .vertex_indices
            .iter()
            .filter(|&&v| q.mobility[v as usize] > 0.)
            .count();
    }
    let mut tmp = g.clone();
    for t in &mut tmp.triangles {
        *t = t.map(|v| ids[v as usize] as u32);
    }
    let mut layout = guide_builder::build_guides(&tmp, &q, limits)?;
    for (chain, style) in layout.chains.iter().zip(&mut layout.chain_styles) {
        // A fringe on the scalp can share the same piece as the tied bundle.
        // Only free vertices connected to a verified tied lock can swing.
        if *style == ProfileStyle::CoherentPonytail
            && !chain
                .iter()
                .skip(1)
                .all(|&i| p.classification_reasons[i as usize] == Reason::TiedMobile)
        {
            let reach = chain
                .iter()
                .map(|&i| g.positions[i as usize])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v[1]), hi.max(v[1]))
                });
            *style = if reach.1 - reach.0 < limits.max_lateral {
                ProfileStyle::ShortAnchored
            } else {
                ProfileStyle::Loose
            };
        }
    }
    for (i, &j) in ids.iter().enumerate() {
        if i == j {
            continue;
        }
        layout.vertex_bindings[i] = layout.vertex_bindings[j];
        if p.mobility[i] > 0. {
            if layout.vertex_bindings[j].rigid {
                layout.native_mobile_fallback += 1;
            } else {
                layout.covered_mobile += 1;
            }
        }
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{
        generate_profile, AuthorStyle, BoneRole, ProfileEvidence, Region, RegionEvidence, RigBone,
        SkinWeights, WeightEncoding,
    };

    fn fixture() -> DecodedGeometry {
        let mut positions = vec![];
        for z in [0., -0.06, -0.06, -0.18] {
            positions.extend([[0., 0., z], [0.012, 0., z]]);
        }
        DecodedGeometry {
            version: 15,
            shader_hash: 0,
            merge_group: 0,
            sort_order: 0,
            positions,
            triangles: vec![[0, 1, 2], [1, 3, 2], [4, 5, 6], [5, 7, 6]],
            skin: vec![
                SkinWeights {
                    palette_indices: [0; 4],
                    weights: [1., 0., 0., 0.]
                };
                8
            ],
            palette_hashes: vec![1, 2],
            weight_encoding: Some(WeightEncoding::NormalizedU8),
        }
    }
    fn make(g: &DecodedGeometry, regions: RegionEvidence<'_>) -> GeneratedProfile {
        let roles = [
            RigBone {
                hash: 1,
                role: BoneRole::Scalp,
            },
            RigBone {
                hash: 2,
                role: BoneRole::Other,
            },
        ];
        let d = [0., 0., 0.06, 0.06, 0.06, 0.06, 0.18, 0.18];
        generate_profile(
            g,
            &d,
            ProfileEvidence {
                trusted_casp_hair: true,
                exact_rig_binding: true,
                exact_scalp_bind_space: true,
                rig_bones: &roles,
                regions,
                authored_style: AuthorStyle::Unspecified,
            },
            Config::default(),
        )
    }
    #[test]
    fn matched_edge_has_one_displacement_across_uv_cut() {
        let g = fixture();
        let p = make(&g, RegionEvidence::VerifiedHairOnly);
        assert_eq!(p.components.len(), 1);
        assert_eq!(p.components[0].style, ProfileStyle::LongDrape);
        let l = bindings(
            &g,
            &p,
            guide_builder::derived_limits(&g, ProfileStyle::LongDrape).unwrap(),
        )
        .unwrap();
        assert_eq!((l.covered_mobile, l.native_mobile_fallback), (6, 0));
        assert_eq!(l.vertex_bindings[2], l.vertex_bindings[4]);
        assert_eq!(l.vertex_bindings[3], l.vertex_bindings[5]);
        assert_eq!(g, fixture());
    }
    #[test]
    fn point_contact_and_different_influences_do_not_bridge() {
        let mut g = fixture();
        g.positions[4][0] += 1e-6;
        assert_eq!(
            &make(&g, RegionEvidence::VerifiedHairOnly).mobility[4..],
            &[0.; 4]
        );
        let mut g = fixture();
        g.skin[4].palette_indices[0] = 1;
        assert_eq!(
            &make(&g, RegionEvidence::VerifiedHairOnly).mobility[4..],
            &[0.; 4]
        );
        let mut regions = [Region::VerifiedHair; 8];
        regions[4] = Region::Ambiguous;
        assert_eq!(
            &make(&fixture(), RegionEvidence::PerVertex(&regions)).mobility[4..],
            &[0.; 4]
        );
    }
    #[test]
    fn opposed_complete_duplicates_cannot_be_misread_as_a_tie() {
        let mut g = fixture();
        g.triangles[2].swap(0, 1);
        let p = make(&g, RegionEvidence::VerifiedHairOnly);
        assert_eq!(&p.mobility[4..], &[0.; 4]);
        assert!(!p
            .components
            .iter()
            .any(|c| c.style == ProfileStyle::CoherentPonytail));
    }
}
