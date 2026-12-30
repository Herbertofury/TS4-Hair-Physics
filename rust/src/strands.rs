//! Procedural follower curves on qualified hair surfaces, prepared off-thread.
//! Each line segment is contained in one source triangle. The plan samples
//! post-skin or already solved geometry and adds no solver, draw or package
//! mutation. A renderer must independently qualify material, depth and passes.
use crate::{
    guide_builder::GuideLayout,
    material::{MaterialEvidence, MaterialRole},
    profile::ProfileStyle,
    runtime::{CompletedFrame, HairIdentity},
    solver::Vec3,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

type Triangle = [u32; 3];
type Weights = [f64; 3];
type Uv = [f32; 2];
const EPS: f64 = 1e-10;
const MAX_POINTS: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrandKey {
    pub hair: HairIdentity,
    pub topology_generation: u64,
    /// Includes resolved swatch, UV, mask, threshold and sampling policy.
    pub material_revision: u64,
}

/// One entry per source triangle. A chart is a verified continuous island,
/// not a value inferred from material names or similar vertex positions.
#[derive(Clone, Copy, Debug)]
pub struct Chart {
    pub island: u64,
    pub uv: Option<[Uv; 3]>,
}

#[derive(Clone, Copy)]
pub enum Coverage<'a> {
    Unverified,
    VerifiedOpaque,
    /// Conservative row-major coverage in final normalized UV space. A 1
    /// certifies the entire cell as visible hair after filtering and alpha
    /// testing. 0 means transparent or uncertain. Raw texture alpha is not proof.
    VerifiedMask {
        width: usize,
        height: usize,
        cells: &'a [u8],
    },
}

pub struct StrandSource<'a> {
    pub key: StrandKey,
    pub vertices: &'a [Vec3],
    pub triangles: &'a [Triangle],
    pub guides: &'a GuideLayout,
    pub anchors: &'a [u8],
    pub charts: &'a [Chart],
    pub material: MaterialEvidence,
    pub coverage: Coverage<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrandError {
    Unverified,
    Shape,
    Topology,
    Capacity,
    NoCompletePath,
    Stale,
    RootMoved,
    InvalidPose,
}

/// Scope this key by the parent StrandKey. A single-vertex fan repeats
/// its apex in both slots. Stable across seed changes and face enumeration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttachmentKey {
    pub guide: usize,
    pub island: u64,
    pub root: [u32; 2],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strand {
    pub attachment: AttachmentKey,
    pub ordinal: usize,
    pub points: Range<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub triangle: Triangle,
    pub weights: Weights,
}
impl SurfacePoint {
    fn at(self, vertices: &[Vec3]) -> Vec3 {
        let [a, b, c] = self.triangle.map(|i| vertices[i as usize]);
        let [u, v, w] = self.weights;
        let blend = |x: f32, y: f32, z: f32| (x as f64 * u + y as f64 * v + z as f64 * w) as f32;
        Vec3::new(
            blend(a.x, b.x, c.x),
            blend(a.y, b.y, c.y),
            blend(a.z, b.z, c.z),
        )
    }
}

#[derive(Debug)]
pub struct StrandPlan {
    key: StrandKey,
    count: usize,
    roots: Vec<u32>,
    points: Vec<SurfacePoint>,
    strands: Vec<Strand>,
    rejected: usize,
    duplicate_faces: usize,
}

fn valid(p: Vec3) -> bool {
    p.finite() && p.x.abs().max(p.y.abs()).max(p.z.abs()) <= 1e6
}
fn edge(t: Triangle, k: usize) -> [u32; 2] {
    let a = t[(k + 1) % 3];
    let b = t[(k + 2) % 3];
    [a.min(b), a.max(b)]
}
fn corner(t: Triangle, v: u32) -> usize {
    if t[0] == v {
        0
    } else if t[1] == v {
        1
    } else {
        2
    }
}
fn uv(u: [Uv; 3], w: Weights) -> [f64; 2] {
    std::array::from_fn(|i| (0..3).map(|j| u[j][i] as f64 * w[j]).sum())
}
fn cross(a: Uv, b: Uv, c: Uv) -> f64 {
    (b[0] as f64 - a[0] as f64) * (c[1] as f64 - a[1] as f64)
        - (b[1] as f64 - a[1] as f64) * (c[0] as f64 - a[0] as f64)
}

