//! Posed, two-sided triangle contact. Build once per topology on a worker.
//! A projection is a proposal. Always recheck the entire realized stream.
use crate::{
    contact::ContactConfig,
    mesh_contact::{
        MeshContactError as Error, MeshContactEvidence, MeshContactLimits, MeshContactReport,
    },
    native_draw::{DrawIdentity, FullMeshContactCertificate},
    runtime::CompletedFrame,
    solver::Vec3,
};

/// Crossing-free motion cannot identify the intended side of a garment.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceEvidence {
    pub mesh: MeshContactEvidence,
    pub previous_side_verified: bool,
}

const PAD: f64 = 1e-8;
type Tri = [u32; 3];
fn valid(v: Vec3) -> bool {
    v.finite() && v.x.abs().max(v.y.abs()).max(v.z.abs()) <= 1e6
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct D([f64; 3]);
impl From<Vec3> for D {
    fn from(v: Vec3) -> Self {
        Self([v.x as f64, v.y as f64, v.z as f64])
    }
}
impl D {
    fn round(self) -> Vec3 {
        Vec3::new(self.0[0] as f32, self.0[1] as f32, self.0[2] as f32)
    }
    fn add(self, r: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + r.0[i]))
    }
    fn sub(self, r: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - r.0[i]))
    }
    fn scale(self, f: f64) -> Self {
        Self(self.0.map(|a| a * f))
    }
    fn dot(self, r: Self) -> f64 {
        self.0[0] * r.0[0] + self.0[1] * r.0[1] + self.0[2] * r.0[2]
    }
    fn cross(self, r: Self) -> Self {
        let [x, y, z] = self.0;
        let [u, v, w] = r.0;
        Self([y * w - z * v, z * u - x * w, x * v - y * u])
    }
    fn len2(self) -> f64 {
        self.dot(self)
    }
    fn lerp(self, r: Self, t: f64) -> Self {
        self.add(r.sub(self).scale(t))
    }
}
type Face = [D; 3];
#[derive(Clone, Copy, Debug)]
struct Sweep {
    a: Face,
    b: Face,
}
impl Sweep {
    fn at(self, t: f64) -> Face {
        std::array::from_fn(|i| self.a[i].lerp(self.b[i], t))
    }
    fn part(self, lo: f64, hi: f64) -> Self {
        Self {
            a: self.at(lo),
            b: self.at(hi),
        }
    }
    fn point(a: Vec3, b: Vec3) -> Self {
        Self {
            a: [a.into(); 3],
            b: [b.into(); 3],
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: D,
    max: D,
}
impl Bounds {
    fn from(s: Sweep) -> Self {
        let mut b = Self {
            min: s.a[0],
            max: s.a[0],
        };
        for p in s.a.into_iter().chain(s.b) {
            for i in 0..3 {
                b.min.0[i] = b.min.0[i].min(p.0[i]);
                b.max.0[i] = b.max.0[i].max(p.0[i]);
            }
        }
        b
    }
    // Linear swept segment bounds: extrema occur at one of four endpoints.
    // Avoid constructing duplicate degenerate-triangle vertices on a clear path.
    fn segment(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Self {
        Self {
            min: D([a.x.min(b.x).min(c.x).min(d.x) as f64,
                    a.y.min(b.y).min(c.y).min(d.y) as f64,
                    a.z.min(b.z).min(c.z).min(d.z) as f64]),
            max: D([a.x.max(b.x).max(c.x).max(d.x) as f64,
                    a.y.max(b.y).max(c.y).max(d.y) as f64,
                    a.z.max(b.z).max(c.z).max(d.z) as f64]),
        }
    }
    fn union(self, r: Self) -> Self {
        Self {
            min: D(std::array::from_fn(|i| self.min.0[i].min(r.min.0[i]))),
            max: D(std::array::from_fn(|i| self.max.0[i].max(r.max.0[i]))),
        }
    }
    fn overlaps(self, r: Self, gap: f64) -> bool {
        (0..3).all(|i| self.min.0[i] <= r.max.0[i] + gap && r.min.0[i] <= self.max.0[i] + gap)
    }
}
#[derive(Debug)]
struct Node {
    bounds: Bounds,
    escape: usize,
    face: Option<Tri>,
}
/// Stackless preorder BVH. No sorting or allocation on refit.
#[derive(Debug)]
pub struct SurfaceBvh {
    nodes: Vec<Node>,
    previous: Vec<Vec3>,
    current: Vec<Vec3>,
    topology: u64,
    generations: Option<(u64, u64)>,
}
fn sweep(t: Tri, previous: &[Vec3], current: &[Vec3]) -> Sweep {
    Sweep {
        a: t.map(|i| previous[i as usize].into()),
        b: t.map(|i| current[i as usize].into()),
    }
}
fn partition(nodes: &mut Vec<Node>, faces: &mut [Tri], positions: &[Vec3], ordered: bool) {
    let idx = nodes.len();
    let bounds = Bounds::from(sweep(faces[0], positions, positions));
    nodes.push(Node {
        bounds,
        escape: idx + 1,
        face: Some(faces[0]),
    });
    if faces.len() == 1 {
        return;
    }
    let mid = faces.len() / 2;
    if !ordered {
        let span = faces.iter().skip(1).fold(bounds, |b, &f| {
            b.union(Bounds::from(sweep(f, positions, positions)))
        });
        let size = span.max.sub(span.min);
        let axis = (0..3)
            .max_by(|&i, &j| size.0[i].total_cmp(&size.0[j]))
            .unwrap();
        let center = |f: &Tri| {
            f.iter()
                .map(|&i| D::from(positions[i as usize]).0[axis])
                .sum::<f64>()
        };
        faces.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)).then(a.cmp(b)));
    }
    let (l, r) = faces.split_at_mut(mid);
    partition(nodes, l, positions, ordered);
    let right = nodes.len();
    partition(nodes, r, positions, ordered);
    nodes[idx] = Node {
        bounds: nodes[idx + 1].bounds.union(nodes[right].bounds),
        escape: nodes.len(),
        face: None,
    };
}
impl SurfaceBvh {
    pub fn build(
        triangles: &[Tri],
        positions: &[Vec3],
        topology_generation: u64,
    ) -> Result<Self, Error> {
        Self::build_tree(triangles, positions, topology_generation, false)
    }
    /// Restore the exact leaf order even when the capture starts after the
    /// initial build pose. This preserves contact accumulation and budgets.
    pub fn from_captured_order(
        triangles: &[Tri],
        positions: &[Vec3],
        topology_generation: u64,
    ) -> Result<Self, Error> {
        Self::build_tree(triangles, positions, topology_generation, true)
    }
    fn build_tree(
        triangles: &[Tri],
        positions: &[Vec3],
        topology_generation: u64,
        ordered: bool,
    ) -> Result<Self, Error> {
        if topology_generation == 0
            || positions.is_empty()
            || triangles.is_empty()
            || positions.len() > 1_000_000
            || triangles.len() > 2_000_000
            || !positions.iter().copied().all(valid)
            || triangles
                .iter()
                .flatten()
                .any(|&i| i as usize >= positions.len())
        {
            return Err(Error::Invalid);
        }
        let mut nodes = Vec::with_capacity(triangles.len() * 2 - 1);
        partition(&mut nodes, &mut triangles.to_vec(), positions, ordered);
        Ok(Self {
            nodes,
            previous: positions.to_vec(),
            current: positions.to_vec(),
            topology: topology_generation,
            generations: None,
        })
    }
    pub fn triangle_count(&self) -> usize {
        self.nodes.len().div_ceil(2)
    }

