//! Portable XPBD guide-chain solver. No engine, graphics, OS, or third-party
//! dependencies. Keep the game's original geometry and use solved guide
//! positions only through a separately validated integration adapter.
use std::ops::{Add, AddAssign, Div, Mul, Sub, SubAssign};

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const fn new(x: f32, y: f32, z: f32) -> Self { Self { x, y, z } }
    pub fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
    pub fn length(self) -> f32 {
        // Stable native hypot; C++ three-argument hypot may differ by a few ULPs.
        self.x.hypot(self.y).hypot(self.z)
    }
    pub fn dot(self, b: Self) -> f32 { self.x*b.x + self.y*b.y + self.z*b.z }
    pub fn cross(self, b: Self) -> Self {
        Self::new(self.y*b.z-self.z*b.y, self.z*b.x-self.x*b.z, self.x*b.y-self.y*b.x)
    }
}
impl Add for Vec3 {
    type Output = Self;
    fn add(self, b: Self) -> Self { Self::new(self.x+b.x, self.y+b.y, self.z+b.z) }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, b: Self) -> Self { Self::new(self.x-b.x, self.y-b.y, self.z-b.z) }
}
impl Mul<f32> for Vec3 {
    type Output = Self;
    fn mul(self, k: f32) -> Self { Self::new(self.x*k, self.y*k, self.z*k) }
}
impl Mul<Vec3> for f32 {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 { v*self }
}
impl Div<f32> for Vec3 {
    type Output = Self;
    fn div(self, k: f32) -> Self { Self::new(self.x/k, self.y/k, self.z/k) }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, b: Self) { *self = *self + b; }
}
impl SubAssign for Vec3 {
    fn sub_assign(&mut self, b: Self) { *self = *self - b; }
}
pub fn finite(v: Vec3) -> bool { v.finite() }
pub fn length(v: Vec3) -> f32 { v.length() }
pub fn dot(a: Vec3, b: Vec3) -> f32 { a.dot(b) }
pub fn cross(a: Vec3, b: Vec3) -> Vec3 { a.cross(b) }

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub dt: f32,
    /// Inverse seconds: velocity retention = exp(-damping * substep).
    pub damping: f32,
    /// Positive scalar pulls toward -Z.
    pub gravity: f32,
    pub stretch_compliance: f32,
    pub bend_compliance: f32,
    pub iterations: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            dt: 1.0/120.0, damping: 3.5, gravity: 9.81,
            stretch_compliance: 0.0, bend_compliance: 1.0e-6, iterations: 6,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Guide {
    rest: Vec<Vec3>,
    stretch_targets: Vec<f32>,
    bend_targets: Vec<f32>,
    pub position: Vec<Vec3>,
    pub previous: Vec<Vec3>,
    // Private preallocated transactional work buffers, allocated at initialize.
    candidate: Vec<Vec3>,
    candidate_previous: Vec<Vec3>,
    projection_before: Vec<Vec3>,
    stretch_multiplier: Vec<f32>,
    bend_multiplier: Vec<f32>,
    previous_dt: f32,
}

impl Guide { pub fn rest(&self) -> &[Vec3] { &self.rest } }

