//! Bounded, transactional collision kernel for existing hair guides.
//!
//! Tests continuous linear interpolation of BOTH the guide and capsule
//! endpoints. It never reports success merely because endpoint poses do not
//! intersect. Nonlinear bone motion between sampled transforms is outside the
//! contract; supply more samples for such motion. A failed/uncertain solve
//! requires the adapter to use its original static/vanilla deformation.
use crate::solver::Vec3;
use crate::runtime::HairIdentity;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Capsule {
    pub previous_a: Vec3,
    pub previous_b: Vec3,
    pub current_a: Vec3,
    pub current_b: Vec3,
    pub radius: f32,
}

/// Ordinals are unique within a qualified hair instance. A coincident
/// hairstyle on a different Sim is still an independent contact source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HairGuideKey {
    pub hair: HairIdentity,
    pub ordinal: u32,
}

impl HairGuideKey {
    fn valid(self) -> bool {
        let h = self.hair;
        h.sim != 0 && h.mesh != 0 && h.rig != 0 && h.instance_generation != 0
            && h.device_generation != 0 && h.lot_generation != 0
    }
    /// Stable ordering for prequalified neighboring guides. Reject duplicate
    /// source ordinals and two generations of the same mesh in one interval.
    pub fn order(self) -> (u64, u64, u32) {
        (self.hair.sim, self.hair.mesh, self.ordinal)
    }
}

/// Peer positions must be the realized poses of the same guide for both
/// ticks, in the receiving guide's frame. Each radius encloses one segment's
/// modeled volume. Use the receiving guide's thickness as projection margin.
#[derive(Clone, Copy, Debug)]
pub struct HairSweep<'a> {
    pub key: HairGuideKey,
    pub ticks: [u64; 2],
    pub previous: &'a [Vec3],
    pub current: &'a [Vec3],
    pub radii: &'a [f32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HairContactError { Identity, Stale, Geometry, Capacity, Order }