    /// Borrow a validated interval for private replay in BVH traversal order.
    /// Invalidated poses have no capture.
    #[allow(clippy::type_complexity)]
    pub fn captured_motion(
        &self,
    ) -> Option<(
        u64,
        u64,
        u64,
        &[Vec3],
        &[Vec3],
        impl Iterator<Item = [u32; 3]> + '_,
    )> {
        let (a, b) = self.generations?;
        Some((
            self.topology,
            a,
            b,
            &self.previous,
            &self.current,
            self.nodes.iter().filter_map(|n| n.face),
        ))
    }

    /// Failed updates revoke previous qualifications.
    pub fn refit(
        &mut self,
        previous: &[Vec3],
        current: &[Vec3],
        topology_generation: u64,
        previous_collider_generation: u64,
        current_collider_generation: u64,
    ) -> Result<(), Error> {
        self.generations = None;
        if topology_generation != self.topology
            || previous_collider_generation == 0
            || current_collider_generation == 0
        {
            return Err(Error::Evidence);
        }
        if previous.len() != self.previous.len()
            || current.len() != self.current.len()
            || !previous.iter().chain(current).copied().all(valid)
        {
            return Err(Error::Invalid);
        }
        self.previous.copy_from_slice(previous);
        self.current.copy_from_slice(current);
        for i in (0..self.nodes.len()).rev() {
            self.nodes[i].bounds = if let Some(t) = self.nodes[i].face {
                Bounds::from(sweep(t, previous, current))
            } else {
                let left = &self.nodes[i + 1];
                left.bounds.union(self.nodes[left.escape].bounds)
            };
        }
        self.generations = Some((previous_collider_generation, current_collider_generation));
        Ok(())
    }
    fn visit(
        &self,
        b: Bounds,
        gap: f64,
        budget: &mut Budget,
        mut test: impl FnMut(Sweep, &mut Budget) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut i = 0;
        while i < self.nodes.len() {
            budget.tick()?;
            let n = &self.nodes[i];
            if !n.bounds.overlaps(b, gap) {
                i = n.escape;
                continue;
            }
            if let Some(t) = n.face {
                test(sweep(t, &self.previous, &self.current), budget)?
            }
            i += 1;
        }
        Ok(())
    }
}

struct Budget {
    used: u32,
    limit: u32,
}
impl Budget {
    fn tick(&mut self) -> Result<(), Error> {
        if self.used >= self.limit {
            return Err(Error::Budget);
        }
        self.used += 1;
        Ok(())
    }
}
fn check_surfaces(s: &[SurfaceBvh]) -> Result<(u64, u64), Error> {
    let g = s
        .first()
        .and_then(|b| b.generations)
        .ok_or(Error::Evidence)?;
    if s.iter().any(|b| b.generations != Some(g)) {
        return Err(Error::Evidence);
    }
    Ok(g)
}
fn budget(l: MeshContactLimits) -> Result<Budget, Error> {
    if !l.clearance.is_finite() || l.clearance < 0. || l.max_checks == 0 || l.max_time_depth > 20 {
        return Err(Error::Invalid);
    }
    Ok(Budget {
        used: 0,
        limit: l.max_checks,
    })
}

fn edges(f: Face) -> Face {
    std::array::from_fn(|i| f[(i + 1) % 3].sub(f[i]))
}
fn normal(f: Face) -> D {
    f[1].sub(f[0]).cross(f[2].sub(f[0]))
}

// Barycentric coordinates for interpolating surface velocity.
// Degenerate triangles still carry edges and vertices.
fn closest(p: D, f: Face) -> (D, [f64; 3]) {
    let n = normal(f);
    let nn = n.len2();
    if nn > 0. {
        let d = p.sub(f[0]);
        let u = d.cross(f[2].sub(f[0])).dot(n) / nn;
        let v = f[1].sub(f[0]).cross(d).dot(n) / nn;
        let w = 1. - u - v;
        if u >= 0. && v >= 0. && w >= 0. {
            return (p.sub(n.scale(d.dot(n) / nn)), [w, u, v]);
        }
    }
    let mut best = (f[0], [1., 0., 0.]);
    let mut dist = p.sub(f[0]).len2();
    for (i, e) in edges(f).into_iter().enumerate() {
        if e.len2() == 0. {
            continue;
        }
        let t = (p.sub(f[i]).dot(e) / e.len2()).clamp(0., 1.);
        let q = f[i].add(e.scale(t));
        let d = p.sub(q).len2();
        if d < dist {
            dist = d;
            best = (q, [0.; 3]);
            best.1[i] = 1. - t;
            best.1[(i + 1) % 3] = t;
        }
    }
    best
}