// Clip one segment to each touched row. Include both cells at an exact
// boundary. Checking endpoint texels alone would bridge holes.
fn visible(
    coverage: Coverage<'_>,
    chart: Chart,
    a: Weights,
    b: Weights,
    budget: &mut usize,
) -> Result<bool, StrandError> {
    let Coverage::VerifiedMask {
        width,
        height,
        cells,
    } = coverage
    else {
        return Ok(matches!(coverage, Coverage::VerifiedOpaque));
    };
    let Some(coords) = chart.uv else {
        return Ok(false);
    };
    let [ax, ay] = uv(coords, a);
    let [bx, by] = uv(coords, b);
    let (x, y, xx, yy) = (
        ax * width as f64,
        ay * height as f64,
        bx * width as f64,
        by * height as f64,
    );
    let range = |a: f64, b: f64, n: usize| {
        ((a.min(b) - EPS).floor() as usize).min(n - 1)
            ..=((a.max(b) + EPS).floor() as usize).min(n - 1)
    };
    for j in range(y, yy, height) {
        let (lo, hi) = if (yy - y).abs() <= EPS {
            (0., 1.)
        } else {
            let u = (j as f64 - EPS - y) / (yy - y);
            let v = (j as f64 + 1. + EPS - y) / (yy - y);
            (u.min(v).clamp(0., 1.), u.max(v).clamp(0., 1.))
        };
        for i in range(x + (xx - x) * lo, x + (xx - x) * hi, width) {
            *budget = budget.checked_sub(1).ok_or(StrandError::Capacity)?;
            if cells[j * width + i] != 1 {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug)]
struct Station {
    guide: usize,
    t: f64,
}
#[derive(Clone, Copy)]
struct Face {
    guide: usize,
    t: Weights,
    gradient: Weights,
}
type Edges = BTreeMap<[u32; 2], Vec<usize>>;

// Solve the triangle metric for the gradient of normalized longitudinal
// guide distance. Barycentric derivatives follow the actual bent surface.
fn field(t: Weights, p: [Vec3; 3]) -> Option<Weights> {
    let a = p[1] - p[0];
    let b = p[2] - p[0];
    let dot = |x: Vec3, y: Vec3| {
        x.x as f64 * y.x as f64 + x.y as f64 * y.y as f64 + x.z as f64 * y.z as f64
    };
    let (aa, ab, bb) = (dot(a, a), dot(a, b), dot(b, b));
    let det = aa * bb - ab * ab;
    if det <= aa * bb * 1e-12 {
        return None;
    }
    let u = (bb * (t[1] - t[0]) - ab * (t[2] - t[0])) / det;
    let v = (aa * (t[2] - t[0]) - ab * (t[1] - t[0])) / det;
    let g = [-u - v, u, v];
    let scale = g.iter().map(|x| x.abs()).fold(0., f64::max);
    (scale > 0.).then(|| g.map(|x| x / scale))
}
fn fraction(seed: &mut u64, i: usize, n: usize) -> f64 {
    // Stratified seeds keep adjacent roots distinct and off triangle corners.
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (i as f64 + 0.1 + 0.8 * ((*seed >> 32) as f64 / 4294967296.)) / n as f64
}

fn stations(src: &StrandSource<'_>) -> Result<Vec<Option<Station>>, StrandError> {
    let guides = src.guides;
    let mut sampled = vec![Vec3::ZERO; guides.chains.iter().map(Vec::len).sum()];
    if !guides.sample_native(src.vertices, &mut sampled) {
        return Err(StrandError::Topology);
    }
    let mut nodes = Vec::with_capacity(sampled.len());
    for (guide, chain) in guides.chains.iter().enumerate() {
        if src.anchors[chain[0] as usize] != 1 {
            return Err(StrandError::Topology);
        }
        if guides.chain_styles[guide] == ProfileStyle::AlphaCard
            && !matches!(src.coverage, Coverage::VerifiedMask { .. })
        {
            return Err(StrandError::Unverified);
        }
        let start = nodes.len();
        let mut length = 0.;
        nodes.push(Station { guide, t: 0. });
        for pair in chain.windows(2) {
            let d = (src.vertices[pair[1] as usize] - src.vertices[pair[0] as usize]).length();
            if !d.is_finite() || d <= 1e-7 {
                return Err(StrandError::Topology);
            }
            length += d as f64;
            nodes.push(Station { guide, t: length });
        }
        for station in &mut nodes[start..] {
            station.t /= length;
        }
    }
    let mut result = Vec::with_capacity(src.vertices.len());
    for (b, &pin) in guides.vertex_bindings.iter().zip(src.anchors) {
        if pin > 1
            || !(0.0..=1.).contains(&b.mobility)
            || !(0.0..=1.).contains(&b.blend)
            || pin == 1 && (!b.rigid || b.mobility != 0.)
        {
            return Err(StrandError::Topology);
        }
        if b.rigid || b.mobility == 0. {
            result.push(None);
            continue;
        }
        let a = nodes.get(b.guide_a).ok_or(StrandError::Topology)?;
        let c = nodes.get(b.guide_b).ok_or(StrandError::Topology)?;
        if a.guide != c.guide || b.guide_a.abs_diff(b.guide_b) > 1 {
            return Err(StrandError::Topology);
        }
        let t = a.t + (c.t - a.t) * b.blend as f64;
        result.push(Some(Station { guide: a.guide, t }));
    }
    Ok(result)
}
fn face(src: &StrandSource<'_>, s: &[Option<Station>], i: usize) -> Option<Face> {
    let tri = src.triangles[i];
    let chart = src.charts[i];
    if chart.island == 0 {
        return None;
    }
    if let Some(coords) = chart.uv {
        if coords.iter().flatten().any(|&x| {
            !x.is_finite()
                || matches!(src.coverage, Coverage::VerifiedMask { .. }) && !(0.0..=1.).contains(&x)
        }) || cross(coords[0], coords[1], coords[2]).abs() <= 1e-15
        {
            return None;
        }
    } else if matches!(src.coverage, Coverage::VerifiedMask { .. }) {
        return None;
    }
    let mut t = [0.; 3];
    let mut guide = None;
    for (k, &v) in tri.iter().enumerate() {
        if src.anchors[v as usize] == 1 {
            continue;
        }
        let station = s[v as usize]?;
        if station.t <= 0. || guide.is_some_and(|g| g != station.guide) {
            return None;
        }
        t[k] = station.t;
        guide = Some(station.guide);
    }
    Some(Face {
        guide: guide?,
        t,
        gradient: field(t, tri.map(|v| src.vertices[v as usize]))?,
    })
}

fn continuous(src: &StrandSource<'_>, i: usize, j: usize, e: [u32; 2]) -> bool {
    let a = src.charts[i];
    let b = src.charts[j];
    if a.island != b.island {
        return false;
    }
    match (a.uv, b.uv) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            let [p, q] = e.map(|v| corner(src.triangles[i], v));
            let [r, s] = e.map(|v| corner(src.triangles[j], v));
            x[p] == y[r]
                && x[q] == y[s]
                && cross(x[p], x[q], x[3 - p - q]) * cross(y[r], y[s], y[3 - r - s]) < 0.
        }
        _ => false,
    }
}