const MAX_NODES: usize = 4096;
const EPS: f32 = 1.0e-7;
const MAX_DT: f32 = 1.0/15.0;
const STEP_DT: f32 = 1.0/120.0;
fn bounded(v: Vec3) -> bool {
    const LIMIT: f32 = 1.0e6;
    v.finite() && v.x.abs() <= LIMIT && v.y.abs() <= LIMIT && v.z.abs() <= LIMIT
}
// Solver operands derive from finite coordinates bounded to 1e6. Their squared
// differences fit f32; underflow below EPS is treated as a degenerate contact.
// Public Vec3::length remains robust for arbitrary callers.
#[inline(always)]
fn bounded_norm(v: Vec3) -> f32 { (v.x*v.x + v.y*v.y + v.z*v.z).sqrt() }
fn rest_ok(points: &[Vec3]) -> bool {
    (2..=MAX_NODES).contains(&points.len()) &&
        points.iter().all(|&p| bounded(p)) &&
        points.windows(2).all(|w| (w[1]-w[0]).length() > EPS)
}
fn storage_ok(g: &Guide) -> bool {
    let n=g.rest.len();
    (2..=MAX_NODES).contains(&n) && g.stretch_targets.len()==n-1 && g.bend_targets.len()==n-2 && g.position.len()==n && g.previous.len()==n &&
        g.candidate.len()==n && g.candidate_previous.len()==n && g.projection_before.len()==n &&
        g.stretch_multiplier.len()==n-1 && g.bend_multiplier.len()==n-2
}
fn config_ok(c: &Config) -> bool {
    c.dt.is_finite() && (1.0e-6..=MAX_DT).contains(&c.dt) &&
        c.damping.is_finite() && (0.0..=1000.0).contains(&c.damping) &&
        c.gravity.is_finite() && c.gravity.abs()<=1.0e4 &&
        c.stretch_compliance.is_finite() && (0.0..=1.0e4).contains(&c.stretch_compliance) &&
        c.bend_compliance.is_finite() && (0.0..=1.0e4).contains(&c.bend_compliance) &&
        (1..=64).contains(&c.iterations)
}

/// Rest-pose initialization. Invalid geometry leaves the existing guide intact.
pub fn initialize(guide: &mut Guide, points: Vec<Vec3>) -> bool {
    if !rest_ok(&points) { return false; }
    let n=points.len();
    let stretch_targets=points.windows(2).map(|p|(p[0]-p[1]).length()).collect();
    let bend_targets=points.windows(3).map(|p|(p[0]-p[2]).length()).collect();
    *guide=Guide {
        stretch_targets, bend_targets,
        position: points.clone(), previous: points.clone(), rest: points,
        candidate: vec![Vec3::ZERO; n], candidate_previous: vec![Vec3::ZERO; n],
        projection_before: vec![Vec3::ZERO; n],
        stretch_multiplier: vec![0.0; n-1], bend_multiplier: vec![0.0; n-2],
        previous_dt: 0.0,
    };
    true
}

/// Translate authored rest pose to root, discarding velocity. No allocation.
pub fn reset(guide: &mut Guide, root: Vec3) -> bool {
    if !bounded(root) || !storage_ok(guide) { return false; }
    let offset=root-guide.rest[0];
    if !guide.rest.iter().all(|&p| bounded(p+offset)) { return false; }
    for i in 0..guide.rest.len() {
        let p=guide.rest[i]+offset;
        guide.position[i]=p;
        guide.previous[i]=p;
    }
    guide.position[0]=root;
    guide.previous[0]=root;
    guide.previous_dt=0.0;
    true
}