// A fixed projection axis must separate every vertex pair by the requested
// margin at BOTH interval endpoints in the SAME direction. Every projected
// pair difference is affine in time, covering all intermediate triangle
// points. Midpoint axes are proposals only, never sampled proof.
fn separated(a: Sweep, b: Sweep, gap: f64) -> bool {
    let separates = |n: D| {
        let len = n.len2().sqrt();
        if len < 1e-30 {
            return false;
        }
        let axis = n.scale(1. / len);
        let range = |f: Face| {
            let [x, y, z] = f.map(|v| v.dot(axis));
            (x.min(y).min(z), x.max(y).max(z))
        };
        let (al, ah) = range(a.a);
        let (bl, bh) = range(b.a);
        if al <= bh + gap && bl <= ah + gap {
            return false;
        }
        let (cl, ch) = range(a.b);
        let (dl, dh) = range(b.b);
        (al > bh + gap && cl > dh + gap) || (bl > ah + gap && dl > ch + gap)
    };
    let p = a.at(0.5);
    let q = b.at(0.5);
    if separates(normal(p)) || separates(normal(q)) {
        return true;
    }
    let ep = edges(p);
    let eq = edges(q);
    if ep
        .iter()
        .any(|&x| eq.iter().any(|&y| separates(x.cross(y))))
    {
        return true;
    }
    p.iter().any(|&x| separates(x.sub(closest(x, q).0)))
        || q.iter().any(|&x| separates(x.sub(closest(x, p).0)))
}

// Cheap segment-only axis proposal for the clear broadphase-overlap case.
// A successful axis proves exactly the same endpoint inequalities as
// separated(); a failed proposal always falls back to the full verifier.
fn segment_axis_clear(a: Sweep, b: Sweep, gap:f64) -> bool {
    let p=a.at(0.5);let q=b.at(0.5);let e=p[1].sub(p[0]);
    let stationary = a.a == a.b && b.a == b.b;
    let proof = |n:D| {
        let len=n.len2().sqrt();if len<1e-30{return false;}
        let n=n.scale(1./len);
        let ranges=|p:Face,q:Face|{
            let x=p[0].dot(n);let y=p[1].dot(n);
            let [r,s,t]=q.map(|v|v.dot(n));
            (x.min(y),x.max(y),r.min(s).min(t),r.max(s).max(t))
        };
        let (al,ah,bl,bh)=ranges(a.a,b.a);
        let above=al>bh+gap;let below=bl>ah+gap;
        if stationary{return above||below;}
        if !above&&!below{return false;}
        let (cl,ch,dl,dh)=ranges(a.b,b.b);
        (above&&cl>dh+gap)||(below&&dl>ch+gap)
    };
    proof(normal(q))||edges(q).into_iter().any(|edge|proof(e.cross(edge)))
}

// Earliest interval that could not be certified. Never accept exhaustion.
fn encounter(
    a: Sweep,
    b: Sweep,
    gap: f64,
    depth: u8,
    budget: &mut Budget,
) -> Result<Option<f64>, Error> {
    budget.tick()?;
    if !Bounds::from(a).overlaps(Bounds::from(b), gap) || separated(a, b, gap) {
        return Ok(None);
    }
    if depth == 0 || (a.a == a.b && b.a == b.b) {
        return Ok(Some(0.));
    }
    if let Some(t) = encounter(a.part(0., 0.5), b.part(0., 0.5), gap, depth - 1, budget)? {
        return Ok(Some(t * 0.5));
    }
    Ok(encounter(a.part(0.5, 1.), b.part(0.5, 1.), gap, depth - 1, budget)?.map(|t| 0.5 + t * 0.5))
}

/// Verify every triangle and every vertex (including unindexed vertices).
/// Supply all colliders, each actual topology and a qualified initial side.
/// Call for each linear interval on curved paths.
pub fn certify_surface_contact(
    draw: DrawIdentity,
    previous: &CompletedFrame,
    current: &CompletedFrame,
    triangles: &[Tri],
    surfaces: &[SurfaceBvh],
    evidence: SurfaceEvidence,
    limits: MeshContactLimits,
) -> Result<MeshContactReport, Error> {
    let mut checks = budget(limits)?;
    let e = evidence.mesh;
    if !evidence.previous_side_verified
        || !e.exact_previous_and_current_realized_mesh
        || !e.exact_indexed_triangle_list
        || !e.same_verified_coordinate_space
        || !e.complete_relevant_collider_set
        || !e.linear_motion_samples_verified
        || e.collider_count != surfaces.len()
        || e.previous_collider_generation != previous.collider_generation
        || e.current_collider_generation != current.collider_generation
        || check_surfaces(surfaces)? != (previous.collider_generation, current.collider_generation)
    {
        return Err(Error::Evidence);
    }
    let n = current.positions.len();
    if !draw.valid()
        || previous.key != current.key
        || current.key != draw.hair
        || previous.topology_generation != current.topology_generation
        || current.topology_generation != draw.topology_generation
        || previous.pose_generation == 0
        || current.pose_generation != draw.pose_generation
        || current.collider_generation != draw.collider_generation
        || previous.tick >= current.tick
        || previous.positions.len() != n
        || n != draw.vertex_count as usize
        || n > 250_000
        || triangles.len() > 500_000
        || triangles.len() * 3 != draw.args.index_count as usize
        || !previous
            .positions
            .iter()
            .chain(current.positions.iter())
            .copied()
            .all(valid)
        || triangles.iter().flatten().any(|&i| i as usize >= n)
    {
        return Err(Error::Invalid);
    }
    let gap = limits.clearance as f64 + PAD;
    for tri in (0..n)
        .map(|i| [i as u32; 3])
        .chain(triangles.iter().copied())
    {
        let hair = sweep(tri, &previous.positions, &current.positions);
        let bounds = Bounds::from(hair);
        for surface in surfaces {
            surface.visit(bounds, gap, &mut checks, |face, c| {
                if encounter(hair, face, gap, limits.max_time_depth, c)?.is_some() {
                    return Err(Error::Unresolved);
                }
                Ok(())
            })?;
        }
    }
    Ok(MeshContactReport {
        checks: checks.used,
        certificate: FullMeshContactCertificate {
            hair: draw.hair,
            pose_generation: draw.pose_generation,
            topology_generation: draw.topology_generation,
            collider_generation: draw.collider_generation,
            frame_tick: current.tick,
            vertex_count: draw.vertex_count,
            index_count: draw.args.index_count,
            every_displaced_vertex_and_face_verified: true,
            every_relevant_current_collider_verified: true,
            no_disallowed_penetration: true,
        },
    })
}

