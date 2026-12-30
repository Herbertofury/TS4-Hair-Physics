//! Conservative, renderer-independent mesh mobility classification.
//!
//! This never edits a vertex, triangle, rig, texture, material or package.
//! A caller must independently verify the CASP hair semantic and provide
//! distances to the scalp in the same units as the rest mesh. The defaults
//! are starting test parameters: game-scale thresholds require native fixtures.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub scalp_distance: f32,
    pub rigid: bool,
}

pub type Triangle = [u32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub root_proximity: f32,
    pub minimum_geodesic_length: f32,
    pub full_mobility_distance: f32,
    pub minimum_component_vertices: u32,
    pub minimum_scalp_roots: u32,
    pub minimum_mobile_vertices: u32,
    pub maximum_vertices: usize,
    pub maximum_triangles: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            root_proximity: 0.015,
            minimum_geodesic_length: 0.035,
            full_mobility_distance: 0.080,
            minimum_component_vertices: 3,
            minimum_scalp_roots: 1,
            minimum_mobile_vertices: 2,
            maximum_vertices: 250_000,
            maximum_triangles: 500_000,
        }
    }
}

impl Config {
    fn valid(&self) -> bool {
        self.root_proximity.is_finite()
            && self.root_proximity >= 0.0
            && self.minimum_geodesic_length.is_finite()
            && self.minimum_geodesic_length > 0.0
            && self.full_mobility_distance.is_finite()
            && self.full_mobility_distance > 0.0
            && self.minimum_component_vertices >= 3
            && self.minimum_scalp_roots >= 1
            && self.minimum_mobile_vertices >= 1
            && self.maximum_vertices > 0
            && self.maximum_triangles > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    UntrustedSemantic,
    InvalidInput,
    GeometryLimit,
    IsolatedVertex,
    NoScalpRoot,
    RigidAnchor,
    ScalpRoot,
    ShortComponent,
    AmbiguousComponent,
    Mobile,
    TiedMobile,
}

impl Reason {
    pub const fn name(self) -> &'static str {
        match self {
            Self::UntrustedSemantic => "untrusted_hair_semantic",
            Self::InvalidInput => "invalid_input",
            Self::GeometryLimit => "geometry_limit",
            Self::IsolatedVertex => "isolated_vertex",
            Self::NoScalpRoot => "no_scalp_root",
            Self::RigidAnchor => "rigid_anchor",
            Self::ScalpRoot => "scalp_root",
            Self::ShortComponent => "short_component",
            Self::AmbiguousComponent => "ambiguous_component",
            Self::Mobile => "mobile",
            Self::TiedMobile => "tie_connected_motion",
        }
    }
}

pub const fn reason_name(reason: Reason) -> &'static str {
    reason.name()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    UntrustedSemantic,
    InvalidInput,
    GeometryLimit,
    #[default]
    Static,
    Partial,
    Classified,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Result {
    /// Mobility in [0, 1], not skinning weights.
    pub weights: Vec<f32>,
    /// 1 for scalp and explicit rigid pins; otherwise 0.
    pub roots: Vec<u8>,
    pub reasons: Vec<Reason>,
    pub status: Status,
    pub component_count: usize,
    pub classified_components: usize,
    pub static_components: usize,
    pub mobile_vertices: usize,
    pub pinned_vertices: usize,
    pub degenerate_triangles: usize,
}

impl Result {
    pub fn has_mobile(&self) -> bool {
        self.mobile_vertices != 0
    }