// XPBD distance constraint. Adjacent nodes preserve segment length; i-1 and
// i+1 preserve authored bend chord (curvature magnitude, not material twist).
fn distance(x: &mut [Vec3], a: usize, b: usize, target: f32,
    compliance: f32, h: f32, lambda: &mut f32, rest_delta: Vec3) -> bool
{
    let wa=if a==0 {0.0} else {1.0};
    let wb=if b==0 {0.0} else {1.0};
    let d=x[a]-x[b];
    let l=bounded_norm(d);
    if !l.is_finite() || !target.is_finite() { return false; }
    let direction=if l>EPS { d/l } else {
        if target<=EPS { return true; }
        let r=target;
        if r>EPS {rest_delta/r} else {Vec3::new(1.0,0.0,0.0)}
    };
    let alpha=compliance/(h*h);
    let dl=(-(l-target)-alpha*(*lambda))/(wa+wb+alpha);
    if !dl.is_finite() { return false; }
    *lambda+=dl;
    if wa!=0.0 {x[a]+=direction*(wa*dl);}
    if wb!=0.0 {x[b]-=direction*(wb*dl);}
    bounded(x[a]) && bounded(x[b]) && lambda.is_finite()
}
fn safe_normal(d: Vec3, fallback: Vec3) -> Vec3 {
    let l=bounded_norm(d);
    if l>EPS {return d/l;}
    let f=bounded_norm(fallback);
    if f>EPS {fallback/f} else {Vec3::new(1.0,0.0,0.0)}
}
fn collide(x: &mut [Vec3], old: &[Vec3], spheres: &[Sphere]) -> bool {
    // Point projection, with zero-length contact normal handled deterministically.
    for i in 1..x.len() {
        for s in spheres {
            if s.radius==0.0 { continue; }
            let d=x[i]-s.center;
            if bounded_norm(d)<s.radius {
                x[i]=s.center+safe_normal(d,old[i]-s.center)*s.radius;
            }
            if !bounded(x[i]) {return false;}
        }
    }
    // Coupled segment contact: the closest point can penetrate with both endpoints
    // outside. Move endpoints by barycentric weights, preserving root pin.
    for i in 1..x.len() {
        for s in spheres {
            if s.radius==0.0 {continue;}
            let v=x[i]-x[i-1];
            let vv=v.dot(v);
            if vv<=EPS*EPS {continue;}
            let t=((s.center-x[i-1]).dot(v)/vv).clamp(0.0,1.0);
            let cp=x[i-1]+v*t;
            let d=cp-s.center;
            let l=bounded_norm(d);
            if l>=s.radius {continue;}
            let a=1.0-t;
            let b=t;
            let wa=if i==1 {0.0} else {1.0};
            let wb=1.0;
            let denom=wa*a*a+wb*b*b;
            // A root already inside an incompatible collider cannot be moved.
            // Avoid unbounded correction close to that pinned root.
            if denom<0.01 {continue;}
            let mut fallback=old[i-1]+(old[i]-old[i-1])*t-s.center;
            fallback-=v*(fallback.dot(v)/vv);
            if bounded_norm(fallback)<=EPS {
                let axis=if v.x.abs()<=v.y.abs() && v.x.abs()<=v.z.abs() {
                    Vec3::new(1.0,0.0,0.0)
                } else if v.y.abs()<=v.z.abs() {
                    Vec3::new(0.0,1.0,0.0)
                } else { Vec3::new(0.0,0.0,1.0) };
                fallback=v.cross(axis);
            }
            let n=safe_normal(d,fallback);
            let corr=n*((s.radius-l)/denom);
            if wa!=0.0 {x[i-1]+=corr*(wa*a);}
            x[i]+=corr*(wb*b);
            if !bounded(x[i]) || !bounded(x[i-1]) {return false;}
        }
    }
    true
}

/// Advance a guide toward an animated root. Reject invalid or non-finite input
/// before touching visible state. A failed candidate solve leaves position,
/// previous and previous_dt unchanged. Internal scratch is reusable and private.
/// Maximum outer step is 1/15s; split at most eight substeps of 1/120s or less.
/// Colliders are static spheres over this call; no swept, guide-guide, or
/// orientational twist guarantee. Root remains pinned even if embedded.
pub fn step(guide: &mut Guide, root: Vec3, inertial_accel: Vec3,
    spheres: &[Sphere], cfg: &Config) -> bool
{
    step_impl::<fn(&[Vec3],&mut[Vec3])->bool>(guide,root,inertial_accel,spheres,cfg,None)
}