/// One combined proof when a collision set uses both posed triangles and
/// qualified analytic shapes. Count each refitted surface and capsule once.
/// Neither subset can authorize a draw by itself. Share the total budget.
#[allow(clippy::too_many_arguments)]
pub fn certify_mixed_contact(
    draw: DrawIdentity,
    previous: &CompletedFrame,
    current: &CompletedFrame,
    triangles: &[Tri],
    surfaces: &[SurfaceBvh],
    capsules: &[crate::capsule::Capsule],
    evidence: SurfaceEvidence,
    limits: MeshContactLimits,
) -> Result<MeshContactReport, Error> {
    if surfaces.is_empty()
        || capsules.is_empty()
        || surfaces.len().checked_add(capsules.len()) != Some(evidence.mesh.collider_count)
    {
        return Err(Error::Evidence);
    }
    let mut posed = evidence;
    posed.mesh.collider_count = surfaces.len();
    let mut full =
        certify_surface_contact(draw, previous, current, triangles, surfaces, posed, limits)?;
    if full.checks >= limits.max_checks {
        return Err(Error::Budget);
    }
    let analytic = crate::mesh_contact::certify_mesh_contact(
        draw,
        previous,
        current,
        triangles,
        capsules,
        MeshContactEvidence {
            collider_count: capsules.len(),
            ..evidence.mesh
        },
        MeshContactLimits {
            max_checks: limits.max_checks - full.checks,
            ..limits
        },
    )?;
    if analytic.certificate != full.certificate {
        return Err(Error::Evidence);
    }
    full.checks += analytic.checks;
    Ok(full)
}

fn step_interval(
    surfaces: &[SurfaceBvh],
    index: usize,
    total: usize,
    x: &[Vec3],
    y: &[Vec3],
) -> Result<(f64, f64), Error> {
    check_surfaces(surfaces)?;
    if index >= total
        || total > u32::MAX as usize
        || x.len() != y.len()
        || !(2..=4096).contains(&x.len())
        || !x.iter().chain(y).copied().all(valid)
    {
        return Err(Error::Invalid);
    }
    Ok((
        index as f64 / total as f64,
        (index + 1) as f64 / total as f64,
    ))
}

/// Apply to the solver's private scratch only. Reject the entire step on
/// error. Leave roots unchanged. Recheck every revised path after projecting.
pub fn project_surface_step(
    surfaces: &[SurfaceBvh],
    limits: MeshContactLimits,
    substep_index: usize,
    total_substeps: usize,
    previous: &[Vec3],
    candidate: &mut [Vec3],
) -> Result<u32, Error> {
    let (lo, hi) = step_interval(surfaces, substep_index, total_substeps, previous, candidate)?;
    let mut checks = budget(limits)?;
    let gap = limits.clearance as f64 + PAD;
    // Fast path: the stronger whole-segment certificate subsumes the
    // former point checks in a clear frame. Only run correction on contact.
    let mut needs_projection = false;
    'segments: for i in 1..candidate.len() {
        let bounds = Bounds::segment(previous[i-1],previous[i],candidate[i-1],candidate[i]);
        for surface in surfaces {
            let r = surface.visit(bounds, gap, &mut checks, |face, c| {
                let segment = Sweep {
                    a: [previous[i-1].into(), previous[i].into(), previous[i].into()],
                    b: [candidate[i-1].into(), candidate[i].into(), candidate[i].into()],
                };
                let face=face.part(lo,hi);
                if segment_axis_clear(segment,face,gap) { c.tick()?; return Ok(()); }
                if encounter(segment,face,gap,limits.max_time_depth,c)?.is_some() {
                    return Err(Error::Unresolved);
                }
                Ok(())
            });
            match r {
                Ok(()) => (),
                Err(Error::Unresolved) => { needs_projection = true; break 'segments; },
                Err(e) => return Err(e),
            }
        }
    }
    if !needs_projection { return Ok(checks.used); }
    for (&start, end) in previous.iter().zip(candidate.iter_mut()).skip(1) {
        for pass in 0..=8 {
            let point = Sweep::point(start, *end);
            let bounds = Bounds::from(point);
            let mut hit = None;
            for surface in surfaces {
                surface.visit(bounds, gap, &mut checks, |s, c| {
                    let face = s.part(lo, hi);
                    if let Some(t) = encounter(point, face, gap, limits.max_time_depth, c)? {
                        if hit.is_none_or(|(old, _)| t < old) {
                            hit = Some((t, face))
                        }
                    }
                    Ok(())
                })?;
            }
            let Some((t, f)) = hit else { break };
            if pass == 8 {
                return Err(Error::Unresolved);
            }
            let p = point.at(t)[0];
            let offset = p.sub(closest(p, f.at(t)).0);
            let dist = offset.len2().sqrt();
            if dist <= PAD {
                return Err(Error::Unresolved);
            }
            let axis = offset.scale(1. / dist);
            // Support half-space for the impacted triangle. No tangential correction.
            // A small guard covers the f32 output conversion, not a collider shell.
            let q = point.b[0];
            let eps = (q.len2().sqrt() * f32::EPSILON as f64).max(4. * PAD);
            let push =
                f.b.map(|v| v.sub(q).dot(axis))
                    .into_iter()
                    .fold(f64::NEG_INFINITY, f64::max)
                    + gap
                    + eps;
            if push <= 0. {
                return Err(Error::Unresolved);
            }
            let next = q.add(axis.scale(push)).round();
            if !valid(next) || *end == next {
                return Err(Error::Unresolved);
            }
            *end = next;
        }
    }
    // Point paths alone miss face crossings between two clear guide nodes.
    // Each segment is a degenerate triangle, so the same conservative swept
    // test covers the complete segment throughout the interval. Recheck all
    // segments after any correction: its neighbor may have moved too.
    for pass in 0..=8 {
        let mut changed = false;
        for i in 1..candidate.len() {
            let seg = Sweep {
                a: [previous[i-1].into(), previous[i].into(), previous[i].into()],
                b: [candidate[i-1].into(), candidate[i].into(), candidate[i].into()],
            };
            let mut hit = None;
            for surface in surfaces {
                surface.visit(Bounds::from(seg), gap, &mut checks, |s, c| {
                    let face = s.part(lo, hi);
                    if let Some(t) = encounter(seg, face, gap, limits.max_time_depth, c)? {
                        if hit.is_none_or(|(old, _)| t < old) { hit = Some((t, face)); }
                    }
                    Ok(())
                })?;
            }
            let Some((t, face)) = hit else { continue };
            if pass == 8 { return Err(Error::Unresolved); }
            let [u, v] = segment_support(seg, face, t, gap, i == 1).ok_or(Error::Unresolved)?;
            if !valid(u) || !valid(v) || (u == candidate[i-1] && v == candidate[i]) {
                return Err(Error::Unresolved);
            }
            candidate[i-1] = u;
            candidate[i] = v;
            changed = true;
        }
        if !changed { return Ok(checks.used); }
    }
    Err(Error::Unresolved)
}

