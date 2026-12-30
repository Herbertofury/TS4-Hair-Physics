//! Portable, conservative deformation of original hair-card positions.
//! The caller owns mesh topology, UVs, materials, and engine integration. This
//! module never edits any of them and does not claim native Sims 4 compatibility.
use crate::solver::Vec3;

pub const MAX_CARD_VERTICES: usize = 4096;
pub const MAX_CARD_TRIANGLES: usize = 1024;
pub const MAX_PEER_BOUNDS: usize = 4096;
const MAX_TRIANGLE_PAIRS: usize = 8192;
const COORD_LIMIT: f32 = 1.0e6;
const EDGE_EPS: f32 = 1.0e-7;

/// Indices of guide displacement samples, blend along guide, and scalp mobility.
/// A weight of zero anchors the original vertex exactly.
#[derive(Clone, Copy, Debug)]
pub struct CardBinding {
    pub guide_a: usize,
    pub guide_b: usize,
    pub t: f32,
    pub mobility: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CardFlags {
    pub rigid: bool,
    /// True if topology, guide mapping, or local-space identity is unverified.
    pub shape_uncertain: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CardBounds {
    pub min: Vec3,
    pub max: Vec3,
}
impl CardBounds {
    pub fn from_points(points: &[Vec3]) -> Option<Self> {
        let (&first, rest) = points.split_first()?;
        if !bounded(first) { return None; }
        let mut bounds = Self { min: first, max: first };
        for &p in rest {
            if !bounded(p) { return None; }
            bounds.include(p);
        }
        Some(bounds)
    }
    fn include(&mut self, p: Vec3) {
        self.min = Vec3::new(self.min.x.min(p.x), self.min.y.min(p.y), self.min.z.min(p.z));
        self.max = Vec3::new(self.max.x.max(p.x), self.max.y.max(p.y), self.max.z.max(p.z));
    }
    fn valid(self) -> bool {
        bounded(self.min) && bounded(self.max) &&
            self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.z <= self.max.z
    }
    fn overlaps(self, b: Self, margin: f32) -> bool {
        self.min.x <= b.max.x + margin && self.max.x + margin >= b.min.x &&
        self.min.y <= b.max.y + margin && self.max.y + margin >= b.min.y &&
        self.min.z <= b.max.z + margin && self.max.z + margin >= b.min.z
    }
}

/// Caller must account for every relevant nearby alpha/opaque card in the same
/// local coordinate frame, including movement during this frame. Incomplete,
/// unverified, or temporally stale context must use Unknown. Bounds overlap is
/// an uncertainty signal, not proof of actual intersection.
#[derive(Clone, Copy, Debug)]
pub enum CrossingContext<'a> {
    Unknown,
    /// Adapter has verified there are no relevant peer cards.
    NoPeers,
    /// Conservative swept volumes for all relevant peer cards, excluding self.
    PeerSweptBounds(&'a [CardBounds]),
}

#[derive(Clone, Copy, Debug)]
pub struct CardInput<'a> {
    pub rest: &'a [Vec3],
    pub triangles: &'a [[usize; 3]],
    pub bindings: &'a [CardBinding],
    pub guide_displacements: &'a [Vec3],
    pub flags: CardFlags,
    pub crossing: CrossingContext<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct CardConfig {
    /// Max absolute relative edge strain. 0.08 permits 0.92–1.08× rest length.
    pub max_edge_strain: f32,
    /// Minimum cosine to rest normal; nonpositive or inverted candidates rejected.
    pub min_normal_cosine: f32,
    /// Minimum triangle area ratio relative to authored rest.
    pub min_area_ratio: f32,
    /// Minimum common attenuation accepted, otherwise use original card.
    pub min_attenuation: f32,
    /// Local-space margin for conservative crossing broad-phase.
    pub crossing_margin: f32,
}
impl Default for CardConfig {
    fn default() -> Self {
        Self { max_edge_strain: 0.08, min_normal_cosine: 0.20, min_area_ratio: 0.25,
            min_attenuation: 0.02, crossing_margin: 0.0001 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStatus {
    Applied,
    Attenuated,
    Rigid,
    ShapeUncertain,
    CrossingUncertain,
    ExcessiveStrain,
    InvalidInput,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardReport {
    pub status: CardStatus,
    /// One coherent scalar for every vertex, never individual clamping.
    pub attenuation: f32,
    /// Maximum measured absolute relative edge strain in emitted geometry.
    pub max_edge_strain: f32,
}

fn report(status: CardStatus, attenuation: f32, max_edge_strain: f32) -> CardReport {
    CardReport { status, attenuation, max_edge_strain }
}
fn bounded(v: Vec3) -> bool {
    v.finite() && v.x.abs() <= COORD_LIMIT && v.y.abs() <= COORD_LIMIT && v.z.abs() <= COORD_LIMIT
}
fn valid_config(c: &CardConfig) -> bool {
    c.max_edge_strain.is_finite() && (0.0..=0.5).contains(&c.max_edge_strain) &&
    c.min_normal_cosine.is_finite() && (0.01..=1.0).contains(&c.min_normal_cosine) &&
    c.min_area_ratio.is_finite() && (0.01..=1.0).contains(&c.min_area_ratio) &&
    c.min_attenuation.is_finite() && (0.0001..=1.0).contains(&c.min_attenuation) &&
    c.crossing_margin.is_finite() && (0.0..=1.0).contains(&c.crossing_margin)
}
fn edges(t: [usize; 3]) -> [(usize, usize); 3] {
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
}
fn normal(a: Vec3, b: Vec3, c: Vec3) -> Vec3 { (b - a).cross(c - a) }
fn triangle_rest_valid(rest: &[Vec3], t: [usize; 3]) -> bool {
    if t.iter().any(|&i| i >= rest.len()) || t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
        return false;
    }
    let ab = (rest[t[1]] - rest[t[0]]).length();
    let ac = (rest[t[2]] - rest[t[0]]).length();
    let bc = (rest[t[2]] - rest[t[1]]).length();
    if ab <= EDGE_EPS || ac <= EDGE_EPS || bc <= EDGE_EPS { return false; }
    // Relative degeneracy test allows very thin, genuinely non-collinear cards.
    let area = normal(rest[t[0]], rest[t[1]], rest[t[2]]).length();
    area.is_finite() && area > ab * ac * 1.0e-6
}
fn candidate(rest: &[Vec3], d: &[Vec3], i: usize, alpha: f32) -> Vec3 {
    rest[i] + d[i] * alpha
}
fn candidate_shape(input: &CardInput<'_>, d: &[Vec3], alpha: f32, cfg: &CardConfig) -> Option<f32> {
    if (0..input.rest.len()).any(|i| !bounded(candidate(input.rest, d, i, alpha))) { return None; }
    let mut max_strain = 0.0_f32;
    for &t in input.triangles {
        let a = candidate(input.rest, d, t[0], alpha);
        let b = candidate(input.rest, d, t[1], alpha);
        let c = candidate(input.rest, d, t[2], alpha);
        let old = normal(input.rest[t[0]], input.rest[t[1]], input.rest[t[2]]);
        let new = normal(a, b, c);
        let ol = old.length();
        let nl = new.length();
        if !nl.is_finite() || nl < ol * cfg.min_area_ratio || nl <= 0.0 { return None; }
        // Normalize independently, avoiding overflow in ol*nl and old.dot(new).
        let cosine = (old / ol).dot(new / nl);
        if !cosine.is_finite() || cosine < cfg.min_normal_cosine { return None; }
        for (i,j) in edges(t) {
            let before = (input.rest[i] - input.rest[j]).length();
            let after = (candidate(input.rest, d, i, alpha) - candidate(input.rest, d, j, alpha)).length();
            let strain = (after / before - 1.0).abs();
            if !strain.is_finite() || strain > cfg.max_edge_strain { return None; }
            max_strain = max_strain.max(strain);
        }
    }
    Some(max_strain)
}
fn swept_triangle(input: &CardInput<'_>, d: &[Vec3], t: [usize; 3], alpha: f32) -> CardBounds {
    let first = input.rest[t[0]];
    let mut out = CardBounds { min: first, max: first };
    for i in t {
        out.include(input.rest[i]);
        out.include(candidate(input.rest, d, i, alpha));
    }
    out
}
fn crossing_possible(input: &CardInput<'_>, d: &[Vec3], alpha: f32, cfg: &CardConfig) -> bool {
    let first = input.rest[0];
    let mut swept = CardBounds { min: first, max: first };
    for i in 0..input.rest.len() {
        swept.include(input.rest[i]);
        swept.include(candidate(input.rest, d, i, alpha));
    }
    match input.crossing {
        CrossingContext::Unknown => return true,
        CrossingContext::NoPeers => {},
        CrossingContext::PeerSweptBounds(peers) => {
            if peers.iter().any(|peer| swept.overlaps(*peer, cfg.crossing_margin)) { return true; }
        }
    }
    // Conservative non-adjacent triangle swept-box test. Adjacent folds are
    // guarded by normal/area tests; this is not a full continuous collision solve.
    let mut pairs = 0;
    for (index, &a) in input.triangles.iter().enumerate() {
        let ba = swept_triangle(input, d, a, alpha);
        for &b in &input.triangles[index + 1..] {
            pairs += 1;
            if pairs > MAX_TRIANGLE_PAIRS { return true; }
            if a.iter().any(|v| b.contains(v)) { continue; }
            if ba.overlaps(swept_triangle(input, d, b, alpha), cfg.crossing_margin) { return true; }
        }
    }
    false
}

/// Scratch and output must each have exactly rest.len() elements. No allocation.
/// Invalid input leaves output unchanged; valid conservative fallbacks emit the
/// original rest card. Scratch may be overwritten. Input and output do not alias
/// under Rust's borrowing rules. Normals/tangents are not generated here.
pub fn deform_card(input: CardInput<'_>, cfg: CardConfig, scratch: &mut [Vec3], output: &mut [Vec3]) -> CardReport {
    let n = input.rest.len();
    let invalid = report(CardStatus::InvalidInput, 0.0, 0.0);
    if !valid_config(&cfg) || !(3..=MAX_CARD_VERTICES).contains(&n) ||
        input.triangles.is_empty() || input.triangles.len() > MAX_CARD_TRIANGLES ||
        scratch.len() != n || output.len() != n || input.bindings.len() != n ||
        input.rest.iter().any(|&v| !bounded(v)) ||
        input.guide_displacements.is_empty() || input.guide_displacements.len() > MAX_CARD_VERTICES ||
        input.guide_displacements.iter().any(|&v| !bounded(v)) ||
        input.triangles.iter().any(|t| t.iter().any(|&i| i >= n)) ||
        input.bindings.iter().any(|b| {
            b.guide_a >= input.guide_displacements.len() || b.guide_b >= input.guide_displacements.len() ||
                !b.t.is_finite() || !(0.0..=1.0).contains(&b.t) ||
                !b.mobility.is_finite() || !(0.0..=1.0).contains(&b.mobility)
        }) { return invalid; }
    if let CrossingContext::PeerSweptBounds(peers) = input.crossing {
        if peers.len() > MAX_PEER_BOUNDS || peers.iter().any(|b| !b.valid()) { return invalid; }
    }
    let fallback = |status, out: &mut [Vec3]| {
        out.copy_from_slice(input.rest);
        report(status, 0.0, 0.0)
    };
    if input.flags.rigid { return fallback(CardStatus::Rigid, output); }
    if input.flags.shape_uncertain || input.triangles.iter().any(|&t| !triangle_rest_valid(input.rest, t)) {
        return fallback(CardStatus::ShapeUncertain, output);
    }
    // Every emitted vertex must belong to checked topology. Otherwise geometry
    // outside the checked card can warp silently. Bounded fixed-size bitset.
    let mut connected = [false; MAX_CARD_VERTICES];
    for t in input.triangles { for &i in t { connected[i] = true; } }
    if connected[..n].iter().any(|&used| !used) { return fallback(CardStatus::ShapeUncertain, output); }
    for (i,b) in input.bindings.iter().enumerate() {
        scratch[i] = (input.guide_displacements[b.guide_a] * (1.0 - b.t)
            + input.guide_displacements[b.guide_b] * b.t) * b.mobility;
        if !bounded(scratch[i]) { return invalid; }
    }
    if scratch.iter().all(|d| *d == Vec3::ZERO) {
        output.copy_from_slice(input.rest);
        return report(CardStatus::Applied, 1.0, 0.0);
    }
    // Reverse triangle inequality bounds the change of *every* edge magnitude:
    // | |e+alpha*d| - |e| | <= alpha*|d|. Use minimum across the card.
    let mut alpha = 1.0_f32;
    for &t in input.triangles {
        for (i,j) in edges(t) {
            let d = (scratch[i] - scratch[j]).length();
            if d > 0.0 {
                alpha = alpha.min(cfg.max_edge_strain * (input.rest[i] - input.rest[j]).length() / d);
            }
        }
    }
    if alpha < cfg.min_attenuation { return fallback(CardStatus::ExcessiveStrain, output); }
    let mut max_strain = None;
    // Bound attempts and preserve a single alpha for all vertices.
    for _ in 0..16 {
        if alpha < cfg.min_attenuation { break; }
        max_strain = candidate_shape(&input, scratch, alpha, &cfg);
        if max_strain.is_some() { break; }
        alpha *= 0.5;
    }
    let Some(max_strain) = max_strain else { return fallback(CardStatus::ShapeUncertain, output); };
    if crossing_possible(&input, scratch, alpha, &cfg) {
        return fallback(CardStatus::CrossingUncertain, output);
    }
    for (i,p) in output.iter_mut().enumerate() {
        *p = candidate(input.rest, scratch, i, alpha);
    }
    report(if alpha < 1.0 { CardStatus::Attenuated } else { CardStatus::Applied }, alpha, max_strain)
}

#[cfg(test)]
mod tests {
    use super::*;
    const REST: [Vec3; 4] = [
        Vec3::new(0.0,0.0,0.0), Vec3::new(0.0005,0.0,0.0),
        Vec3::new(0.0,0.0,-0.1), Vec3::new(0.0005,0.0,-0.1),
    ];
    const TRI: [[usize; 3]; 2] = [[0,1,2],[1,3,2]];
    const BINDINGS: [CardBinding; 4] = [
        CardBinding { guide_a:0,guide_b:1,t:0.0,mobility:0.0 },
        CardBinding { guide_a:0,guide_b:1,t:0.0,mobility:0.0 },
        CardBinding { guide_a:0,guide_b:1,t:1.0,mobility:1.0 },
        CardBinding { guide_a:0,guide_b:1,t:1.0,mobility:1.0 },
    ];
    fn input(d: &[Vec3]) -> CardInput<'_> {
        CardInput { rest:&REST, triangles:&TRI, bindings:&BINDINGS, guide_displacements:d,
            flags:CardFlags::default(), crossing:CrossingContext::NoPeers }
    }
    fn run(i: CardInput<'_>) -> (CardReport, [Vec3;4]) {
        let mut out = [Vec3::new(4.0,4.0,4.0);4];
        let mut scratch = [Vec3::ZERO;4];
        let result = deform_card(i, CardConfig::default(), &mut scratch, &mut out);
        (result,out)
    }
    #[test]
    fn thin_flat_card_keeps_width_root_anchor_and_topology() {
        let d = [Vec3::ZERO, Vec3::new(0.0,0.002,0.0)];
        let (r,out) = run(input(&d));
        assert_eq!(r.status,CardStatus::Applied);
        assert_eq!(&out[..2],&REST[..2]);
        assert_eq!(out[2],REST[2]+d[1]);
        assert_eq!(out[3],REST[3]+d[1]);
        assert!(((out[3]-out[2]).length()-0.0005).abs()<1.0e-7);
        assert_eq!(TRI,[[0,1,2],[1,3,2]]);
    }
    #[test]
    fn stretch_attenuates_coherently_and_rejects_unusable_weight() {
        let d = [Vec3::ZERO,Vec3::new(0.0,0.0,-0.1)];
        let (r,out) = run(input(&d));
        assert_eq!(r.status,CardStatus::Attenuated);
        assert!(r.attenuation>0.02 && r.attenuation<=0.08);
        assert!(r.max_edge_strain<=0.08);
        assert_eq!(out[2],REST[2]+d[1]*r.attenuation);
        assert_eq!(out[3],REST[3]+d[1]*r.attenuation);
        let huge=[Vec3::ZERO,Vec3::new(0.0,0.0,-1000.0)];
        let (r,out)=run(input(&huge));
        assert_eq!(r.status,CardStatus::ExcessiveStrain);
        assert_eq!(out,REST);
    }
    #[test]
    fn unknown_peer_and_overlap_fall_back_while_separated_peer_allows() {
        let d=[Vec3::ZERO,Vec3::new(0.0,0.002,0.0)];
        let mut i=input(&d);
        i.crossing=CrossingContext::Unknown;
        assert_eq!(run(i),(report(CardStatus::CrossingUncertain,0.0,0.0),REST));
        let near=[CardBounds{min:Vec3::new(-0.001,0.001,-0.09),max:Vec3::new(0.001,0.0015,-0.08)}];
        i.crossing=CrossingContext::PeerSweptBounds(&near);
        assert_eq!(run(i),(report(CardStatus::CrossingUncertain,0.0,0.0),REST));
        let far=[CardBounds{min:Vec3::new(2.0,2.0,2.0),max:Vec3::new(3.0,3.0,3.0)}];
        i.crossing=CrossingContext::PeerSweptBounds(&far);
        assert_eq!(run(i).0.status,CardStatus::Applied);
    }
    #[test]
    fn rigid_uncertain_and_degenerate_cards_preserve_rest() {
        let d=[Vec3::ZERO,Vec3::new(0.0,0.002,0.0)];
        let mut i=input(&d);
        i.flags.rigid=true;
        assert_eq!(run(i),(report(CardStatus::Rigid,0.0,0.0),REST));
        i.flags.rigid=false; i.flags.shape_uncertain=true;
        assert_eq!(run(i),(report(CardStatus::ShapeUncertain,0.0,0.0),REST));
        i.flags.shape_uncertain=false;
        let degenerate=[[0,0,2],[1,3,2]];
        i.triangles=&degenerate;
        assert_eq!(run(i),(report(CardStatus::ShapeUncertain,0.0,0.0),REST));
    }
    #[test]
    fn nonadjacent_swept_triangle_overlap_is_uncertain() {
        let rest = [
            Vec3::new(0.0,0.0,0.0), Vec3::new(0.01,0.0,0.0), Vec3::new(0.0,0.0,-0.1),
            Vec3::new(0.0,0.001,0.0), Vec3::new(0.01,0.001,0.0), Vec3::new(0.0,0.001,-0.1),
        ];
        let tris = [[0,1,2],[3,4,5]];
        let bound = CardBinding{guide_a:0,guide_b:0,t:0.0,mobility:1.0};
        let pinned = CardBinding{mobility:0.0,..bound};
        let bindings=[bound,bound,bound,pinned,pinned,pinned];
        let delta=[Vec3::new(0.0,0.002,0.0)];
        let i=CardInput{rest:&rest,triangles:&tris,bindings:&bindings,guide_displacements:&delta,
            flags:CardFlags::default(),crossing:CrossingContext::NoPeers};
        let mut scratch=[Vec3::ZERO;6];let mut output=[Vec3::ZERO;6];
        let r=deform_card(i,CardConfig::default(),&mut scratch,&mut output);
        assert_eq!(r.status,CardStatus::CrossingUncertain);
        assert_eq!(output,rest);
    }
    #[test]
    fn invalid_card_does_not_touch_output() {
        let d=[Vec3::ZERO,Vec3::new(f32::NAN,0.0,0.0)];
        let (r,out)=run(input(&d));
        assert_eq!(r.status,CardStatus::InvalidInput);
        assert_eq!(out,[Vec3::new(4.0,4.0,4.0);4]);
        let good=[Vec3::ZERO,Vec3::new(0.0,0.002,0.0)];
        let mut i=input(&good);
        let bad=[[0,1,9]];
        i.triangles=&bad;
        assert_eq!(run(i).0.status,CardStatus::InvalidInput);
    }
}