/// Optional certified projection happens inside the solver transaction before
/// visible state is swapped. Use only for separately qualified collision data.
/// The callback must preserve root and return false on uncertainty.
/// A failed projection leaves the prior state intact; the adapter renders native
/// hair rather than accepting an intersecting candidate. No warm allocations.
pub fn step_with_projection<F>(guide:&mut Guide, root:Vec3, inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,project:F)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool {
    step_impl(guide,root,inertial_accel,spheres,cfg,Some(project))
}
fn step_impl<F>(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,project:Option<F>)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool {
    if !bounded(root) || !bounded(inertial_accel) ||
        !storage_ok(guide) || !config_ok(cfg) ||
        !guide.previous_dt.is_finite() || !(0.0..=MAX_DT).contains(&guide.previous_dt)
    {return false;}
    if !spheres.iter().all(|s| bounded(s.center) && s.radius.is_finite() &&
        (0.0..=1.0e5).contains(&s.radius)) {return false;}
    if !guide.position.iter().chain(&guide.previous).all(|&p| bounded(p)) {return false;}

    let substeps=((cfg.dt/STEP_DT).ceil() as u32).max(1);
    let h=cfg.dt/substeps as f32;
    let damp=(-cfg.damping*h).exp();
    if !damp.is_finite() {return false;}
    let x=&mut guide.candidate;
    let prev=&mut guide.candidate_previous;
    x.copy_from_slice(&guide.position);
    prev.copy_from_slice(&guide.previous);
    let start_root=x[0];
    let accel=inertial_accel+Vec3::new(0.0,0.0,-cfg.gravity);
    let mut prior=if guide.previous_dt>0.0 {guide.previous_dt} else {h};
    for sub in 0..substeps {
        let scale=h/prior;
        for i in 1..x.len() {
            let now=x[i];
            x[i]=now+(now-prev[i])*(damp*scale)+accel*(h*h);
            prev[i]=now;
            if !bounded(x[i]) {return false;}
        }
        prev[0]=x[0];
        x[0]=start_root+(root-start_root)*((sub+1) as f32/substeps as f32);
        if sub+1==substeps {x[0]=root;}
        guide.stretch_multiplier.fill(0.0);
        guide.bend_multiplier.fill(0.0);
        for _ in 0..cfg.iterations {
            for i in 1..x.len()-1 {
                let d=guide.rest[i-1]-guide.rest[i+1];
                if !distance(x,i-1,i+1,guide.bend_targets[i-1],cfg.bend_compliance,h,
                    &mut guide.bend_multiplier[i-1],d) {return false;}
            }
            for i in 1..x.len() {
                let d=guide.rest[i-1]-guide.rest[i];
                if !distance(x,i-1,i,guide.stretch_targets[i-1],cfg.stretch_compliance,h,
                    &mut guide.stretch_multiplier[i-1],d) {return false;}
            }
            if !collide(x,prev,spheres) {return false;}
        }
        // Suppress only inward normal velocity after the final contact pass.
        for i in 1..x.len() {
            for s in spheres {
                if s.radius==0.0 {continue;}
                let d=x[i]-s.center;
                if bounded_norm(d)>s.radius+EPS {continue;}
                let n=safe_normal(d,prev[i]-s.center);
                let inward=(x[i]-prev[i]).dot(n);
                if inward<0.0 {prev[i]+=n*inward;}
            }
        }
        if !prev.iter().all(|&p| bounded(p)) {return false;}
        prior=h;
    }
    if let Some(project)=project {
        guide.projection_before.copy_from_slice(x);
        if !project(&guide.position,x) || x[0]!=root || !x.iter().all(|&p|bounded(p)) {return false;}
        // Translate previous positions by the same correction to avoid adding
        // artificial velocity on collision projection. Reject excessive stretch.
        for i in 1..x.len() {
            let target=guide.stretch_targets[i-1];
            if (bounded_norm(x[i]-x[i-1])-target).abs() > target*0.10 + EPS {return false;}
            prev[i]+=x[i]-guide.projection_before[i];
            if !bounded(prev[i]) {return false;}
        }
    }
    // Commit only a valid solve. The swaps preserve allocation capacities.
    std::mem::swap(&mut guide.position,&mut guide.candidate);
    std::mem::swap(&mut guide.previous,&mut guide.candidate_previous);
    guide.previous_dt=h;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chain(n: usize) -> Guide {
        let mut g=Guide::default();
        assert!(initialize(&mut g,(0..n).map(|i| Vec3::new(0.0,0.0,-0.1*i as f32)).collect()));
        g
    }
    #[test]
    fn anchored_finite_moving_collision() {
        let mut g=chain(4);
        let c=Config::default();
        let s=[Sphere{center:Vec3::new(0.02,0.0,-0.18),radius:0.035}];
        for i in 0..600 {
            let root=Vec3::new(0.02*(i as f32*0.025).sin(),0.0,0.0);
            assert!(step(&mut g,root,Vec3::new(3.0,0.0,0.0),&s,&c));
            assert_eq!(g.position[0],root);
            assert!(g.position.iter().all(|&p| p.finite()));
        }
    }
    #[test]
    fn invalid_input_transaction_and_reset() {
        let mut g=chain(4);
        let old=g.position.clone();
        let old_p=g.previous.clone();
        let c=Config::default();
        assert!(!step(&mut g,Vec3::new(f32::NAN,0.0,0.0),Vec3::ZERO,&[],&c));
        assert!(!step(&mut g,Vec3::ZERO,Vec3::ZERO,&[Sphere{center:Vec3::ZERO,radius:-1.0}],&c));
        let invalid=Config{dt:1.0,..c};
        assert!(!step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&invalid));
        assert!(!initialize(&mut g,vec![Vec3::ZERO,Vec3::ZERO]));
        assert_eq!(g.position,old);
        assert_eq!(g.previous,old_p);
        assert!(reset(&mut g,Vec3::new(1.0,2.0,3.0)));
        assert_eq!(g.position[0],Vec3::new(1.0,2.0,3.0));
        assert_eq!(g.position,g.previous);
        assert!(!reset(&mut g,Vec3::new(f32::INFINITY,0.0,0.0)));
    }
    #[test]
    fn segment_centerline_collision() {
        let mut g=chain(5);
        let c=Config{gravity:0.0,..Config::default()};
        let s=[Sphere{center:Vec3::new(0.0,0.0,-0.15),radius:0.04}];
        for _ in 0..600 {assert!(step(&mut g,Vec3::ZERO,Vec3::ZERO,&s,&c));}
        for w in g.position.windows(2) {
            let d=w[1]-w[0];
            assert!((d.length()-0.1).abs()<0.001);
            let t=((s[0].center-w[0]).dot(d)/d.dot(d)).clamp(0.0,1.0);
            assert!((w[0]+d*t-s[0].center).length()>=s[0].radius-0.001);
        }
    }
    #[test]
    fn buffer_addresses_stable_with_swaps() {
        let mut g=chain(8);
        // Two alternating buffers for each state vector; no new buffer needed.
        let p=[g.position.as_ptr(),g.candidate.as_ptr()];
        let q=[g.previous.as_ptr(),g.candidate_previous.as_ptr()];
        let l=g.stretch_multiplier.as_ptr(); let b=g.bend_multiplier.as_ptr();
        let c=Config::default();
        for i in 0..2000 {
            assert!(step(&mut g,Vec3::new(0.01*(i as f32*0.01).sin(),0.0,0.0),
                Vec3::ZERO,&[],&c));
            assert!(p.contains(&g.position.as_ptr())&&p.contains(&g.candidate.as_ptr()));
            assert!(q.contains(&g.previous.as_ptr())&&q.contains(&g.candidate_previous.as_ptr()));
            assert_eq!(g.stretch_multiplier.as_ptr(),l);
            assert_eq!(g.bend_multiplier.as_ptr(),b);
        }
    }
    #[test]
    fn substep_bounds_and_two_node_guide() {
        let mut g=chain(2);
        let c=Config{dt:MAX_DT, ..Config::default()};
        assert!(step(&mut g,Vec3::new(0.01,0.0,0.0),Vec3::ZERO,&[],&c));
        assert!(g.previous_dt<=STEP_DT+f32::EPSILON);
        assert_eq!(g.position[0],Vec3::new(0.01,0.0,0.0));
        g.position.pop();
        assert!(!step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&c));
    }
}