// Find a support axis separating the old segment from the old triangle.
// Project the candidate into that same half-space at the current pose.
// The support inequalities then hold throughout a linear interval. Axes
// are proposals only; the full encounter test rechecks rounded positions.
fn segment_support(seg: Sweep, face: Sweep, t: f64, gap: f64, pinned: bool) -> Option<[Vec3; 2]> {
    let mut best: Option<(f64,[Vec3;2])> = None;
    let mut consider = |axis: D| {
        let l = axis.len2().sqrt();
        if l <= 1e-30 { return; }
        for sign in [-1., 1.] {
            let n = axis.scale(sign/l);
            let support = |f: Face| f.into_iter().map(|x| x.dot(n)).fold(f64::NEG_INFINITY,f64::max);
            let old = support(face.a);
            if seg.a[0].dot(n).min(seg.a[1].dot(n)) <= old + gap { continue; }
            let cur = support(face.b);
            let mut fixed = [seg.b[0].round(),seg.b[1].round()];
            let mut cost = 0.;
            let mut possible = true;
            for j in 0..2 {
                let p = seg.b[j];
                let eps = (p.len2().sqrt()*f32::EPSILON as f64).max(4.*PAD);
                let push = cur + gap + eps - p.dot(n);
                if push > 0. {
                    if pinned && j == 0 { possible = false; break; }
                    fixed[j] = p.add(n.scale(push)).round();
                    cost += push*push;
                }
            }
            if possible && cost > 0. && best.is_none_or(|(c,_)| cost < c) {
                best = Some((cost,fixed));
            }
        }
    };
    // Segment-triangle separating axes include face normal, edge cross
    // products and vertex/edge closest vectors (degenerate faces included).
    for time in [0.,t] {
        let a = seg.at(time);
        let f = face.at(time);
        let e = a[1].sub(a[0]);
        consider(normal(f));
        for edge in edges(f) { consider(e.cross(edge)); }
        for p in [a[0],a[1]] { consider(p.sub(closest(p,f).0)); }
        for p in f {
            let along = if e.len2() > 0. { p.sub(a[0]).dot(e)/e.len2() } else { 0. };
            consider(a[0].add(e.scale(along.clamp(0.,1.))).sub(p));
        }
    }
    best.map(|(_,x)|x)
}