fn normalize(mut w: Weights) -> Option<Weights> {
    if w.iter()
        .any(|&x| !x.is_finite() || x < -EPS || x > 1. + EPS)
    {
        return None;
    }
    for x in &mut w {
        *x = x.clamp(0., 1.)
    }
    let sum = w.iter().sum::<f64>();
    ((sum - 1.).abs() < 1e-8).then(|| w.map(|x| x / sum))
}
#[allow(clippy::too_many_arguments)]
fn trace(
    src: &StrandSource<'_>,
    faces: &[Option<Face>],
    edges: &Edges,
    mut i: usize,
    mut w: Weights,
    first: Option<Weights>,
    points: &mut Vec<SurfacePoint>,
    budget: &mut usize,
) -> Result<bool, StrandError> {
    let mut fan = first;
    let mut t = 0.;
    for _ in 0..faces.len() {
        *budget = budget.checked_sub(1).ok_or(StrandError::Capacity)?;
        let Some(f) = faces[i] else { return Ok(false) };
        let tri = src.triangles[i];
        // A tapered lock can terminate at its single authored guide tip.
        // The gradient on its last face need not meet that vertex. Fan
        // inward only from the opposite edge of this very same triangle.
        let tip = src.guides.chains[f.guide].last().copied();
        let apex = (0..3).find(|&k| {
            Some(tri[k]) == tip
                && w[k] == 0.
                && f.t[k] == 1.
                && f.t[(k + 1) % 3] < 1. - EPS
                && f.t[(k + 2) % 3] < 1. - EPS
                && edges[&edge(tri, (k + 1) % 3)].len() == 1
                && edges[&edge(tri, (k + 2) % 3)].len() == 1
        });
        let mut next = if let Some(exit) = fan.take() {
            exit
        } else if let Some(k) = apex {
            let mut exit = [0.; 3];
            exit[k] = 1.;
            exit
        } else {
            let mut scale = f64::INFINITY;
            for (&x, &d) in w.iter().zip(&f.gradient) {
                if d < -EPS {
                    scale = scale.min(-x / d);
                }
            }
            if !scale.is_finite() || scale <= EPS {
                return Ok(false);
            }
            std::array::from_fn(|k| w[k] + scale * f.gradient[k])
        };
        for x in &mut next {
            if x.abs() < EPS {
                *x = 0.
            }
        }
        let Some(next) = normalize(next) else {
            return Ok(false);
        };
        // An edge adjoining a duplicated triangle has both copies plus
        // this face in its incidence list. Even a tip must not use it.
        if (0..3).any(|k| next[k] == 0. && edges[&edge(tri, k)].len() > 2) {
            return Ok(false);
        }
        let end = (0..3).map(|k| f.t[k] * next[k]).sum::<f64>();
        if end <= t + EPS || !visible(src.coverage, src.charts[i], w, next, budget)? {
            return Ok(false);
        }
        if points.len() > MAX_POINTS - 3 {
            return Err(StrandError::Capacity);
        }
        if t == 0. {
            points.push(SurfacePoint {
                triangle: tri,
                weights: w,
            });
        }
        points.push(SurfacePoint {
            triangle: tri,
            weights: std::array::from_fn(|k| (w[k] + next[k]) * 0.5),
        });
        points.push(SurfacePoint {
            triangle: tri,
            weights: next,
        });
        if end >= 1. - EPS {
            return Ok(true);
        }
        // An interior vertex could lead to several unrelated faces. Never guess.
        if next.iter().filter(|&&x| x == 0.).count() != 1 {
            return Ok(false);
        }
        let k = next.iter().position(|&x| x == 0.).unwrap();
        let e = edge(tri, k);
        let adjacent = &edges[&e];
        if adjacent.len() != 2 {
            return Ok(false);
        }
        let j = if adjacent[0] == i {
            adjacent[1]
        } else {
            adjacent[0]
        };
        if !faces[j].is_some_and(|other| other.guide == f.guide) || !continuous(src, i, j, e) {
            return Ok(false);
        }
        w = [0.; 3];
        for v in e {
            w[corner(src.triangles[j], v)] = next[corner(tri, v)];
        }
        i = j;
        t = end;
    }
    Ok(false)
}