    fn static_result(n: usize, status: Status, reason: Reason) -> Self {
        Self {
            weights: vec![0.0; n],
            roots: vec![0; n],
            reasons: vec![reason; n],
            status,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    to: usize,
    length: f64,
}

#[derive(Clone, Copy, Debug)]
struct Work {
    distance: f64,
    index: usize,
}

// BinaryHeap is a max heap. Reverse the comparison for minimum distances;
// index tie-breaker provides deterministic traversal across equal paths.
impl PartialEq for Work {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.distance.total_cmp(&other.distance) == Ordering::Equal
    }
}
impl Eq for Work {}
impl Ord for Work {
    fn cmp(&self, other: &Self) -> Ordering {
        other.distance.total_cmp(&self.distance).then_with(|| other.index.cmp(&self.index))
    }
}
impl PartialOrd for Work {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn valid_vertex(v: &Vertex) -> bool {
    v.x.is_finite()
        && v.y.is_finite()
        && v.z.is_finite()
        && v.scalp_distance.is_finite()
        && v.scalp_distance >= 0.0
}

fn distance(a: &Vertex, b: &Vertex) -> f64 {
    (f64::from(a.x) - f64::from(b.x))
        .hypot(f64::from(a.y) - f64::from(b.y))
        .hypot(f64::from(a.z) - f64::from(b.z))
}

fn degenerate(a: &Vertex, b: &Vertex, c: &Vertex) -> bool {
    let ax = f64::from(b.x) - f64::from(a.x);
    let ay = f64::from(b.y) - f64::from(a.y);
    let az = f64::from(b.z) - f64::from(a.z);
    let bx = f64::from(c.x) - f64::from(a.x);
    let by = f64::from(c.y) - f64::from(a.y);
    let bz = f64::from(c.z) - f64::from(a.z);
    // Use f64 so valid f32 coordinates do not overflow in cross products.
    (ay * bz - az * by)
        .hypot(az * bx - ax * bz)
        .hypot(ax * by - ay * bx)
        == 0.0
}

fn connect(graph: &mut [Vec<Edge>], vertices: &[Vertex], a: usize, b: usize) {
    let length = distance(&vertices[a], &vertices[b]);
    graph[a].push(Edge { to: b, length });
    graph[b].push(Edge { to: a, length });
}

fn smooth_weight(d: f64, scale: f32) -> f32 {
    let t = (d / f64::from(scale)).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// Classify actual indexed triangle connectivity. No synthetic seam welding:
/// disconnected cards must independently demonstrate scalp attachment.
/// Oversized input yields an explicit GeometryLimit with empty arrays; keep
/// the native mesh unchanged rather than allocating unbounded output.
pub fn classify(vertices: &[Vertex], triangles: &[Triangle], trusted_hair: bool, cfg: Config) -> Result {
    let n = vertices.len();
    if n > cfg.maximum_vertices || triangles.len() > cfg.maximum_triangles || n > u32::MAX as usize {
        return Result { status: Status::GeometryLimit, ..Result::default() };
    }
    if !trusted_hair {
        return Result::static_result(n, Status::UntrustedSemantic, Reason::UntrustedSemantic);
    }
    if !cfg.valid() || n == 0 || triangles.is_empty() || !vertices.iter().all(valid_vertex) {
        return Result::static_result(n, Status::InvalidInput, Reason::InvalidInput);
    }
    // All indices must be validated before assigning any mobility.
    if triangles.iter().flatten().any(|&i| i as usize >= n) {
        return Result::static_result(n, Status::InvalidInput, Reason::InvalidInput);
    }

    let mut out = Result {
        weights: vec![0.0; n],
        roots: vec![0; n],
        reasons: vec![Reason::AmbiguousComponent; n],
        ..Result::default()
    };
    let mut graph = vec![Vec::<Edge>::new(); n];
    for &[a, b, c] in triangles {
        let (a, b, c) = (a as usize, b as usize, c as usize);
        if a == b || b == c || a == c || degenerate(&vertices[a], &vertices[b], &vertices[c]) {
            out.degenerate_triangles += 1;
            continue;
        }
        connect(&mut graph, vertices, a, b);
        connect(&mut graph, vertices, b, c);
        connect(&mut graph, vertices, c, a);
    }

    let mut component = vec![usize::MAX; n];
    let mut members = Vec::with_capacity(n);
    let mut boundaries = vec![0usize];
    let mut scalp_count = Vec::<usize>::new();
    for start in 0..n {
        if component[start] != usize::MAX {
            continue;
        }
        let id = out.component_count;
        out.component_count += 1;
        let mut head = members.len();
        let mut scalp_roots = 0usize;
        members.push(start);
        component[start] = id;
        while head < members.len() {
            let idx = members[head];
            let scalp = vertices[idx].scalp_distance <= cfg.root_proximity;
            if scalp {
                scalp_roots += 1;
            }
            if scalp || vertices[idx].rigid {
                out.roots[idx] = 1;
                out.pinned_vertices += 1;
            }
            for e in &graph[idx] {
                if component[e.to] == usize::MAX {
                    component[e.to] = id;
                    members.push(e.to);
                }
            }
            head += 1;
        }
        scalp_count.push(scalp_roots);
        boundaries.push(members.len());
    }

    let mut d = vec![f64::INFINITY; n];
    let mut heap = BinaryHeap::new();
    for i in 0..n {
        // A rigid ornament alone is not sufficient to authorize motion.
        if out.roots[i] != 0 && scalp_count[component[i]] >= cfg.minimum_scalp_roots as usize {
            d[i] = 0.0;
            heap.push(Work { distance: 0.0, index: i });
        }
    }
    while let Some(work) = heap.pop() {
        if work.distance != d[work.index] {
            continue;
        }
        for edge in &graph[work.index] {
            let candidate = work.distance + edge.length;
            if candidate < d[edge.to] {
                d[edge.to] = candidate;
                heap.push(Work { distance: candidate, index: edge.to });
            }
        }
    }

    for id in 0..out.component_count {
        let begin = boundaries[id];
        let end = boundaries[id + 1];
        let part = &members[begin..end];
        let rejection = if part.len() == 1 && graph[part[0]].is_empty() {
            Reason::IsolatedVertex
        } else if scalp_count[id] < cfg.minimum_scalp_roots as usize {
            Reason::NoScalpRoot
        } else if part.len() < cfg.minimum_component_vertices as usize {
            Reason::AmbiguousComponent
        } else {
            let mut mobile_candidates = 0;
            let mut max_distance = 0.0_f64;
            for &i in part {
                if out.roots[i] == 0 && d[i].is_finite() && d[i] > 0.0 {
                    mobile_candidates += 1;
                    max_distance = max_distance.max(d[i]);
                }
            }
            if max_distance < f64::from(cfg.minimum_geodesic_length) {
                Reason::ShortComponent
            } else if mobile_candidates < cfg.minimum_mobile_vertices {
                Reason::AmbiguousComponent
            } else {
                Reason::Mobile
            }
        };
        if rejection == Reason::Mobile {
            out.classified_components += 1;
        } else {
            out.static_components += 1;
        }
        for &i in part {
            out.reasons[i] = if vertices[i].rigid {
                Reason::RigidAnchor
            } else if out.roots[i] != 0 {
                Reason::ScalpRoot
            } else if rejection != Reason::Mobile {
                rejection
            } else if d[i].is_finite() && d[i] > 0.0 {
                out.weights[i] = smooth_weight(d[i], cfg.full_mobility_distance);
                if out.weights[i] > 0.0 {
                    out.mobile_vertices += 1;
                    Reason::Mobile
                } else {
                    Reason::AmbiguousComponent
                }
            } else {
                Reason::AmbiguousComponent
            };
        }
    }
    out.status = if !out.has_mobile() {
        Status::Static
    } else if out.static_components != 0 {
        Status::Partial
    } else {
        Status::Classified
    };
    out
}

pub fn classify_default(vertices: &[Vertex], triangles: &[Triangle], trusted_hair: bool) -> Result {
    classify(vertices, triangles, trusted_hair, Config::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(x: f32, y: f32, z: f32, scalp_distance: f32, rigid: bool) -> Vertex {
        Vertex { x, y, z, scalp_distance, rigid }
    }
    fn fixture() -> (Vec<Vertex>, Vec<Triangle>) {
        // Same coordinates, triangles, and expected classifications as the
        // original independently compiled C++20 smoke.
        let v = vec![
            vertex(0.0, 0.0, 0.0, 0.0, false),
            vertex(0.04, 0.0, 0.0, 0.0, true),
            vertex(0.0, 0.12, 0.0, 0.1, false),
            vertex(0.04, 0.12, 0.0, 0.1, false),
            vertex(2.0, 0.0, 0.0, 0.2, false),
            vertex(2.02, 0.0, 0.0, 0.2, false),
            vertex(2.0, 0.1, 0.0, 0.2, false),
            vertex(4.0, 0.0, 0.0, 0.0, false),
            vertex(4.01, 0.0, 0.0, 0.02, false),
            vertex(4.0, 0.01, 0.0, 0.02, false),
            vertex(6.0, 0.0, 0.0, 0.5, false),
        ];
        (v, vec![[0, 1, 2], [1, 2, 3], [4, 5, 6], [7, 8, 9]])
    }

    #[test]
    fn mixed_fixture_matches_native_prototype() {
        let (v, t) = fixture();
        let r = classify_default(&v, &t, true);
        assert_eq!(r.status, Status::Partial);
        assert_eq!((r.component_count, r.classified_components, r.static_components, r.mobile_vertices, r.pinned_vertices), (4, 1, 3, 2, 3));
        assert_eq!(r.weights, vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(r.roots, vec![1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(r.reasons, vec![Reason::ScalpRoot, Reason::RigidAnchor, Reason::Mobile, Reason::Mobile, Reason::NoScalpRoot, Reason::NoScalpRoot, Reason::NoScalpRoot, Reason::ScalpRoot, Reason::ShortComponent, Reason::ShortComponent, Reason::IsolatedVertex]);
    }

    #[test]
    fn invalid_and_untrusted_fail_closed() {
        let (mut v, mut t) = fixture();
        let r = classify_default(&v, &t, false);
        assert_eq!(r.status, Status::UntrustedSemantic);
        assert!(r.weights.iter().all(|w| *w == 0.0));
        t.push([0, 1, 99]);
        assert_eq!(classify_default(&v, &t, true).status, Status::InvalidInput);
        t.pop();
        v[0].x = f32::NAN;
        assert_eq!(classify_default(&v, &t, true).status, Status::InvalidInput);
        let mut cap = Config::default();
        cap.maximum_vertices = 2;
        let r = classify(&v, &t, true, cap);
        assert_eq!(r.status, Status::GeometryLimit);
        assert!(r.weights.is_empty() && r.reasons.is_empty());
    }

    #[test]
    fn geodesic_smoothstep_and_degenerate_triangles() {
        let v = [
            vertex(0.0, 0.0, 0.0, 0.0, false),
            vertex(0.01, 0.0, 0.0, 0.0, false),
            vertex(0.0, 0.04, 0.0, 0.02, false),
            vertex(0.01, 0.04, 0.0, 0.02, false),
            vertex(0.00, 0.08, 0.0, 0.07, false),
            vertex(0.01, 0.08, 0.0, 0.07, false),
            vertex(1.00, 0.00, 0.0, 0.07, false),
        ];
        let t = [[0, 1, 2], [1, 2, 3], [2, 3, 4], [3, 4, 5], [2, 2, 6]];
        let r = classify_default(&v, &t, true);
        assert_eq!(r.status, Status::Partial);
        assert_eq!(r.degenerate_triangles, 1);
        assert!((r.weights[2] - 0.5).abs() < 1e-6);
        assert!((r.weights[3] - 0.5).abs() < 1e-6);
        assert_eq!(r.weights[4], 1.0);
        assert_eq!(r.weights[5], 1.0);
        assert_eq!(r.reasons[6], Reason::IsolatedVertex);
    }

    #[test]
    fn rigid_only_connection_is_not_a_scalp_root() {
        let v = [
            vertex(0.0, 0.0, 0.0, 0.2, true),
            vertex(0.1, 0.0, 0.0, 0.2, false),
            vertex(0.0, 0.1, 0.0, 0.2, false),
        ];
        let r = classify_default(&v, &[[0, 1, 2]], true);
        assert_eq!(r.status, Status::Static);
        assert_eq!(r.roots, vec![1, 0, 0]);
        assert_eq!(r.reasons, vec![Reason::RigidAnchor, Reason::NoScalpRoot, Reason::NoScalpRoot]);
        assert!(!r.has_mobile());
    }
}