/// Append to the complete body/environment capsule set in preallocated
/// storage. A rejected batch leaves it unchanged. Pass the combined slice
/// to DrivenGuide::step_posed and retain it through mesh contact validation.
/// This is directed contact against already resolved neighbors. The caller
/// must schedule dependencies, exclude shared authored anchor regions and
/// invalidate this solve if a peer subsequently rolls back or changes.
pub fn append_hair_capsules(
    output: &mut Vec<Capsule>, target: HairGuideKey, ticks: [u64; 2], neighbors: &[HairSweep<'_>],
) -> Result<usize, HairContactError> {
    use HairContactError::*;
    if !target.valid() { return Err(Identity); }
    if ticks[0] >= ticks[1] { return Err(Stale); }
    let mut prior: Option<HairGuideKey> = None;
    let mut remaining = output.capacity() - output.len();
    for peer in neighbors {
        let key = peer.key;
        if !key.valid() || key.order() == target.order() { return Err(Identity); }
        if peer.ticks != ticks || key.hair.lot_generation != target.hair.lot_generation
            || key.hair.device_generation != target.hair.device_generation { return Err(Stale); }
        if let Some(last) = prior {
            if last.order() >= key.order() { return Err(Order); }
        }
        for other in [Some(target), prior].into_iter().flatten() {
            let (a, b) = (key.hair, other.hair);
            if a.sim == b.sim && (a.rig != b.rig || a.outfit != b.outfit
                || a.occult_form != b.occult_form || (a.mesh == b.mesh && a != b)) {
                return Err(Stale);
            }
        }
        prior = Some(key);
        let n = peer.previous.len();
        if !(2..=4096).contains(&n) || peer.current.len() != n || peer.radii.len() != n - 1
            || !peer.previous.iter().chain(peer.current).copied().all(bounded)
            || !peer.radii.iter().all(|&r| r > 0. && r <= 1e5) { return Err(Geometry); }
        remaining = remaining.checked_sub(n - 1).ok_or(Capacity)?;
    }
    let start = output.len();
    for peer in neighbors {
        for (i, &radius) in peer.radii.iter().enumerate() {
            output.push(Capsule {
                previous_a: peer.previous[i], previous_b: peer.previous[i + 1],
                current_a: peer.current[i], current_b: peer.current[i + 1], radius,
            });
        }
    }
    Ok(output.len() - start)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectionConfig {
    /// Additional clearance for guide/card thickness.
    pub margin: f32,
    /// Maximum certified penetration; expressed in the guide's world units.
    pub tolerance: f32,
    /// Maximum total displacement from input candidate, per movable point.
    pub max_correction: f32,
    pub iterations: u32,
    /// Maximum binary time subdivision depth.
    pub max_subdivision: u32,
    /// Hard budget for certification samples per call; contact-normal recovery
    /// can perform at most one additional distance evaluation per contact.
    pub max_samples: u32,
}
impl Default for ProjectionConfig {
    fn default() -> Self {
        Self { margin: 0.003, tolerance: 0.0001, max_correction: 0.2,
               iterations: 12, max_subdivision: 12, max_samples: 65_536 }
    }
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionStatus {
    Clear = 0,
    Projected = 1,
    /// Valid input, but the complete motion could not be certified; the caller
    /// must output its unchanged/vanilla hair, not the colliding candidate.
    StaticFallback = 2,
    /// Malformed input. Candidate remains unchanged.
    Invalid = 3,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectionReport {
    pub status: ProjectionStatus,
    /// Conservative penetration bound for a certified result; unresolved
    /// penetration or conservative uncertainty for fallback.
    pub residual: f32,
    pub max_correction: f32,
    pub samples: u32,
    pub iterations: u32,
}
impl ProjectionReport {
    pub fn accepted(self) -> bool {
        matches!(self.status, ProjectionStatus::Clear|ProjectionStatus::Projected)
    }
}

#[derive(Debug, Clone, Default)]
pub struct CapsuleScratch { work: Vec<Vec3> }
impl CapsuleScratch {
    /// Allocate once when a guide is initialized, not each animation frame.
    pub fn new(node_count: usize) -> Self {
        if (2..=4096).contains(&node_count) {
            Self { work: vec![Vec3::ZERO; node_count] }
        } else { Self::default() }
    }
    pub fn node_count(&self) -> usize { self.work.len() }
}

// Double-precision distance computations keep the conservative bound accurate
// even when input coordinates are near the limits of f32 world positions.
#[derive(Clone, Copy, Debug, Default)]
struct D3 { x: f64, y: f64, z: f64 }
impl D3 {
    fn from(v: Vec3) -> Self { Self {x:v.x as f64,y:v.y as f64,z:v.z as f64} }
    fn to(self) -> Vec3 { Vec3::new(self.x as f32,self.y as f32,self.z as f32) }
    fn add(self, v: Self) -> Self { Self {x:self.x+v.x,y:self.y+v.y,z:self.z+v.z} }
    fn sub(self, v: Self) -> Self { Self {x:self.x-v.x,y:self.y-v.y,z:self.z-v.z} }
    fn mul(self, s: f64) -> Self { Self {x:self.x*s,y:self.y*s,z:self.z*s} }
    fn dot(self, v: Self) -> f64 { self.x*v.x+self.y*v.y+self.z*v.z }
    fn cross(self, v: Self) -> Self {
        Self { x:self.y*v.z-self.z*v.y,y:self.z*v.x-self.x*v.z,z:self.x*v.y-self.y*v.x }
    }
    fn norm(self) -> f64 {self.dot(self).sqrt()}
    fn lerp(self, v: Self, t: f64) -> Self { self.add(v.sub(self).mul(t)) }
    fn normalized(self) -> Option<Self> {
        let n=self.norm();
        if n>1e-14 && n.is_finite() {Some(self.mul(1.0/n))} else {None}
    }
}
#[derive(Clone, Copy)]
struct Motion { old: D3, new: D3 }
impl Motion {
    fn new(old: Vec3, new: Vec3) -> Self {Self {old:D3::from(old),new:D3::from(new)}}
    fn at(self,t:f64)->D3 {self.old.lerp(self.new,t)}
    fn velocity(self)->D3 {self.new.sub(self.old)}
}

#[derive(Clone, Copy, Debug)]
struct Closest { guide_t: f64, _capsule_t: f64, delta: D3, dist: f64 }
fn closest(p: D3, q: D3, a: D3, b: D3) -> Closest {
    // Closest pair on two finite segments (including degenerate point cases).
    let u=q.sub(p);
    let v=b.sub(a);
    let r=p.sub(a);
    let uu=u.dot(u);
    let vv=v.dot(v);
    let f=v.dot(r);
    let eps=1e-24;
    let (s,t)=if uu<=eps && vv<=eps { (0.0,0.0) }
    else if uu<=eps {(0.0,(f/vv).clamp(0.0,1.0))}
    else {
        let c=u.dot(r);
        if vv<=eps {((-c/uu).clamp(0.0,1.0),0.0)}
        else {
            let uv=u.dot(v);
            let normal=u.cross(v);
            let den=normal.dot(normal);
            // Cross-product form avoids subtraction of nearly equal squared
            // lengths in the determinant for nearly parallel segments.
            let mut s=if den>0.0 {
                (a.sub(p).cross(v).dot(normal)/den).clamp(0.0,1.0)
            } else {0.0};
            let mut t=(uv*s+f)/vv;
            if t<0.0 {t=0.0;s=(-c/uu).clamp(0.0,1.0);}
            else if t>1.0 {t=1.0;s=((uv-c)/uu).clamp(0.0,1.0);}
            (s,t)
        }
    };
    let delta=p.add(u.mul(s)).sub(a.add(v.mul(t)));
    Closest {guide_t:s,_capsule_t:t,dist:delta.norm(),delta}
}

#[derive(Clone, Copy)]
struct PairMotion { p: Motion,q:Motion,a:Motion,b:Motion,radius:f64,lipschitz:f64 }
impl PairMotion {
    fn new(p:Motion,q:Motion,a:Motion,b:Motion,radius:f64)->Self {
        // Hausdorff-distance bound for RELATIVE motion, not simply the sum of
        // world speeds. Any pair of segment points moves with a convex
        // combination of these four relative endpoint velocities.
        let vp=p.velocity(); let vq=q.velocity();
        let va=a.velocity(); let vb=b.velocity();
        let lipschitz=vp.sub(va).norm().max(vp.sub(vb).norm())
            .max(vq.sub(va).norm()).max(vq.sub(vb).norm());
        Self {p,q,a,b,radius,lipschitz}
    }
    fn at(self,t:f64)->Closest {closest(self.p.at(t),self.q.at(t),self.a.at(t),self.b.at(t))}
    fn normal(self,t:f64,c:Closest)->D3 {
        if let Some(n)=c.delta.normalized(){return n;}
        // Exact centreline overlap has no radial normal. Prefer the preceding
        // relative feature projected perpendicular to capsule axis; otherwise
        // choose a stable orthogonal axis rather than dividing by zero.
        let old=self.at((t-0.001).max(0.0)).delta;
        let axis=self.b.at(t).sub(self.a.at(t)).normalized()
            .or_else(||self.q.at(t).sub(self.p.at(t)).normalized());
        if let Some(ax)=axis {
            if let Some(n)=old.sub(ax.mul(old.dot(ax))).normalized(){return n;}
            let basis=if ax.x.abs()<=ax.y.abs()&&ax.x.abs()<=ax.z.abs() {
                D3{x:1.0,y:0.0,z:0.0}
            } else if ax.y.abs()<=ax.z.abs() {
                D3{x:0.0,y:1.0,z:0.0}
            } else {D3{x:0.0,y:0.0,z:1.0}};
            return ax.cross(basis).normalized().unwrap_or(D3{x:1.0,y:0.0,z:0.0});
        }
        old.normalized().unwrap_or(D3{x:1.0,y:0.0,z:0.0})
    }
}

#[derive(Clone, Copy)]
struct Contact { t:f64, along:f64, direction:D3, penetration:f64 }
#[derive(Clone, Copy)]
enum Sweep { Clear(f64), Contact(Contact), Exhausted(f64) }
struct Budget { used:u32,max:u32 }
impl Budget {
    fn take(&mut self)->bool {
        if self.used>=self.max {false} else {self.used+=1;true}
    }
}

/// Lipschitz certification: distance at any interval point is at least the
/// midpoint distance minus relative speed bound * half interval length.
fn interval(pair:PairMotion, lo:f64, hi:f64, depth:u32,
    cfg:&ProjectionConfig, budget:&mut Budget)->Sweep
{
    if !budget.take(){return Sweep::Exhausted(pair.radius);}
    let mid=(lo+hi)*0.5;
    let c=pair.at(mid);
    // Account for finite-precision geometry in the lower bound. At
    // large world-space offsets, a tiny tolerance may be uncertifiable.
    let coordinate_scale=pair.p.at(mid).norm().max(pair.q.at(mid).norm())
        .max(pair.a.at(mid).norm()).max(pair.b.at(mid).norm()).max(1.0);
    let numeric_guard=1e-12+128.0*f64::EPSILON*coordinate_scale;
    let lower=(c.dist-pair.lipschitz*(hi-lo)*0.5-numeric_guard).max(0.0);
    let bound=(pair.radius-lower).max(0.0);
    let tolerance=cfg.tolerance as f64;
    if bound<=tolerance {return Sweep::Clear(bound);}
    let actual=pair.radius-c.dist;
    if actual>tolerance {
        return Sweep::Contact(Contact {t:mid,along:c.guide_t,direction:pair.normal(mid,c),
            penetration:actual});
    }
    if depth>=cfg.max_subdivision {
        // Near tangent contact cannot be certified at the requested time
        // resolution. Correct the conservative envelope or fail explicitly.
        return Sweep::Contact(Contact {t:mid,along:c.guide_t,direction:pair.normal(mid,c),
            penetration:bound});
    }
    let left=interval(pair,lo,mid,depth+1,cfg,budget);
    if let Sweep::Clear(a)=left {
        match interval(pair,mid,hi,depth+1,cfg,budget) {
            Sweep::Clear(b)=>Sweep::Clear(a.max(b)),
            x=>x,
        }
    } else {left}
}
fn sweep(pair:PairMotion,cfg:&ProjectionConfig,budget:&mut Budget)->Sweep {
    if pair.radius<=0.0 {return Sweep::Clear(0.0);}
    // Previous pose is immutable. A pre-existing intersection cannot be
    // repaired by moving the next pose, so fail rather than silently lie.
    if !budget.take(){return Sweep::Exhausted(pair.radius);}
    let c=pair.at(0.0);
    let penetration=pair.radius-c.dist;
    if penetration>cfg.tolerance as f64 {
        return Sweep::Contact(Contact{t:0.0,along:c.guide_t,direction:pair.normal(0.0,c),penetration});
    }
    interval(pair,0.0,1.0,0,cfg,budget)
}

fn bounded(v:Vec3)->bool {
    v.finite()&&v.x.abs()<=1e6&&v.y.abs()<=1e6&&v.z.abs()<=1e6
}
fn valid_config(c:&ProjectionConfig)->bool {
    c.margin.is_finite()&&(0.0..=1e3).contains(&c.margin)&&
    c.tolerance.is_finite()&&(1e-8..=1.0).contains(&c.tolerance)&&
    c.max_correction.is_finite()&&(0.0..=1e4).contains(&c.max_correction)&&
    (1..=64).contains(&c.iterations)&&(1..=16).contains(&c.max_subdivision)&&
    (1..=1_000_000).contains(&c.max_samples)
}
fn capsule_ok(c:&Capsule)->bool {
    bounded(c.previous_a)&&bounded(c.previous_b)&&bounded(c.current_a)&&bounded(c.current_b)&&
    c.radius.is_finite()&&(0.0..=1e5).contains(&c.radius)
}
fn pair(p:Motion,q:Motion,c:&Capsule,cfg:&ProjectionConfig)->PairMotion {
    PairMotion::new(p,q,Motion::new(c.previous_a,c.current_a),
        Motion::new(c.previous_b,c.current_b),c.radius as f64+cfg.margin as f64)
}
fn correction(work:&mut[Vec3],base:&[Vec3],i:usize,c:Contact,cfg:&ProjectionConfig)->bool {
    let ga=if i==0 {0.0} else {c.t*(1.0-c.along)};
    let gb=c.t*c.along;
    let den=ga*ga+gb*gb;
    if den<1e-12 || !den.is_finite(){return false;}
    let mut moved=false;
    // Mild tolerance padding helps certify the next pass; every node's *total*
    // displacement remains independently capped.
    let push=(c.penetration+cfg.tolerance as f64*0.5)/den;
    for (idx,w) in [(i,ga),(i+1,gb)] {
        if w==0.0 {continue;}
        let old=D3::from(work[idx]);
        let origin=D3::from(base[idx]);
        let mut delta=old.add(c.direction.mul(push*w)).sub(origin);
        let l=delta.norm();
        if l>cfg.max_correction as f64 {
            delta=delta.mul(cfg.max_correction as f64/l);
        }
        let next=origin.add(delta).to();
        if !bounded(next){return false;}
        if next!=work[idx] {moved=true;work[idx]=next;}
    }
    moved
}
fn actual_correction(work:&[Vec3],base:&[Vec3])->f64 {
    work.iter().zip(base).map(|(&p,&q)|D3::from(p).sub(D3::from(q)).norm()).fold(0.0,f64::max)
}
fn report(status:ProjectionStatus,residual:f64,corrected:f64,budget:&Budget,iterations:u32)->ProjectionReport {
    ProjectionReport{status,residual:residual as f32,max_correction:corrected as f32,samples:budget.used,iterations}
}
/// Project the proposed guide motion against capsules swept linearly between
/// prior and current endpoints. This is a separate post-constraint kernel:
/// it does NOT repair length constraints. The caller must validate the final
/// length/shape tolerances and fall back if necessary.
///
/// Candidate root is never modified. Only Clear/Projected commits; Invalid
/// and StaticFallback leave ALL candidate positions unchanged. A fallback
/// result is NOT a collision-free pose; the caller must use its pre-existing
/// static/vanilla deformation. Scratch must be allocated for this guide.
pub fn project_guide(previous:&[Vec3],candidate:&mut[Vec3],capsules:&[Capsule],
    cfg:&ProjectionConfig,scratch:&mut CapsuleScratch)->ProjectionReport
{
    let mut budget=Budget{used:0,max:cfg.max_samples};
    let n=candidate.len();
    if !(2..=4096).contains(&n)||previous.len()!=n||scratch.work.len()!=n||
        !valid_config(cfg)||capsules.len()>cfg.max_samples.max(64) as usize||
        !capsules.iter().all(capsule_ok)||
        !previous.iter().chain(candidate.iter()).all(|&v|bounded(v)) {
        return report(ProjectionStatus::Invalid,0.0,0.0,&budget,0);
    }
    scratch.work.copy_from_slice(candidate);
    let work=&mut scratch.work;
    // Root must remain pinned. Explicitly certify its swept point separately.
    let root=Motion::new(previous[0],candidate[0]);
    for c in capsules {
        match sweep(pair(root,root,c,cfg),cfg,&mut budget) {
            Sweep::Clear(_)=>{},
            Sweep::Contact(c)=>return report(ProjectionStatus::StaticFallback,c.penetration,0.0,&budget,0),
            Sweep::Exhausted(r)=>return report(ProjectionStatus::StaticFallback,r,0.0,&budget,0),
        }
    }
    // Complete certification pass after every projection pass, including the
    // final one. A correction may introduce a new contact elsewhere.
    for iteration in 0..=cfg.iterations {
        let mut residual=0.0f64;
        let mut clear=true;
        let mut any_moved=false;
        for i in 0..n-1 {
            for c in capsules {
                let p=Motion::new(previous[i],work[i]);
                let q=Motion::new(previous[i+1],work[i+1]);
                match sweep(pair(p,q,c,cfg),cfg,&mut budget) {
                    Sweep::Clear(r)=>residual=residual.max(r),
                    Sweep::Exhausted(r)=>return report(ProjectionStatus::StaticFallback,residual.max(r),
                        actual_correction(work,candidate),&budget,iteration),
                    Sweep::Contact(hit)=>{
                        clear=false;
                        residual=residual.max(hit.penetration);
                        if iteration==cfg.iterations||hit.t==0.0 {
                            return report(ProjectionStatus::StaticFallback,residual,
                                actual_correction(work,candidate),&budget,iteration);
                        }
                        any_moved|=correction(work,candidate,i,hit,cfg);
                    }
                }
            }
        }
        if clear {
            let moved=actual_correction(work,candidate);
            // A rounded f32 result cannot exceed the requested cap; reject
            // rather than reporting that it was bounded when it was not.
            if moved>cfg.max_correction as f64 {
                return report(ProjectionStatus::StaticFallback,residual,moved,&budget,iteration);
            }
            let status=if moved>0.0 {ProjectionStatus::Projected} else {ProjectionStatus::Clear};
            candidate.copy_from_slice(work);
            return report(status,residual,moved,&budget,iteration);
        }
        if !any_moved {
            return report(ProjectionStatus::StaticFallback,residual,actual_correction(work,candidate),&budget,iteration);
        }
    }
    unreachable!("bounded certification loop returns")
}

/// Final-pose contact geometry uses the very same robust f64 closest-pair
/// kernel as the continuous certification, not a second capsule approximation.
#[derive(Clone, Copy)]
pub(crate) struct CurrentContactGeometry {
    pub guide_t: f64,
    pub capsule_t: f64,
    pub distance: f64,
    pub normal: Option<[f64;3]>,
}

pub(crate) fn current_contact_geometry(p:Vec3,q:Vec3,c:&Capsule)->CurrentContactGeometry {
    let hit=closest(D3::from(p),D3::from(q),D3::from(c.current_a),D3::from(c.current_b));
    CurrentContactGeometry {
        guide_t:hit.guide_t,capsule_t:hit._capsule_t,distance:hit.dist,
        normal:hit.delta.normalized().map(|n|[n.x,n.y,n.z]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(x:f32,y:f32,z:f32)->Vec3 {Vec3::new(x,y,z)}
    fn hair(sim: u64, ordinal: u32) -> HairGuideKey {
        HairGuideKey { hair: HairIdentity { sim, mesh: 2, rig: 3, material: 4,
            outfit: 5, occult_form: 0, lot_generation: 6, device_generation: 7,
            instance_generation: 8, lod: 0 }, ordinal }
    }

    #[test]
    fn neighboring_hair_moves_tip_with_identical_skin_animation() {
        use crate::solver::{Config, DrivenGuide, SolverStyle, StylePhysics};
        let z = Vec3::ZERO;
        let rest = [z, v(0., 0., -0.1), v(0., 0., -0.2)];
        let previous = [v(-0.012, -0.03, -0.2), v(-0.012, 0.03, -0.2)];
        let current = [v(-0.006, -0.03, -0.2), v(-0.006, 0.03, -0.2)];
        let mut caps = Vec::with_capacity(2);
        caps.push(stationary(v(1., 0., 0.), v(1., 0., 1.), 0.1));
        let address = caps.as_ptr();
        let mut run = |key, points: &[Vec3]| {
            caps.truncate(1);
            let peer = HairSweep { key, ticks: [13, 14], previous: &previous, current: points,
                radii: &[0.008] };
            assert_eq!(append_hair_capsules(&mut caps, hair(1, 0), [13, 14], &[peer]), Ok(1));
            assert_eq!(caps.as_ptr(), address);
            assert_eq!(caps.len(), 2);
            let mut g = DrivenGuide::new(rest.to_vec(), caps.len()).unwrap();
            let cfg = Config { gravity: 0., ..Config::default() };
            let style = StylePhysics::for_kind(SolverStyle::Loose);
            let p = ProjectionConfig { margin: 0.002, ..ProjectionConfig::default() };
            let r = g.step_posed(&rest, &rest, z, &caps, &cfg, &style, &p,
                |_, _, _, _| true, |_, _, _, _, _, _| true).unwrap();
            assert_eq!(g.positions()[0], z);
            check_sweep(&rest, g.positions(), &caps[1], p.margin, p.tolerance);
            (r.active_constraints, g.positions()[2].x)
        };
        assert_eq!(run(hair(2, 0), &previous), (0, 0.));
        let pushed = run(hair(2, 0), &current);
        assert!(pushed.0 > 0 && pushed.1 >= 0.0039, "{pushed:?}");
        assert_eq!(pushed, run(hair(1, 1), &current));
    }

    #[test]
    fn neighboring_hair_rejects_stale_self_invalid_and_incomplete_batches() {
        use HairContactError::*;
        let points = [Vec3::ZERO, v(0., 0., 0.1)];
        let peer = HairSweep { key: hair(2, 0), ticks: [1, 2], previous: &points, current: &points,
            radii: &[0.001] };
        let mut caps = Vec::with_capacity(2);
        caps.push(Capsule::default());
        let target = hair(1, 0);
        for (bad, err) in [
            (HairSweep { key: target, ..peer }, Identity),
            (HairSweep { ticks: [2, 3], ..peer }, Stale),
            (HairSweep { key: hair(3, 0), radii: &[f32::NAN], ..peer }, Geometry),
            (HairSweep { key: hair(3, 0), ..peer }, Capacity),
            (peer, Order),
        ] {
            assert_eq!(append_hair_capsules(&mut caps, target, [1, 2], &[peer, bad]), Err(err));
            assert_eq!(caps, [Capsule::default()]);
        }
    }
    fn stationary(a:Vec3,b:Vec3,radius:f32)->Capsule {
        Capsule{previous_a:a,previous_b:b,current_a:a,current_b:b,radius}
    }
    fn run(old:&[Vec3],next:&mut[Vec3],caps:&[Capsule],cfg:ProjectionConfig)->ProjectionReport {
        project_guide(old,next,caps,&cfg,&mut CapsuleScratch::new(old.len()))
    }
    fn check_sweep(old:&[Vec3],next:&[Vec3],c:&Capsule,margin:f32,tol:f32) {
        for i in 0..old.len()-1 {
            for sample in 0..=2000 {
                let t=sample as f64/2000.0;
                let p=pair(Motion::new(old[i],next[i]), Motion::new(old[i+1],next[i+1]),c,
                    &ProjectionConfig{margin,..ProjectionConfig::default()});
                assert!(p.at(t).dist+tol as f64>=p.radius,
                    "penetration at t={t}: {}",p.radius-p.at(t).dist);
            }
        }
    }
    #[test]
    fn no_contact_bit_exact() {
        let old=[v(0.0,0.0,0.0),v(0.0,0.0,-0.1)];
        let mut next=[v(0.1,0.0,0.0),v(0.1,0.0,-0.1)];
        let saved=next;
        let r=run(&old,&mut next,&[stationary(v(4.0,0.0,0.0),v(4.0,0.0,-1.0),0.1)],ProjectionConfig::default());
        assert_eq!(r.status,ProjectionStatus::Clear);assert_eq!(next,saved);assert_eq!(r.residual,0.0);
    }
    #[test]
    fn rapid_turn_crosses_static_capsule_even_endpoints_clear() {
        let old=[v(0.0,0.0,0.4),v(-0.2,0.0,0.0),v(-0.3,0.0,-0.1)];
        let mut next=[v(0.0,0.0,0.4),v(0.2,0.0,0.0),v(0.3,0.0,-0.1)];
        let c=stationary(v(0.0,0.0,-0.3),v(0.0,0.0,0.05),0.06);
        let cfg=ProjectionConfig{margin:0.0,max_correction:0.6,iterations:48,..ProjectionConfig::default()};
        let saved=next;
        let r=run(&old,&mut next,&[c],cfg);
        eprintln!("rapid-turn report: {r:?}");
        assert_eq!(r.status,ProjectionStatus::Projected,"must resolve rapid turn");
        assert_eq!(next[0],saved[0]);
        check_sweep(&old,&next,&c,cfg.margin,cfg.tolerance*1.1);
    }
    #[test]
    fn moving_capsule_cannot_tunnel_through_guide() {
        let old=[v(0.0,0.0,0.4),v(0.0,0.0,0.0),v(0.0,0.0,-0.1)];
        let mut next=old;
        let c=Capsule{previous_a:v(-0.3,0.0,-0.2),previous_b:v(-0.3,0.0,0.05),
            current_a:v(0.3,0.0,-0.2),current_b:v(0.3,0.0,0.05),radius:0.07};
        let cfg=ProjectionConfig{margin:0.0,max_correction:0.6,iterations:48,..ProjectionConfig::default()};
        let r=run(&old,&mut next,&[c],cfg);
        eprintln!("moving-capsule report: {r:?}");
        assert_ne!(r.status,ProjectionStatus::Clear);
        assert_eq!(next[0],old[0]);
        if r.accepted(){check_sweep(&old,&next,&c,cfg.margin,cfg.tolerance*1.1);}
        else {assert_eq!(r.status,ProjectionStatus::StaticFallback);assert_eq!(next,old);}
    }
    #[test]
    fn modest_moving_capsule_projects_and_certifies() {
        let old=[v(0.0,0.0,0.3),v(0.1,0.0,0.0)];
        let mut next=old;
        let c=Capsule{previous_a:v(-0.02,0.0,-0.05),previous_b:v(-0.02,0.0,0.05),
            current_a:v(0.05,0.0,-0.05),current_b:v(0.05,0.0,0.05),radius:0.05};
        let cfg=ProjectionConfig{margin:0.0,max_correction:0.2,iterations:48,..ProjectionConfig::default()};
        let r=run(&old,&mut next,&[c],cfg);
        assert_eq!(r.status,ProjectionStatus::Projected,"{r:?}");
        assert_eq!(next[0],old[0]);
        check_sweep(&old,&next,&c,cfg.margin,cfg.tolerance*1.1);
    }
    #[test]
    fn shallow_new_penetration_projects_and_certifies() {
        let old=[v(0.0,0.0,0.3),v(0.1,0.0,0.0)];
        let mut next=[old[0],v(0.04,0.0,0.0)];
        let c=stationary(v(0.0,0.0,-0.05),v(0.0,0.0,0.05),0.05);
        let cfg=ProjectionConfig{margin:0.0,max_correction:0.2,iterations:48,..ProjectionConfig::default()};
        let r=run(&old,&mut next,&[c],cfg);
        assert_eq!(r.status,ProjectionStatus::Projected,"{r:?}");
        assert_eq!(next[0],old[0]);assert!(r.max_correction<=cfg.max_correction);
        check_sweep(&old,&next,&c,cfg.margin,cfg.tolerance*1.1);
    }
    #[test]
    fn embedded_root_and_impossible_contact_fail_without_changes() {
        let old=[v(0.0,0.0,0.0),v(0.1,0.0,0.0)];
        let mut next=[old[0],v(0.15,0.0,0.0)];let before=next;
        let r=run(&old,&mut next,&[stationary(v(0.0,0.0,0.0),v(0.0,0.0,0.1),0.02)],ProjectionConfig::default());
        assert_eq!(r.status,ProjectionStatus::StaticFallback);assert!(r.residual>0.0);assert_eq!(next,before);
        let old=[v(0.0,0.0,0.3),v(0.1,0.0,0.0)];
        let mut next=[old[0],v(0.01,0.0,0.0)];let before=next;
        let c=stationary(v(0.0,0.0,-0.05),v(0.0,0.0,0.05),0.05);
        let cfg=ProjectionConfig{margin:0.0,max_correction:0.001,..ProjectionConfig::default()};
        let r=run(&old,&mut next,&[c],cfg);
        assert_eq!(r.status,ProjectionStatus::StaticFallback);assert_eq!(next,before);
    }
    #[test]
    fn invalid_and_budget_exhaustion_are_transactional() {
        let old=[v(0.0,0.0,0.3),v(0.1,0.0,0.0)];
        let mut next=[old[0],v(0.04,0.0,0.0)];let before=next;
        let c=stationary(v(0.0,0.0,-0.05),v(0.0,0.0,0.05),0.05);
        let cfg=ProjectionConfig{max_samples:1,..ProjectionConfig::default()};
        let r=run(&old,&mut next,&[c],cfg);
        assert_eq!(r.status,ProjectionStatus::StaticFallback);assert_eq!(next,before);
        let bad=Capsule{radius:f32::NAN,..c};
        assert_eq!(run(&old,&mut next,&[bad],ProjectionConfig::default()).status,ProjectionStatus::Invalid);
        assert_eq!(next,before);
        let mut scratch=CapsuleScratch::new(3);
        assert_eq!(project_guide(&old,&mut next,&[c],&ProjectionConfig::default(),&mut scratch).status,ProjectionStatus::Invalid);
        assert_eq!(next,before);
    }
    #[test]
    fn scratch_is_reused() {
        let old=[v(0.0,0.0,0.0),v(0.0,0.0,1.0)];
        let mut next=old;
        let mut scratch=CapsuleScratch::new(2);
        let p=scratch.work.as_ptr();
        for _ in 0..100 {
            assert!(project_guide(&old,&mut next,&[],&ProjectionConfig::default(),&mut scratch).accepted());
            assert_eq!(p,scratch.work.as_ptr());
        }
    }
}