impl StrandPlan {
    pub fn build(
        input: StrandSource<'_>,
        mut seed: u64,
        per_root_edge: usize,
    ) -> Result<Self, StrandError> {
        let src = &input;
        let n = src.vertices.len();
        let hair = src.key.hair;
        let m = src.material;
        if [
            hair.sim,
            hair.mesh,
            hair.rig,
            hair.material,
            hair.lot_generation,
            hair.device_generation,
            hair.instance_generation,
            src.key.topology_generation,
            src.key.material_revision,
        ]
        .contains(&0)
            || !m.exact_identity
            || !m.role_verified
            || !m.trusted_hair_semantic
            || !m.isolated_hair_geometry
            || m.role != MaterialRole::HairOnly
        {
            return Err(StrandError::Unverified);
        }
        if !(3..=250_000).contains(&n)
            || src.triangles.is_empty()
            || src.triangles.len() > 500_000
            || src.charts.len() != src.triangles.len()
            || src.anchors.len() != n
            || src.guides.vertex_bindings.len() != n
            || !(1..=1024).contains(&per_root_edge)
            || src.vertices.iter().any(|&p| !valid(p))
            || src.guides.chains.len() > 2048
            || src.guides.chains.iter().map(Vec::len).sum::<usize>() > 4096
        {
            return Err(StrandError::Shape);
        }
        match src.coverage {
            Coverage::Unverified => return Err(StrandError::Unverified),
            Coverage::VerifiedMask {
                width,
                height,
                cells,
            } => {
                if !m.hair_only_mask_verified {
                    return Err(StrandError::Unverified);
                }
                if width == 0
                    || height == 0
                    || width.checked_mul(height) != Some(cells.len())
                    || cells.iter().any(|&v| v > 1)
                {
                    return Err(StrandError::Shape);
                }
            }
            Coverage::VerifiedOpaque => {}
        }
        let s = stations(src)?;
        let mut edges = Edges::new();
        let mut faces = Vec::with_capacity(src.triangles.len());
        let mut roots = BTreeSet::new();
        let mut multiplicity = BTreeMap::new();
        for (i, &tri) in src.triangles.iter().enumerate() {
            let mut sorted = tri;
            sorted.sort_unstable();
            if sorted[2] as usize >= n || sorted[0] == sorted[1] || sorted[1] == sorted[2] {
                return Err(StrandError::Topology);
            }
            *multiplicity.entry(sorted).or_insert(0usize) += 1;
            for k in 0..3 {
                edges.entry(edge(tri, k)).or_default().push(i);
            }
        }
        // Quarantine the whole repeated face, including the first occurrence
        // and opposite windings. Retain every edge incidence as a barrier.
        // Never replace, remove or reorder triangles in the source mesh.
        let mut duplicate_faces = 0;
        for (i, &tri) in src.triangles.iter().enumerate() {
            let mut sorted = tri;
            sorted.sort_unstable();
            if multiplicity[&sorted] != 1 {
                faces.push(None);
                duplicate_faces += 1;
                continue;
            }
            let f = face(src, &s, i);
            if let Some(f) = f {
                if f.t.iter().filter(|&&t| t == 0.).count() == 2 {
                    for v in tri {
                        if src.anchors[v as usize] == 1 {
                            roots.insert((v, f.guide));
                        }
                    }
                }
            }
            faces.push(f);
        }
        let mut emitters = Vec::new();
        for (i, &f) in faces.iter().enumerate() {
            let Some(f) = f else { continue };
            let tri = src.triangles[i];
            let pins = f.t.iter().filter(|&&x| x == 0.).count();
            if pins == 0 {
                continue;
            }
            let single = pins == 1;
            let Some(k) = f.t.iter().position(|&x| (x == 0.) == single) else {
                continue;
            };
            if single
                && (roots.contains(&(tri[k], f.guide)) || tri[k] != src.guides.chains[f.guide][0])
            {
                continue;
            }
            let [a, b] = edge(tri, k);
            if !single && edges[&[a, b]].len() > 2 {
                continue;
            }
            let root = if single { [tri[k]; 2] } else { [a, b] };
            let attachment = AttachmentKey {
                guide: f.guide,
                island: src.charts[i].island,
                root,
            };
            let mut support = tri;
            support.sort_unstable();
            emitters.push((attachment, support, i, k, single));
        }
        emitters.sort_unstable();
        let mut points = Vec::new();
        let mut strands = Vec::new();
        let mut rejected = 0;
        let mut budget = 32_000_000;
        let mut last = None;
        let mut base = 0;
        for (attachment, _, i, k, single) in emitters {
            let tri = src.triangles[i];
            let [a, b] = edge(tri, k);
            if last != Some(attachment) {
                last = Some(attachment);
                base = 0;
            }
            for index in 0..per_root_edge {
                let fraction = fraction(&mut seed, index, per_root_edge);
                let mut edge_weights = [0.; 3];
                edge_weights[corner(tri, a)] = 1. - fraction;
                edge_weights[corner(tri, b)] = fraction;
                let mut apex = [0.; 3];
                apex[k] = 1.;
                let (start, first) = if single {
                    (apex, Some(edge_weights))
                } else {
                    (edge_weights, None)
                };
                let offset = points.len();
                if trace(
                    src,
                    &faces,
                    &edges,
                    i,
                    start,
                    first,
                    &mut points,
                    &mut budget,
                )? {
                    strands.push(Strand {
                        attachment,
                        ordinal: base + index,
                        points: offset..points.len(),
                    });
                } else {
                    points.truncate(offset);
                    rejected += 1;
                }
            }
            base += per_root_edge;
        }
        if strands.is_empty() {
            return Err(StrandError::NoCompletePath);
        }
        let roots = src
            .anchors
            .iter()
            .enumerate()
            .filter_map(|(i, &pin)| (pin == 1).then_some(i as u32))
            .collect();
        Ok(Self {
            key: src.key,
            count: n,
            roots,
            points,
            strands,
            rejected,
            duplicate_faces,
        })
    }
    pub fn strands(&self) -> &[Strand] {
        &self.strands
    }
    pub fn key(&self) -> StrandKey {
        self.key
    }
    pub fn groups(&self) -> impl Iterator<Item = (AttachmentKey, &[Strand])> {
        self.strands
            .chunk_by(|a, b| a.attachment == b.attachment)
            .map(|group| (group[0].attachment, group))
    }
    pub fn bindings(&self) -> &[SurfacePoint] {
        &self.points
    }
    pub fn point_count(&self) -> usize {
        self.points.len()
    }
    pub fn rejected_paths(&self) -> usize {
        self.rejected
    }
    pub fn excluded_duplicate_faces(&self) -> usize {
        self.duplicate_faces
    }