/// Stabilize the solver's private Verlet history at projected contact.
/// Use actual barycentric surface motion and friction limited by normal load.
/// Receding contacts exert no impulse. An unresolved constraint rejects the step.
pub fn stabilize_surface_step(
    surfaces: &[SurfaceBvh],
    cfg: ContactConfig,
    substep_index: usize,
    total_substeps: usize,
    positions: &[Vec3],
    previous: &mut [Vec3],
    dt: f32,
) -> Result<u32, Error> {
    let (lo, hi) = step_interval(surfaces, substep_index, total_substeps, positions, previous)?;
    if !cfg.valid() || !dt.is_finite() || dt <= 0. {
        return Err(Error::Invalid);
    }
    let mut checks = Budget {
        used: 0,
        limit: cfg.max_pair_checks,
    };
    let gap = cfg.margin as f64 + cfg.contact_slop as f64 + PAD;
    for (&position, history) in positions.iter().zip(previous).skip(1) {
        let p = D::from(position);
        let original = D::from(*history);
        let bounds = Bounds::from(Sweep::point(position, position));
        for it in 0..=cfg.iterations {
            let mut moved = false;
            for surface in surfaces {
                surface.visit(bounds, gap, &mut checks, |s, _| {
                    let face = s.part(lo, hi);
                    let (q, w) = closest(p, face.b);
                    let off = p.sub(q);
                    let len = off.len2().sqrt();
                    if len > gap {
                        return Ok(());
                    }
                    if len <= PAD || len + (cfg.penetration_tolerance as f64) < cfg.margin as f64 {
                        return Err(Error::Penetration);
                    }
                    let axis = off.scale(1. / len);
                    let motion = (0..3).fold(D([0.; 3]), |sum, i| {
                        sum.add(face.b[i].sub(face.a[i]).scale(w[i]))
                    });
                    let prev = D::from(*history);
                    let relative = p.sub(prev).sub(motion);
                    let load = -relative.dot(axis);
                    if load <= cfg.velocity_tolerance as f64 * dt as f64 {
                        return Ok(());
                    }
                    if it == cfg.iterations {
                        return Err(Error::Unresolved);
                    }
                    let normal = axis.scale(load);
                    let tangent = relative.add(normal);
                    let speed = tangent.len2().sqrt();
                    let drag = if speed <= cfg.static_friction as f64 * load {
                        tangent
                    } else {
                        tangent.scale(cfg.dynamic_friction as f64 * load / speed)
                    };
                    let next = prev.sub(normal).add(drag).round();
                    if !valid(next)
                        || D::from(next).sub(original).len2().sqrt()
                            > cfg.max_velocity_change as f64 * dt as f64
                    {
                        return Err(Error::Unresolved);
                    }
                    *history = next;
                    moved = true;
                    Ok(())
                })?;
            }
            if !moved {
                break;
            }
        }
    }
    Ok(checks.used)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capsule::ProjectionConfig,
        native_draw::{DrawArguments, ResourceIdentity},
        runtime::HairIdentity,
        solver::{Config, DrivenGuide, SolverStyle, StylePhysics},
    };
    const V: fn(f32, f32, f32) -> Vec3 = Vec3::new;
    fn plane(x: f32) -> [Vec3; 3] {
        [V(x, -0.05, -0.24), V(x, 0.05, -0.24), V(x, 0., -0.16)]
    }
    fn hand(a: f32, b: f32) -> SurfaceBvh {
        let mut s = SurfaceBvh::build(&[[0, 1, 2]], &plane(a), 1).unwrap();
        s.refit(&plane(a), &plane(b), 1, 7, 8).unwrap();
        s
    }
    #[test]
    fn same_animation_changes_only_with_triangle_motion_and_rolls_back() {
        let z = Vec3::ZERO;
        let rest = vec![z, V(0., 0., -0.1), V(0., 0., -0.2)];
        let mut g = DrivenGuide::new(rest.clone(), 0).unwrap();
        let cfg = Config {
            gravity: 0.,
            dt: 1. / 60.,
            ..Config::default()
        };
        let style = StylePhysics::for_kind(SolverStyle::LongDrape);
        let p = ProjectionConfig::default();
        let limits = MeshContactLimits {
            clearance: p.margin,
            ..MeshContactLimits::default()
        };
        let run = |g: &mut DrivenGuide, s: &[SurfaceBvh], l| {
            g.step_with_contacts(
                z,
                z,
                z,
                &[],
                &cfg,
                &style,
                &p,
                |i, n, prev, x| project_surface_step(s, l, i, n, prev, x).is_ok(),
                |i, n, x, h, dt, c| stabilize_surface_step(s, c, i, n, x, h, dt).is_ok(),
            )
        };
        run(&mut g, &[hand(-0.006, -0.006)], limits).unwrap();
        assert_eq!(g.positions(), rest);
        assert!(run(
            &mut g,
            &[hand(-0.006, 0.003)],
            MeshContactLimits {
                max_checks: 1,
                ..limits
            }
        )
        .is_err());
        assert_eq!(g.positions(), rest);
        run(&mut g, &[hand(-0.006, 0.003)], limits).unwrap();
        assert_eq!(g.positions()[0], z);
        // The old point-only result x=0.006 left the neighboring segment
        // inside the clearance shell near the face edge. Check the physical
        // invariant, not that now-unsafe point-only golden coordinate.
        assert!(g.positions()[2].x >= 0.006 && g.positions()[2].x < 0.007,
            "{:?}", g.positions());
        let mut still = g.positions().to_vec();
        project_surface_step(&[hand(0.003,0.003)], limits, 0, 1, g.positions(), &mut still).unwrap();
        assert_eq!(still,g.positions());
        assert!(g.rollback());
        assert_eq!(g.positions(), rest);
    }
    #[test]
    fn contact_friction_follows_a_moving_surface_without_gluing_or_rebound() {
        let s = [hand(-0.005, 0.)];
        let cfg = ContactConfig::default();
        let p = [Vec3::ZERO, V(0.003, 0., -0.2)];
        let mut h = [p[0], V(0.003, -0.01, -0.2)];
        stabilize_surface_step(&s, cfg, 0, 1, &p, &mut h, 0.01).unwrap();
        let velocity = (p[1] - h[1]) / 0.01;
        assert!((velocity.x - 0.5).abs() < 1e-5);
        assert!((velocity.y - 0.86).abs() < 1e-5);
        let after = h;
        stabilize_surface_step(&s, cfg, 0, 1, &p, &mut h, 0.01).unwrap();
        assert_eq!(h, after);
        h[1].x -= 0.01;
        let away = h;
        stabilize_surface_step(&s, cfg, 0, 1, &p, &mut h, 0.01).unwrap();
        assert_eq!(h, away);
    }
    fn fixture() -> (
        DrawIdentity,
        CompletedFrame,
        CompletedFrame,
        SurfaceEvidence,
    ) {
        let hair = HairIdentity {
            sim: 1,
            mesh: 2,
            rig: 3,
            material: 4,
            outfit: 5,
            occult_form: 0,
            lot_generation: 1,
            device_generation: 1,
            instance_generation: 1,
            lod: 0,
        };
        let r = ResourceIdentity {
            handle: 1,
            generation: 1,
            device_generation: 1,
        };
        let d = DrawIdentity {
            hair,
            context_generation: 1,
            original_vertex: r,
            original_index: r,
            pipeline: r,
            pass_generation: 1,
            pose_generation: 2,
            topology_generation: 1,
            collider_generation: 8,
            vertex_count: 4,
            position_slot: 0,
            stride: 12,
            position_offset: 0,
            args: DrawArguments {
                index_count: 3,
                instance_count: 1,
                first_index: 0,
                vertex_offset: 0,
                first_instance: 0,
            },
        };
        let frame = |i| CompletedFrame {
            key: hair,
            tick: i,
            pose_generation: i,
            topology_generation: 1,
            collider_generation: i + 6,
            positions: Box::new([
                V(0., -1., -1.),
                V(0., 1., -1.),
                V(0., 0., 1.),
                V(0., 0., 2.),
            ]),
        };
        let e = SurfaceEvidence {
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
        (d, frame(1), frame(2), e)
    }
    #[test]
    fn face_interior_crossing_between_poses_tangent_and_unknown_layer_rejected() {
        let (d, a, b, e) = fixture();
        let test = |s, e, l| certify_surface_contact(d, &a, &b, &[[0, 1, 2]], &[s], e, l);
        let lim = MeshContactLimits::default();
        assert_eq!(test(hand(-0.4, 0.8), e, lim), Err(Error::Unresolved));
        assert_eq!(test(hand(-0.4, 0.), e, lim), Err(Error::Unresolved));
        assert_eq!(
            test(
                hand(-0.4, -0.1),
                SurfaceEvidence {
                    previous_side_verified: false,
                    ..e
                },
                lim
            ),
            Err(Error::Evidence)
        );
        assert_eq!(
            test(
                hand(-0.4, -0.1),
                e,
                MeshContactLimits {
                    max_checks: 1,
                    ..lim
                }
            ),
            Err(Error::Budget)
        );
        assert_eq!(
            test(hand(-0.4, -0.1), e, lim)
                .unwrap()
                .certificate
                .vertex_count,
            4
        );
    }
    #[test]
    fn mixed_certificate_cannot_ignore_either_subset_or_exceed_shared_budget() {
        let (d, a, b, mut e) = fixture();
        e.mesh.collider_count = 2;
        let test = |surface, x, budget| {
            let p = V(x, 0., 0.);
            let capsule = crate::capsule::Capsule {
                previous_a: p,
                previous_b: p,
                current_a: p,
                current_b: p,
                radius: 0.01,
            };
            certify_mixed_contact(
                d,
                &a,
                &b,
                &[[0, 1, 2]],
                &[surface],
                &[capsule],
                e,
                MeshContactLimits {
                    max_checks: budget,
                    ..MeshContactLimits::default()
                },
            )
        };
        let checks = test(hand(-1., -1.), 1., 100).unwrap().checks;
        assert_eq!(test(hand(-1., -1.), 1., checks - 1), Err(Error::Budget));
        assert!(test(hand(-1., -1.), 0., 100).is_err());
        assert_eq!(test(hand(-1., 1.), 1., 100), Err(Error::Unresolved));
    }
    #[test]
    fn refit_tracks_unindexed_hair_vertex_and_failed_update_invalidates_tree() {
        let (d, mut a, mut b, e) = fixture();
        a.positions[3] = V(1., 0., -0.2);
        b.positions[3] = a.positions[3];
        let test = |s: &SurfaceBvh| {
            certify_surface_contact(
                d,
                &a,
                &b,
                &[[0, 1, 2]],
                std::slice::from_ref(s),
                e,
                MeshContactLimits::default(),
            )
        };
        let posed = |x| [plane(4.), plane(x), plane(6.)].concat();
        let mut s = SurfaceBvh::build(&[[0, 1, 2], [3, 4, 5], [6, 7, 8]], &posed(2.), 4).unwrap();
        assert_eq!(test(&s), Err(Error::Evidence));
        s.refit(&posed(2.), &posed(1.5), 4, 7, 8).unwrap();
        let (topology, old, new, first, last, indices) = s.captured_motion().unwrap();
        assert_eq!((topology, old, new), (4, 7, 8));
        assert_eq!(first, posed(2.));
        assert_eq!(last, posed(1.5));
        let order = indices.collect::<Vec<_>>();
        assert_eq!(s.triangle_count(), 3);
        assert_eq!(order, [[3, 4, 5], [0, 1, 2], [6, 7, 8]]);
        let mut replay = SurfaceBvh::from_captured_order(&order, &posed(8.), topology).unwrap();
        replay.refit(first, last, topology, old, new).unwrap();
        assert_eq!(test(&s), test(&replay));
        assert_eq!(
            replay.captured_motion().unwrap().5.collect::<Vec<_>>(),
            order
        );
        test(&s).unwrap();
        s.refit(&posed(2.), &posed(0.5), 4, 7, 8).unwrap();
        assert_eq!(test(&s), Err(Error::Unresolved));
        s.refit(&posed(2.), &posed(1.5), 4, 8, 9).unwrap();
        assert_eq!(test(&s), Err(Error::Evidence));
        assert_eq!(
            s.refit(&posed(2.), &posed(f32::NAN), 4, 7, 8),
            Err(Error::Invalid)
        );
        assert!(s.captured_motion().is_none());
        assert_eq!(test(&s), Err(Error::Evidence));
    }
}
#[cfg(test)]
mod parent_review_regression {
 use super::*;
 use std::{alloc::{GlobalAlloc, Layout, System}, cell::Cell};
 thread_local! { static ALLOCS: Cell<Option<usize>> = const { Cell::new(None) }; }
 struct Counting;
 #[global_allocator] static COUNTER: Counting = Counting;
 unsafe impl GlobalAlloc for Counting {
   unsafe fn alloc(&self,l:Layout)->*mut u8 { ALLOCS.with(|c| if let Some(n)=c.get(){c.set(Some(n+1));}); unsafe{System.alloc(l)} }
   unsafe fn dealloc(&self,p:*mut u8,l:Layout) { unsafe{System.dealloc(p,l)} }
   unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8 { ALLOCS.with(|c| if let Some(n)=c.get(){c.set(Some(n+1));});unsafe{System.realloc(p,l,n)} }
 }
 #[test]
 fn segment_axis_fast_proposal_matches_full_separation_and_exact_bounds(){
  let mut state=17u64;
  let mut point=||{let mut comp=||{state=state.wrapping_mul(6364136223846793005).wrapping_add(1);((state>>32) as i32)as f32/2147483648.}; Vec3::new(comp(),comp(),comp())};
  let mut accepts=0;
  for i in 0..10000 {
    let [a,b,c,d]=[point(),point(),point(),point()];
    let (c,d)=if i%2==0{(a,b)}else{(c,d)};
    let seg=Sweep{a:[a.into(),b.into(),b.into()],b:[c.into(),d.into(),d.into()]};
    let x=[point().into(),point().into(),point().into()];let y=if i%2==0{x}else{[point().into(),point().into(),point().into()]};
    let face=Sweep{a:x,b:y};
    let exact=Bounds::from(seg);let fast=Bounds::segment(a,b,c,d);
    assert_eq!(exact.min,fast.min);assert_eq!(exact.max,fast.max);
    let gap=[PAD,0.003+PAD,0.1+PAD][i%3];
    if segment_axis_clear(seg,face,gap){assert!(separated(seg,face,gap));accepts+=1;}
  }
  assert!(accepts>100);
 }
 #[test]
 fn capsule_push_into_posed_garment_is_rolled_back(){
  use crate::{solver::{DrivenGuide,Config,StylePhysics,SolverStyle,DrivenError},capsule::{Capsule,ProjectionConfig}};
  let v=Vec3::new;
  let f=[v(0.005,-0.05,-0.24),v(0.005,0.05,-0.24),v(0.005,0.,-0.16)];
  let mut s=SurfaceBvh::build(&[[0,1,2]],&f,1).unwrap();s.refit(&f,&f,1,7,8).unwrap();
  let rest=vec![Vec3::ZERO,v(0.,0.,-0.1),v(0.,0.,-0.2)];
  let mut g=DrivenGuide::new(rest.clone(),1).unwrap();
  let cap=Capsule{previous_a:v(-0.032,0.,-0.2),previous_b:v(-0.032,0.,-0.2),current_a:v(-0.022,0.,-0.2),current_b:v(-0.022,0.,-0.2),radius:0.03};
  let cfg=Config{gravity:0.,dt:1./60.,..Default::default()};
  let p=ProjectionConfig{margin:0.,..Default::default()};let style=StylePhysics::for_kind(SolverStyle::LongDrape);
  let surfaces=[s]; ALLOCS.with(|c|c.set(Some(0)));
  let result=g.step_with_contacts(Vec3::ZERO,Vec3::ZERO,Vec3::ZERO,&[cap],&cfg,&style,&p,
      |i,n,old,x|project_surface_step(&surfaces,MeshContactLimits::default(),i,n,old,x).is_ok(),
      |i,n,x,h,dt,c|stabilize_surface_step(&surfaces,c,i,n,x,h,dt).is_ok());
  let allocations=ALLOCS.with(|c|c.replace(None).unwrap());
  assert_eq!(allocations,0);assert!(matches!(result,Err(DrivenError::Surface(_))),"{result:?}");
  assert_eq!(g.positions(),rest);assert_eq!(g.history().0,rest);
 }
 #[test]
 fn segment_projection_clears_interior_crossing() {
  let v=Vec3::new;
  let f=[v(0.,-0.05,-0.24),v(0.,0.05,-0.24),v(0.,0.,-0.16)];
  let mut s=SurfaceBvh::build(&[[0,1,2]],&f,1).unwrap();
  s.refit(&f,&f,1,7,8).unwrap();
  let prev=[v(-0.1,0.,-0.2),v(0.1,0.,-0.4)];
  let next=[prev[0],v(0.1,0.,-0.2)];
  let mut projected=next;
  let limits=MeshContactLimits{clearance:0.003,..Default::default()};
  let mut before_budget=Budget{used:0,limit:100000};
  let original=Sweep{a:[prev[0].into(),prev[1].into(),prev[1].into()],b:[next[0].into(),next[1].into(),next[1].into()]};
  let face=Sweep{a:f.map(D::from),b:f.map(D::from)};
  assert!(encounter(original,face,0.003+PAD,limits.max_time_depth,&mut before_budget).unwrap().is_some());
  let surfaces=[s];
  ALLOCS.with(|c|c.set(Some(0)));
  let result=project_surface_step(&surfaces,limits,0,1,&prev,&mut projected);
  let allocations=ALLOCS.with(|c|c.replace(None).unwrap());
  assert_eq!(allocations,0);assert!(result.is_ok());
  assert_eq!(projected[0],next[0]);
  assert_ne!(projected[1],next[1]);
  // Independently recheck complete swept segment with degenerate-triangle certificate.
  let mut b=Budget{used:0,limit:100000};
  let guide=Sweep{a:[prev[0].into(),prev[1].into(),prev[1].into()],b:[projected[0].into(),projected[1].into(),projected[1].into()]};
  let face=Sweep{a:f.map(D::from),b:f.map(D::from)};
  assert!(encounter(guide,face,0.003+PAD,limits.max_time_depth,&mut b).unwrap().is_none());
  let mut denied=next;
  assert_eq!(project_surface_step(&surfaces,MeshContactLimits{max_checks:1,..limits},0,1,&prev,&mut denied),Err(Error::Budget));
  assert_eq!(denied[0],prev[0]);
  let mut root_crossing=[v(0.,0.,-0.2),next[1]];
  assert_eq!(project_surface_step(&surfaces,limits,0,1,&prev,&mut root_crossing),Err(Error::Unresolved));
  assert_eq!(root_crossing[0],v(0.,0.,-0.2));
 }
}