    /// Worker only. Supply identically ordered native and realized vertices at
    /// the same pose. Using native for both samples the unmodified source.
    /// Failures leave the entire caller-owned output unchanged.
    pub fn sample(
        &self,
        key: StrandKey,
        native: &[Vec3],
        solved: &[Vec3],
        out: &mut [Vec3],
    ) -> Result<(), StrandError> {
        if key != self.key {
            return Err(StrandError::Stale);
        }
        if native.len() != self.count
            || solved.len() != self.count
            || out.len() != self.points.len()
        {
            return Err(StrandError::Shape);
        }
        if !native.iter().chain(solved).copied().all(valid) {
            return Err(StrandError::InvalidPose);
        }
        if self
            .roots
            .iter()
            .any(|&v| native[v as usize] != solved[v as usize])
        {
            return Err(StrandError::RootMoved);
        }
        for (dst, &binding) in out.iter_mut().zip(&self.points) {
            *dst = binding.at(solved);
        }
        Ok(())
    }
    pub fn sample_frame(
        &self,
        key: StrandKey,
        pose_generation: u64,
        tick: u64,
        native: &[Vec3],
        frame: &CompletedFrame,
        out: &mut [Vec3],
    ) -> Result<(), StrandError> {
        if pose_generation == 0
            || frame.pose_generation != pose_generation
            || frame.tick != tick
            || frame.key != key.hair
            || frame.topology_generation != key.topology_generation
            || frame.collider_generation == 0
        {
            return Err(StrandError::Stale);
        }
        self.sample(key, native, &frame.positions, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        classifier::Reason,
        guide_builder::{build_guides, GuideLimits},
        profile::{ComponentProfile, DecodedGeometry, GeneratedProfile, ProfileStatus},
    };
    struct Lock {
        vertices: Vec<Vec3>,
        triangles: Vec<Triangle>,
        anchors: Vec<u8>,
        charts: Vec<Chart>,
        layout: GuideLayout,
        material: MaterialEvidence,
        key: StrandKey,
    }
    impl Lock {
        fn new(rows: usize, length: f32, style: ProfileStyle) -> Self {
            let mut vertices = Vec::new();
            let mut triangles = Vec::new();
            let mut uv = Vec::new();
            for r in 0..=rows {
                let t = r as f32 / rows as f32;
                for x in [0., 1.] {
                    vertices.push(Vec3::new(
                        (x - 0.5) * 0.02,
                        length * 0.22 * (t * 4.).sin(),
                        -length * t,
                    ));
                    uv.push([x, t]);
                }
                let a = 2 * r as u32;
                if r > 0 {
                    triangles.extend([[a - 2, a - 1, a], [a - 1, a + 1, a]]);
                }
            }
            let n = vertices.len();
            let charts = triangles
                .iter()
                .map(|t| Chart {
                    island: 9,
                    uv: Some(t.map(|v| uv[v as usize])),
                })
                .collect();
            let mut anchors = vec![0; n];
            anchors[..2].fill(1);
            let p = GeneratedProfile {
                status: ProfileStatus::Candidate,
                mobility: anchors.iter().map(|&a| 1. - a as f32).collect(),
                anchors: anchors.clone(),
                classification_reasons: vec![Reason::Mobile; n],
                components: vec![ComponentProfile {
                    vertex_indices: (0..n as u32).collect(),
                    anchor_indices: vec![0, 1],
                    style,
                    parameters: style.parameters(),
                    mobile_vertices: n - 2,
                    protected_or_ambiguous: false,
                }],
                original_skinning_unchanged: true,
            };
            let g = DecodedGeometry {
                version: 14,
                shader_hash: 0,
                merge_group: 0,
                sort_order: 0,
                positions: vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
                triangles: triangles.clone(),
                skin: vec![],
                palette_hashes: vec![],
                weight_encoding: None,
            };
            let layout = build_guides(
                &g,
                &p,
                GuideLimits {
                    max_guides_per_component: 8,
                    max_nodes_per_guide: 128,
                    max_lateral: 0.04,
                },
            )
            .unwrap();
            assert_eq!(layout.covered_mobile, n - 2);
            let material = MaterialEvidence {
                role: MaterialRole::HairOnly,
                exact_identity: true,
                role_verified: true,
                trusted_hair_semantic: true,
                isolated_hair_geometry: true,
                hair_only_mask_verified: true,
                ..MaterialEvidence::default()
            };
            let key = StrandKey {
                hair: HairIdentity {
                    sim: 1,
                    mesh: 2,
                    rig: 3,
                    material: 4,
                    outfit: 5,
                    occult_form: 0,
                    lot_generation: 6,
                    device_generation: 7,
                    instance_generation: 8,
                    lod: 0,
                },
                topology_generation: 9,
                material_revision: 10,
            };
            Self {
                vertices,
                triangles,
                anchors,
                charts,
                layout,
                material,
                key,
            }
        }
        fn source<'a>(&'a self, coverage: Coverage<'a>) -> StrandSource<'a> {
            StrandSource {
                key: self.key,
                vertices: &self.vertices,
                triangles: &self.triangles,
                guides: &self.layout,
                anchors: &self.anchors,
                charts: &self.charts,
                material: self.material,
                coverage,
            }
        }
    }
    fn mask(cells: &[u8]) -> Coverage<'_> {
        Coverage::VerifiedMask {
            width: 32,
            height: 64,
            cells,
        }
    }

    #[test]
    fn tapered_opaque_lock_fans_from_one_pinned_root_and_lands_at_exact_tip() {
        let mut f = Lock::new(6, 0.22, ProfileStyle::CoherentPonytail);
        let chain = &f.layout.chains[0];
        let root = chain[0];
        let tip = *chain.last().unwrap();
        f.triangles.splice(..2, [[root, 3, 2]]);
        let last = f.triangles.len();
        f.triangles.splice(last - 2.., [[10, 11, tip]]);
        f.charts = vec![
            Chart {
                island: 4,
                uv: None
            };
            f.triangles.len()
        ];
        let plan = StrandPlan::build(f.source(Coverage::VerifiedOpaque), 7, 8).unwrap();
        let mut out = vec![Vec3::ZERO; plan.point_count()];
        plan.sample(f.key, &f.vertices, &f.vertices, &mut out)
            .unwrap();
        assert_eq!(plan.strands().len(), 8);
        for strand in plan.strands() {
            assert_eq!(strand.attachment.root, [root, root]);
            let p = &out[strand.points.clone()];
            assert_eq!(p[0], f.vertices[root as usize]);
            assert_eq!(*p.last().unwrap(), f.vertices[tip as usize]);
        }
    }
    #[test]
    fn curved_short_and_long_follow_exact_realized_surface_with_seeded_coverage() {
        for (rows, length, style) in [
            (3, 0.04, ProfileStyle::ShortAnchored),
            (36, 0.45, ProfileStyle::LongDrape),
            (20, 0.27, ProfileStyle::AlphaCard),
        ] {
            let f = Lock::new(rows, length, style);
            let coverage = if style == ProfileStyle::AlphaCard {
                mask(&[1; 2048])
            } else {
                Coverage::VerifiedOpaque
            };
            let before = f.vertices.clone();
            let triangles = f.triangles.clone();
            let build = |seed| StrandPlan::build(f.source(coverage), seed, 11).unwrap();
            let plan = build(42);
            assert_eq!(plan.strands().len(), 11);
            assert_eq!(plan.rejected_paths(), 0);
            assert_eq!(plan.bindings(), build(42).bindings());
            assert_ne!(plan.bindings(), build(43).bindings());
            assert!(plan.bindings().iter().all(|b| b
                .weights
                .iter()
                .all(|&w| (0.0..=1.).contains(&w))
                && (b.weights.iter().sum::<f64>() - 1.).abs() < 1e-12));
            let mut rest = vec![Vec3::ZERO; plan.point_count()];
            plan.sample(f.key, &f.vertices, &f.vertices, &mut rest)
                .unwrap();
            let solved = f
                .vertices
                .iter()
                .enumerate()
                .map(|(i, &p)| {
                    let t = (i / 2) as f32 / rows as f32;
                    p + Vec3::new(t * t * 0.02, 0., 0.)
                })
                .collect::<Vec<_>>();
            let mut out = rest.clone();
            plan.sample(f.key, &f.vertices, &solved, &mut out).unwrap();
            for strand in plan.strands() {
                let old = &rest[strand.points.clone()];
                let new = &out[strand.points.clone()];
                assert_eq!(new.len(), 4 * rows + 1);
                assert_eq!(new[0], old[0]);
                assert_eq!(new[0].z, 0.);
                assert!(old.windows(2).all(|w| w[1].z < w[0].z));
                assert_eq!(new.last().unwrap().z, -length);
                assert!((new.last().unwrap().x - old.last().unwrap().x - 0.02).abs() < 1e-7);
                for j in (0..new.len() - 2).step_by(2) {
                    assert!((new[j + 1] - (new[j] + new[j + 2]) * 0.5).length() < 1e-6);
                }
            }
            assert_eq!(before, f.vertices);
            assert_eq!(triangles, f.triangles);
        }
    }
    #[test]
    fn duplicate_windings_quarantine_all_copies_and_preserve_other_islands() {
        let mut f = Lock::new(5, 0.24, ProfileStyle::AlphaCard);
        let offset = f.vertices.len() as u32;
        let guide_offset = f.layout.chains[0].len();
        f.vertices.extend(
            f.vertices
                .clone()
                .into_iter()
                .map(|p| p + Vec3::new(0.04, 0., 0.)),
        );
        f.anchors.extend_from_within(..);
        f.layout.roots.push(guide_offset);
        f.layout.chain_components.push(1);
        f.layout.chain_styles.push(ProfileStyle::AlphaCard);
        f.layout
            .chains
            .push(f.layout.chains[0].iter().map(|&v| v + offset).collect());
        f.layout
            .vertex_bindings
            .extend(f.layout.vertex_bindings.clone().into_iter().map(|mut b| {
                b.guide_a += guide_offset;
                b.guide_b += guide_offset;
                b
            }));
        f.layout.covered_mobile *= 2;
        f.triangles.extend(
            f.triangles
                .clone()
                .into_iter()
                .map(|t| t.map(|v| v + offset)),
        );
        f.charts.extend(
            f.charts
                .clone()
                .into_iter()
                .map(|c| Chart { island: 10, ..c }),
        );
        let cells = [1; 2048];
        let build = |f: &Lock| StrandPlan::build(f.source(mask(&cells)), 123, 8).unwrap();
        assert_eq!(build(&f).strands().len(), 16);
        let [a, b, c] = f.triangles[4];
        f.triangles.push([c, b, a]);
        f.charts.push(f.charts[4]);
        let original = f.triangles.clone();
        let plan = build(&f);
        assert_eq!(plan.excluded_duplicate_faces(), 2);
        assert_eq!(plan.rejected_paths(), 8);
        assert_eq!(plan.strands().len(), 8);
        assert!(plan
            .bindings()
            .iter()
            .all(|b| b.triangle.iter().all(|&v| v >= offset)));
        assert_eq!(f.triangles, original);
        f.triangles.push([a, b, c]);
        f.charts.push(f.charts[4]);
        assert_eq!(build(&f).excluded_duplicate_faces(), 3);
    }
    #[test]
    fn grouping_and_samples_stable_under_face_reordering_and_partial_cutouts() {
        let mut f = Lock::new(5, 0.14, ProfileStyle::AlphaCard);
        let mut cells = [1; 2048];
        for row in cells.chunks_exact_mut(32) {
            row[..16].fill(0);
        }
        let a = StrandPlan::build(f.source(mask(&cells)), 12345, 12).unwrap();
        assert_eq!(a.strands().len() + a.rejected_paths(), 12);
        assert!(a.rejected_paths() > 0);
        assert_eq!(a.groups().count(), 1);
        let (key, group) = a.groups().next().unwrap();
        assert_eq!(key.root, [0, 1]);
        assert_eq!(key.guide, 0);
        assert_eq!(key.island, 9);
        assert!(group.iter().all(|s| s.ordinal >= 6));
        f.triangles.reverse();
        f.charts.reverse();
        let b = StrandPlan::build(f.source(mask(&cells)), 12345, 12).unwrap();
        assert_eq!(a.strands(), b.strands());
        assert_eq!(a.bindings(), b.bindings());
    }
    #[test]
    fn atlas_holes_chart_breaks_and_missing_mask_never_bridge() {
        let mut f = Lock::new(3, 0.20, ProfileStyle::AlphaCard);
        assert_eq!(
            StrandPlan::build(f.source(Coverage::VerifiedOpaque), 2, 6).unwrap_err(),
            StrandError::Unverified
        );
        assert_eq!(
            StrandPlan::build(f.source(Coverage::Unverified), 2, 6).unwrap_err(),
            StrandError::Unverified
        );
        let mut cells = [1; 2048];
        cells[11 * 32..12 * 32].fill(0);
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 2, 6).unwrap_err(),
            StrandError::NoCompletePath
        );
        cells.fill(1);
        f.charts[2].island = 10;
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 2, 6).unwrap_err(),
            StrandError::NoCompletePath
        );
        f.charts[2].island = 9;
        let saved = f.charts[2];
        f.charts[2].uv.as_mut().unwrap()[0][0] += 0.01;
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 2, 6).unwrap_err(),
            StrandError::NoCompletePath
        );
        f.charts[2] = saved;
        f.charts[2].uv = None;
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 2, 6).unwrap_err(),
            StrandError::NoCompletePath
        );
        f.charts[2] = saved;
        f.triangles.remove(2);
        f.charts.remove(2);
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 2, 6).unwrap_err(),
            StrandError::NoCompletePath
        );
    }

    #[test]
    fn malformed_and_stale_frames_leave_caller_buffer_untouched() {
        let mut f = Lock::new(8, 0.15, ProfileStyle::AlphaCard);
        let cells = [1; 2048];
        let plan = StrandPlan::build(f.source(mask(&cells)), 4, 2).unwrap();
        let sentinel = vec![Vec3::new(1., 2., 3.); plan.point_count()];
        let mut out = sentinel.clone();
        let mut frame = CompletedFrame {
            key: f.key.hair,
            tick: 7,
            pose_generation: 2,
            collider_generation: 3,
            topology_generation: f.key.topology_generation,
            positions: f.vertices.clone().into_boxed_slice(),
        };
        assert_eq!(
            plan.sample_frame(f.key, 2, 8, &f.vertices, &frame, &mut out),
            Err(StrandError::Stale)
        );
        let wrong = StrandKey {
            material_revision: 12,
            ..f.key
        };
        assert_eq!(
            plan.sample_frame(wrong, 2, 7, &f.vertices, &frame, &mut out),
            Err(StrandError::Stale)
        );
        frame.positions[1].x += 0.001;
        assert_eq!(
            plan.sample_frame(f.key, 2, 7, &f.vertices, &frame, &mut out),
            Err(StrandError::RootMoved)
        );
        frame.positions.last_mut().unwrap().x = f32::NAN;
        assert_eq!(
            plan.sample_frame(f.key, 2, 7, &f.vertices, &frame, &mut out),
            Err(StrandError::InvalidPose)
        );
        assert_eq!(out, sentinel);
        f.material.hair_only_mask_verified = false;
        assert_eq!(
            StrandPlan::build(f.source(mask(&cells)), 4, 2).unwrap_err(),
            StrandError::Unverified
        );
        f.material.role = MaterialRole::FusedPaintedHair;
        assert_eq!(
            StrandPlan::build(f.source(Coverage::VerifiedOpaque), 4, 2).unwrap_err(),
            StrandError::Unverified
        );
    }
}
