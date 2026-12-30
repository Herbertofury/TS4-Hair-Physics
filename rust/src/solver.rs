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

/// Geometry/rig classification must verify a style before selecting it here.
/// Unknown or fully rigid styles retain original native rendering instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolverStyle { ShortAnchored, Loose, LongDrape, Coherent, Curly, AlphaCard, Ponytail }

/// Opt-in independent CPU style policy. The old Config and C ABI stay literal.
/// Twist is a signed *centerline* dihedral, not independent rod/material twist;
/// actual skinned card frames must still be handled by the rendering adapter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StylePhysics {
    pub stretch_scale: f32,
    pub bend_scale: f32,
    pub damping_scale: f32,
    pub twist_compliance: f32,
    pub shape_compliance: f32,
    pub inverse_mass_scale: f32,
    pub static_friction: f32,
    pub dynamic_friction: f32,
}
impl StylePhysics {
    /// Conservative offline presets: the measured runtime/asset profile may
    /// override any field, but no guessed style is assigned by this solver.
    pub const fn for_kind(kind: SolverStyle) -> Self {
        let (stretch,bend,damp,twist,shape,inv_mass,mu_s,mu_d)=match kind {
            SolverStyle::ShortAnchored => (0.45,0.25,1.45,2.0e-5,4.0e-6,1.0,0.42,0.24),
            SolverStyle::Loose => (1.0,1.25,0.90,4.0e-3,8.0e-4,1.0,0.28,0.16),
            SolverStyle::LongDrape => (0.75,1.15,1.20,1.5e-3,5.0e-4,0.85,0.34,0.20),
            SolverStyle::Coherent => (0.35,0.30,1.30,1.0e-5,2.0e-6,0.80,0.40,0.24),
            SolverStyle::Ponytail => (0.42,0.68,0.84,2.8e-4,4.0e-5,0.82,0.36,0.20),
            SolverStyle::Curly => (0.55,0.40,1.25,4.0e-5,8.0e-6,0.90,0.36,0.21),
            SolverStyle::AlphaCard => (0.55,0.50,1.15,7.0e-5,1.5e-5,0.95,0.30,0.18),
        };
        Self{stretch_scale:stretch,bend_scale:bend,damping_scale:damp,
            twist_compliance:twist,shape_compliance:shape,inverse_mass_scale:inv_mass,
            static_friction:mu_s,dynamic_friction:mu_d}
    }
    /// Actual per-instance wetness only, supplied by the reversible material
    /// owner. Added mass reduces inverse mass, not gravitational acceleration.
    pub fn with_wetness(mut self, wetness:f32)->Option<Self>{
        if !wetness.is_finite() || !(0.0..=1.0).contains(&wetness) {return None;}
        self.inverse_mass_scale/=1.0+0.5*wetness;
        self.damping_scale*=1.0+0.6*wetness;
        self.static_friction=(self.static_friction+0.08*wetness).min(1.0);
        self.dynamic_friction=(self.dynamic_friction+0.05*wetness).min(self.static_friction);
        if style_ok(&self) {Some(self)} else {None}
    }
}

#[derive(Debug, Clone, Default)]
pub struct Guide {
    rest: Vec<Vec3>,
    stretch_targets: Vec<f32>,
    bend_targets: Vec<f32>,
    shape_targets: Vec<f32>,
    twist_targets: Vec<Option<f32>>,
    pub position: Vec<Vec3>,
    pub previous: Vec<Vec3>,
    // Private preallocated transactional work buffers, allocated at initialize.
    candidate: Vec<Vec3>,
    candidate_previous: Vec<Vec3>,
    projection_before: Vec<Vec3>,
    stretch_multiplier: Vec<f32>,
    bend_multiplier: Vec<f32>,
    shape_multiplier: Vec<f32>,
    twist_multiplier: Vec<f32>,
    contact_offset: Vec<Vec3>,
    contact_load: Vec<f32>,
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
        g.stretch_multiplier.len()==n-1 && g.bend_multiplier.len()==n-2 &&
        g.shape_targets.len()==n.saturating_sub(3) && g.twist_targets.len()==n.saturating_sub(3) &&
        g.shape_multiplier.len()==n.saturating_sub(3) && g.twist_multiplier.len()==n.saturating_sub(3) &&
        g.contact_offset.len()==n && g.contact_load.len()==n
}
fn config_ok(c: &Config) -> bool {
    c.dt.is_finite() && (1.0e-6..=MAX_DT).contains(&c.dt) &&
        c.damping.is_finite() && (0.0..=1000.0).contains(&c.damping) &&
        c.gravity.is_finite() && c.gravity.abs()<=1.0e4 &&
        c.stretch_compliance.is_finite() && (0.0..=1.0e4).contains(&c.stretch_compliance) &&
        c.bend_compliance.is_finite() && (0.0..=1.0e4).contains(&c.bend_compliance) &&
        (1..=64).contains(&c.iterations)
}

fn style_ok(p:&StylePhysics)->bool {
    [p.stretch_scale,p.bend_scale,p.damping_scale].into_iter().all(|v|v.is_finite()&&(0.0..=100.0).contains(&v)) &&
    [p.twist_compliance,p.shape_compliance].into_iter().all(|v|v.is_finite()&&(0.0..=1.0e4).contains(&v)) &&
    p.inverse_mass_scale.is_finite()&&(0.01..=100.0).contains(&p.inverse_mass_scale) &&
    p.static_friction.is_finite()&&(0.0..=1.0).contains(&p.static_friction) &&
    p.dynamic_friction.is_finite()&&(0.0..=p.static_friction).contains(&p.dynamic_friction)
}

/// Rest-pose initialization. Invalid geometry leaves the existing guide intact.
pub fn initialize(guide: &mut Guide, points: Vec<Vec3>) -> bool {
    if !rest_ok(&points) { return false; }
    let n=points.len();
    let stretch_targets=points.windows(2).map(|p|(p[0]-p[1]).length()).collect();
    let bend_targets=points.windows(3).map(|p|(p[0]-p[2]).length()).collect();
    let shape_targets=points.windows(4).map(|p|(p[0]-p[3]).length()).collect();
    let twist_targets=points.windows(4).map(|p|torsion_data([p[0],p[1],p[2],p[3]]).map(|x|x.0)).collect();
    *guide=Guide {
        stretch_targets, bend_targets, shape_targets, twist_targets,
        position: points.clone(), previous: points.clone(), rest: points,
        candidate: vec![Vec3::ZERO; n], candidate_previous: vec![Vec3::ZERO; n],
        projection_before: vec![Vec3::ZERO; n],
        stretch_multiplier: vec![0.0; n-1], bend_multiplier: vec![0.0; n-2],
        shape_multiplier:vec![0.0;n.saturating_sub(3)],twist_multiplier:vec![0.0;n.saturating_sub(3)],
        contact_offset:vec![Vec3::ZERO;n],contact_load:vec![0.0;n],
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
    compliance: f32, h: f32, lambda: &mut f32, rest_delta: Vec3, inverse_mass:f32) -> bool
{
    let wa=if a==0 {0.0} else {inverse_mass};
    let wb=if b==0 {0.0} else {inverse_mass};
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
// Four-node signed dihedral. Analytic gradients of atan2(dot(t,cross(n0,n1)),dot(n0,n1))
// are translation/rotation invariant and do not require material frames or
// finite-difference work. Near-collinear normals are indeterminate: use the
// separate three-segment rest chord and existing stretch/bend, never invent a
// signed rest twist. This is an independent geometric XPBD implementation.
fn torsion_data(p:[Vec3;4])->Option<(f32,[Vec3;4])> {
    let a=p[1]-p[0]; let e=p[2]-p[1]; let b=p[3]-p[2];
    let aa=a.dot(a); let ee=e.dot(e); let bb=b.dot(b);
    if aa<=EPS*EPS||ee<=EPS*EPS||bb<=EPS*EPS {return None;}
    let n0=a.cross(e); let n1=e.cross(b); let nn0=n0.dot(n0); let nn1=n1.dot(n1);
    // Relative threshold avoids scale-dependent behavior on small guide units.
    if nn0<=aa*ee*1.0e-6||nn1<=ee*bb*1.0e-6 {return None;}
    let len=ee.sqrt(); let t=e/len;
    let phi=t.dot(n0.cross(n1)).atan2(n0.dot(n1));
    let g0=n0*(-len/nn0); let g3=n1*(len/nn1);
    let ta=-a.dot(e)/ee; let tb=1.0+b.dot(e)/ee;
    let g1=g0*(-(1.0-ta))+g3*(-(1.0-tb));
    let g2=g0*(-ta)+g3*(-tb);
    let g=[g0,g1,g2,g3];
    if phi.is_finite()&&g.iter().all(|v|v.finite()) {Some((phi,g))}else{None}
}
fn wrap_angle(v:f32)->f32 {
    let pi=std::f32::consts::PI;let tau=std::f32::consts::TAU;
    if v>pi {v-tau}else if v< -pi {v+tau}else{v}
}
fn torsion(x:&mut[Vec3],i:usize,target:f32,compliance:f32,h:f32,lambda:&mut f32,inverse_mass:f32, adaptive:bool)->bool {
    let Some((phi,g))=torsion_data([x[i],x[i+1],x[i+2],x[i+3]]) else {return true;};
    let alpha=compliance/(h*h);
    let mut w=0.0;for j in 0..4 {if i+j!=0 {w+=inverse_mass*g[j].dot(g[j]);}}
    if !w.is_finite()||w<=EPS {return false;}
    let mut dl=(-wrap_angle(phi-target)-alpha*(*lambda))/(w+alpha);
    if adaptive {
        // The signed-angle gradient changes sharply near straight segments.
        // Limit each nonlinear correction to its local linear neighborhood.
        // Preserve one common multiplier across all four nodes.
        let error=wrap_angle(phi-target).abs();
        if error > 0.12 { dl *= 0.12/error; }
        let len2=|a:Vec3|a.dot(a);
        let sa=len2(x[i+1]-x[i]); let sb=len2(x[i+2]-x[i+1]); let sc=len2(x[i+3]-x[i+2]);
        let span2=[sa,sa.min(sb),sb.min(sc),sc];
        let unit=dl*inverse_mass;
        let mut scale2=1.0f32;
        for j in 0..4 {
            if i+j==0 {continue}
            let shift2=g[j].dot(g[j])*(unit*unit);
            let limit=span2[j]*(0.025*0.025);
            if shift2>limit {scale2=scale2.min(limit/shift2);}
        }
        if scale2<1. {dl*=scale2.sqrt();}
    }
    if !dl.is_finite(){return false;}
    *lambda+=dl;
    for j in 0..4 {if i+j!=0 {x[i+j]+=g[j]*(inverse_mass*dl);if !bounded(x[i+j]){return false;}}}
    lambda.is_finite()
}
fn safe_normal(d: Vec3, fallback: Vec3) -> Vec3 {
    let l=bounded_norm(d);
    if l>EPS {return d/l;}
    let f=bounded_norm(fallback);
    if f>EPS {fallback/f} else {Vec3::new(1.0,0.0,0.0)}
}
// Coulomb-like tangential correction from the actual nonnegative normal
// displacement/velocity load. With no contact load or when separating, do
// not glue a guide to a surface. The normal component is untouched here.
fn friction_velocity(x:Vec3,prev:&mut Vec3,normal:Vec3,load:f32,mu_s:f32,mu_d:f32){
    let v=x-*prev;let tangent=v-normal*v.dot(normal);let speed=bounded_norm(tangent);
    if speed>EPS&&load>0.0{
        let remove=if speed<=mu_s*load {1.0}else{(mu_d*load/speed).min(1.0)};
        *prev+=tangent*remove;
    }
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
    step_impl::<false,fn(&[Vec3],&mut[Vec3])->bool,fn(&[Vec3],&mut[Vec3],f32)->bool>(guide,root,inertial_accel,spheres,cfg,None,None,None)
}

/// Opt-in style-aware centerline motion. Legacy step retains existing parity.
pub fn step_styled(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,spheres:&[Sphere],cfg:&Config,style:&StylePhysics)->bool {
    step_impl::<true,fn(&[Vec3],&mut[Vec3])->bool,fn(&[Vec3],&mut[Vec3],f32)->bool>(guide,root,inertial_accel,spheres,cfg,Some(style),None,None)
}

/// Optional certified projection happens inside the solver transaction before
/// visible state is swapped. Use only for separately qualified collision data.
/// The callback must preserve root and return false on uncertainty.
/// A failed projection leaves the prior state intact; the adapter renders native
/// hair rather than accepting an intersecting candidate. No warm allocations.
pub fn step_with_projection<F>(guide:&mut Guide, root:Vec3, inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,project:F)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool {
    step_impl::<false,F,fn(&[Vec3],&mut[Vec3],f32)->bool>(guide,root,inertial_accel,spheres,cfg,None,Some(project),None)
}
/// External contact stabilizer receives final corrected positions and mutable
/// candidate previous positions with actual velocity substep h. False or root
/// previous changes reject the entire visible transaction; no warm allocation.
pub fn step_with_projection_and_contact<F,C>(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,project:F,contact:C)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool,C:FnOnce(&[Vec3],&mut[Vec3],f32)->bool {
    step_impl::<false,F,C>(guide,root,inertial_accel,spheres,cfg,None,Some(project),Some(contact))
}
pub fn step_styled_with_projection<F>(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,style:&StylePhysics,project:F)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool {
    step_impl::<true,F,fn(&[Vec3],&mut[Vec3],f32)->bool>(guide,root,inertial_accel,spheres,cfg,Some(style),Some(project),None)
}
pub fn step_styled_with_projection_and_contact<F,C>(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,style:&StylePhysics,project:F,contact:C)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool,C:FnOnce(&[Vec3],&mut[Vec3],f32)->bool {
    step_impl::<true,F,C>(guide,root,inertial_accel,spheres,cfg,Some(style),Some(project),Some(contact))
}
fn step_impl<const STYLED:bool,F,C>(guide:&mut Guide,root:Vec3,inertial_accel:Vec3,
    spheres:&[Sphere],cfg:&Config,style:Option<&StylePhysics>,project:Option<F>,contact:Option<C>)->bool where F:FnOnce(&[Vec3],&mut[Vec3])->bool,C:FnOnce(&[Vec3],&mut[Vec3],f32)->bool {
    integrate::<STYLED, _, _, _>(guide, root, inertial_accel, spheres, cfg, style,
        project, contact, |_, _, predicted, _| predicted, None, false)
}

#[allow(clippy::too_many_arguments)]
fn integrate<const STYLED: bool, F, C, P>(guide: &mut Guide, root: Vec3, inertial_accel: Vec3,
    spheres: &[Sphere], cfg: &Config, style: Option<&StylePhysics>, project: Option<F>,
    contact: Option<C>, predict: P, tail: Option<TailSwing>, relative_drag: bool) -> bool
where F: FnOnce(&[Vec3], &mut [Vec3]) -> bool,
      C: FnOnce(&[Vec3], &mut [Vec3], f32) -> bool,
      P: Fn(usize, Vec3, Vec3, f32) -> Vec3 {
    if !bounded(root) || !bounded(inertial_accel) ||
        !storage_ok(guide) || !config_ok(cfg) ||
        !guide.previous_dt.is_finite() || !(0.0..=MAX_DT).contains(&guide.previous_dt)
    {return false;}
    if !spheres.iter().all(|s| bounded(s.center) && s.radius.is_finite() &&
        (0.0..=1.0e5).contains(&s.radius)) {return false;}
    if !guide.position.iter().chain(&guide.previous).all(|&p| bounded(p)) {return false;}

    let mut effective=*cfg;
    let mut inverse_mass=1.0;
    if STYLED {
        let Some(p)=style else{return false;};
        if !style_ok(p) {return false;}
        effective.stretch_compliance*=p.stretch_scale;
        effective.bend_compliance*=p.bend_scale;
        effective.damping*=p.damping_scale;
        inverse_mass=p.inverse_mass_scale;
        if !config_ok(&effective) {return false;}
    }
    let cfg=&effective;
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
        // Dampen motion relative to the translating Sim. A uniform boost of
        // the whole pose cannot exert a persistent sideways force. Use the
        // last interval so acceleration of the moving tie still causes lag.
        let carried = if relative_drag { (x[0] - prev[0]) * (scale * (1. - damp)) }
            else { Vec3::ZERO };
        for i in 1..x.len() {
            let now=x[i];
            let predicted = now + (now - prev[i]) * (damp * scale) + accel * (h * h);
            let predicted = if relative_drag { predicted + carried } else { predicted };
            x[i] = predict(i, now, predicted, h);
            prev[i]=now;
            if !bounded(x[i]) {return false;}
        }
        let old_tie_previous = prev[0];
        prev[0]=x[0];
        x[0]=start_root+(root-start_root)*((sub+1) as f32/substeps as f32);
        if sub+1==substeps {x[0]=root;}
        if let Some(swing) = tail {
            // At the pin there is no mass, but the exact first segment
            // integral needs its unconstrained end velocity and body force.
            let free = prev[0] + (prev[0] - old_tie_previous) * scale + accel * (h * h);
            if !swing.project(x, prev, &guide.stretch_targets, free) { return false; }
        }
        guide.stretch_multiplier.fill(0.0);
        guide.bend_multiplier.fill(0.0);
        let styled_contacts=STYLED&&!spheres.is_empty();
        if STYLED{guide.shape_multiplier.fill(0.0);guide.twist_multiplier.fill(0.0);}
        if styled_contacts{guide.contact_offset.fill(Vec3::ZERO);guide.contact_load.fill(0.0);}
        for _ in 0..cfg.iterations {
            if STYLED {
                let Some(p)=style else{return false;};
                for i in 0..x.len().saturating_sub(3) {
                    if let Some(target)=guide.twist_targets[i] {
                        if !torsion(x,i,target,p.twist_compliance,h,&mut guide.twist_multiplier[i],inverse_mass,relative_drag){return false;}
                    }
                    let d=guide.rest[i]-guide.rest[i+3];
                    if !distance(x,i,i+3,guide.shape_targets[i],p.shape_compliance,h,&mut guide.shape_multiplier[i],d,inverse_mass){return false;}
                }
            }
            for i in 1..x.len()-1 {
                let d=guide.rest[i-1]-guide.rest[i+1];
                if !distance(x,i-1,i+1,guide.bend_targets[i-1],cfg.bend_compliance,h,
                    &mut guide.bend_multiplier[i-1],d,inverse_mass) {return false;}
            }
            for i in 1..x.len() {
                let d=guide.rest[i-1]-guide.rest[i];
                if !distance(x,i-1,i,guide.stretch_targets[i-1],cfg.stretch_compliance,h,
                    &mut guide.stretch_multiplier[i-1],d,inverse_mass) {return false;}
            }
            if styled_contacts {guide.projection_before.copy_from_slice(x);}
            if !collide(x,prev,spheres) {return false;}
            if styled_contacts {for i in 1..x.len(){
                let d=x[i]-guide.projection_before[i];guide.contact_offset[i]+=d;guide.contact_load[i]+=bounded_norm(d);
            }}
        }
        // Opt-in: remove collision projection displacement from the inferred
        // velocity, preserving physical outward motion and avoiding push-out
        // rebound. Apply Coulomb-like tangential friction once per node below.
        if styled_contacts {for i in 1..x.len(){prev[i]+=guide.contact_offset[i];}}
        // Suppress only inward normal velocity after the final contact pass.
        for i in 1..x.len() {
            let mut strongest:Option<(Vec3,f32)>=None;
            for s in spheres {
                if s.radius==0.0 {continue;}
                let d=x[i]-s.center;
                if bounded_norm(d)>s.radius+EPS {continue;}
                let n=safe_normal(d,prev[i]-s.center);
                let inward=(x[i]-prev[i]).dot(n);
                if inward<0.0 {prev[i]+=n*inward;}
                if styled_contacts {
                    let load=guide.contact_load[i]+(-inward).max(0.0);
                    if strongest.map_or(true,|(_,old)|load>old){strongest=Some((n,load));}
                }
            }
            if STYLED {if let (Some(p),Some((normal,load)))=(style,strongest) {
                friction_velocity(x[i],&mut prev[i],normal,load,p.static_friction,p.dynamic_friction);
            }}
        }
        if !prev.iter().all(|&p| bounded(p)) {return false;}
        prior=h;
    }
    if let Some(project)=project {
        // A Gauss-Seidel sweep can leave significant relative stretch in
        // short links between longer spans on dense cards. Reconstruct from
        // the pinned end before continuous collision certification. Move the
        // history by the correction too, avoiding added rebound velocity.
        if STYLED && relative_drag && cfg.stretch_compliance==0. && spheres.is_empty(){
            for i in 1..x.len(){
                let target=guide.stretch_targets[i-1];
                let segment=x[i]-x[i-1];
                let current=bounded_norm(segment);
                if (current-target).abs()<=target*0.02+EPS{continue}
                if current<=EPS || current>target*2. || current<target*0.5{return false}
                let corrected=x[i-1]+segment*(target/current);
                prev[i]+=corrected-x[i];
                x[i]=corrected;
            }
        }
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
    if let Some(contact)=contact {
        let root_previous=prev[0];
        if !contact(x,prev,h)||prev[0]!=root_previous||!prev.iter().all(|&p|bounded(p)){return false;}
    }
    // Commit only a valid solve. The swaps preserve allocation capacities.
    std::mem::swap(&mut guide.position,&mut guide.candidate);
    std::mem::swap(&mut guide.previous,&mut guide.candidate_previous);
    guide.previous_dt=h;
    true
}

use crate::capsule::{project_guide, Capsule, CapsuleScratch, ProjectionConfig, ProjectionReport};
use crate::contact::{stabilize_capsule_contact, ContactConfig, ContactReport, ContactScratch};

/// Uniform line-density moments, integrated over the original edge lengths.
/// This keeps timing independent of tessellation. For a straight lock the
/// compound pendulum length is 2L/3 for any nondegenerate partition.
#[derive(Clone, Copy)]
struct DriveGeometry {
    kind: SolverStyle,
    length: f32,
    pendulum: f32,
    straightness: f32,
}
impl DriveGeometry {
    fn measure(g: &Guide, kind: SolverStyle) -> Self {
        let mut first = Vec3::ZERO;
        let mut length = 0.;
        let mut second = 0.;
        for (edge, &ds) in g.rest.windows(2).zip(&g.stretch_targets) {
            let a = edge[0] - g.rest[0];
            let b = edge[1] - g.rest[0];
            length += ds;
            first += (a + b) * (0.5 * ds);
            second += (a.dot(a) + a.dot(b) + b.dot(b)) * (ds / 3.);
        }
        let straightness = (g.rest[g.rest.len()-1] - g.rest[0]).length() / length;
        // A curled-back strand with its centre at the pivot has no gravity
        // moment. Bound the elastic response using arc length in that case.
        let pendulum = (second / first.length().max(f32::MIN_POSITIVE)).min(length);
        Self { kind, length, pendulum, straightness: straightness.min(1.) }
    }

    fn tailor(self, mut style: StylePhysics) -> StylePhysics {
        if matches!(self.kind, SolverStyle::Ponytail | SolverStyle::LongDrape
            | SolverStyle::ShortAnchored | SolverStyle::Loose | SolverStyle::AlphaCard) {
            // Less bending compliance near a short cut, and retain more of
            // the authored shape when the rest curve folds back on itself.
            let span = (self.length / 0.3).clamp(0.2, 3.);
            style.bend_scale = (style.bend_scale * span.sqrt()).min(100.);
            style.shape_compliance = (style.shape_compliance * span
                * (0.4 + 0.6 * self.straightness)).min(1e4);
        }
        style
    }

    fn swing(self, style: &StylePhysics) -> Option<TailSwing> {
        if self.kind != SolverStyle::Ponytail { return None; }
        let coherence = 1. / (1. + 0.12 * style.bend_scale + 0.15 * (1. - self.straightness));
        Some(TailSwing { coherence })
    }

    fn response(self, proximal: f32, style: &StylePhysics) -> Option<(f32,f32)> {
        // Elastic pose attachment and relative damping only. Gravity and
        // tie acceleration already generate the physical pendulum torque.
        let frequency = (9.81 / self.pendulum.max(0.003)).sqrt();
        let p2 = proximal * proximal;
        let (factor, damping) = match self.kind {
            SolverStyle::Ponytail => (0.20 + 0.60 * p2, 0.70),
            SolverStyle::ShortAnchored => (4.8 + 6.0 * p2, 1.95),
            SolverStyle::LongDrape => (0.92 + 4.8 * p2, 1.45),
            SolverStyle::Loose => (1.45 + 3.8 * p2, 1.55),
            // A short card has much less rotational inertia than a long
            // ribbon. Increase its pose-relative bending frequency and
            // damp local modes before solving the continuous constraints.
            SolverStyle::AlphaCard => {
                let ratio=(0.12/self.length).clamp(0.55,3.);
                (1.6*ratio + 4.2*p2, 1.75)
            },
            _ => return None,
        };
        let stiffness = (style.inverse_mass_scale / style.bend_scale.max(0.1)).sqrt();
        Some(((frequency * factor * stiffness).min(450.), damping))
    }
}

#[derive(Clone, Copy)]
struct TailSwing { coherence: f32 }

impl TailSwing {
    /// Project predicted *relative* displacement onto common swing around
    /// the moving tie. This is the perpendicular angular momentum mode of
    /// a slender bundle, leaving residual independent flex and tip motion.
    /// Apply before XPBD, swept CCD, friction and the final mesh certificate.
    fn project(self, x: &mut [Vec3], old: &[Vec3], lengths: &[f32], free_tie: Vec3) -> bool {
        let mut torque = Vec3::ZERO;
        let mut moment = 0.;
        let mut r = Vec3::ZERO;
        let mut u = free_tie - x[0];
        for (j, &ds) in lengths.iter().enumerate() {
            let q = old[j+1] - old[0];
            let v = (x[j+1] - x[0]) - q;
            torque += (r.cross(2. * u + v) + q.cross(u + 2. * v)) * (ds / 6.);
            moment += (r.dot(r) + r.dot(q) + q.dot(q)) * (ds / 3.);
            r = q;
            u = v;
        }
        if !moment.is_finite() || moment <= f32::MIN_POSITIVE { return false; }
        let rotation = torque / moment;
        let angle = bounded_norm(rotation);
        if !angle.is_finite() || angle > std::f32::consts::FRAC_PI_2 { return false; }
        // Rodrigues keeps a rigid prediction length-preserving. The small
        // angle expansion avoids normalizing a stationary axis.
        let (s, c) = if angle < 1e-3 { (1., 0.5) }
            else { let (sin, cos) = angle.sin_cos(); (sin / angle, (1. - cos)/(angle*angle)) };
        for j in 1..x.len() {
            let r = old[j] - old[0];
            let tangent = rotation.cross(r);
            let swung = x[0] + r + tangent * s + rotation.cross(tangent) * c;
            x[j] += (swung - x[j]) * self.coherence;
            if !bounded(x[j]) { return false; }
        }
        true
    }
}

/// One guide owned by one qualified pose stream. The adapter supplies roots and
/// colliders in the same space and verifies generations and mesh contact before
/// drawing. No retained reference to game memory or frame inputs.
pub struct DrivenGuide {
    guide: Guide,
    dynamics: Option<DriveGeometry>,
    last_pose: Vec<Vec3>,
    saved_pose: Vec<Vec3>,
    arc_fraction: Vec<f32>,
    unprojected: Vec<Vec3>,
    unstabilized: Vec<Vec3>,
    surface_recheck: Vec<Vec3>,
    saved_positions: Vec<Vec3>,
    saved_previous: Vec<Vec3>,
    saved_dt: Option<f32>,
    swept: Vec<Capsule>,
    projection_scratch: CapsuleScratch,
    contact_scratch: ContactScratch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrivenReport {
    pub substeps: u32,
    pub samples: u32,
    pub pair_checks: u32,
    pub active_constraints: u32,
    pub max_correction: f32,
    pub max_residual_inward_speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrivenError {
    Invalid,
    StaleRoot,
    StalePose,
    Capacity,
    Surface(usize),
    CorrectionLimit(usize),
    VelocityLimit(usize),
    Projection(usize, ProjectionReport),
    Contact(usize, ContactReport),
    Constraint(usize),
}

impl DrivenGuide {
    fn parameterize(segments: &[f32], arc: &mut [f32]) {
        let total: f32 = segments.iter().sum();
        let mut length = 0.;
        for (out, segment) in arc[1..].iter_mut().zip(segments) {
            length += *segment;
            *out = length / total;
        }
    }

    /// Preallocate off the draw thread. Capacity refers to the complete set
    /// of relevant capsules, never permission to drop excess colliders.
    pub fn new(points: Vec<Vec3>, capsule_capacity: usize) -> Option<Self> {
        let n = points.len();
        let mut guide = Guide::default();
        if capsule_capacity > 1_000_000 || !initialize(&mut guide, points) {
            return None;
        }
        let mut arc_fraction = vec![0.; n];
        Self::parameterize(&guide.stretch_targets, &mut arc_fraction);
        Some(Self {
            dynamics: None,
            last_pose: guide.position.clone(),
            saved_pose: guide.position.clone(),
            arc_fraction,
            unprojected: vec![Vec3::ZERO; n],
            unstabilized: vec![Vec3::ZERO; n],
            surface_recheck: vec![Vec3::ZERO; n],
            guide,
            saved_positions: vec![Vec3::ZERO; n],
            saved_previous: vec![Vec3::ZERO; n],
            saved_dt: None,
            swept: vec![Capsule::default(); capsule_capacity],
            projection_scratch: CapsuleScratch::new(n),
            contact_scratch: ContactScratch::new(n),
        })
    }

    pub fn positions(&self) -> &[Vec3] { &self.guide.position }

    /// The first point must be the qualified moving tie for a ponytail,
    /// or the pinned scalp anchor for an ordinary lock. All lengths are
    /// in the same metre-normalized space as Config::gravity. No style
    /// is inferred from the floating-point values of a custom preset.
    pub fn new_styled(points: Vec<Vec3>, capsule_capacity: usize, kind: SolverStyle) -> Option<Self> {
        let mut result = Self::new(points, capsule_capacity)?;
        result.dynamics = Some(DriveGeometry::measure(&result.guide, kind));
        Some(result)
    }

    /// Read-only integrator history for private exact replay checks.
    pub(crate) fn history(&self) -> (&[Vec3], f32) {
        (&self.guide.previous, self.guide.previous_dt)
    }

    /// Rebase the same topology at an authoritative pose after teleport or
    /// discontinuity. A changed profile/topology needs a new guide.
    pub fn reset(&mut self, points: &[Vec3]) -> bool {
        let g = &mut self.guide;
        if points.len() != g.rest.len() || !rest_ok(points) { return false; }
        g.position.copy_from_slice(points);
        g.previous.copy_from_slice(points);
        g.rest.copy_from_slice(points);
        g.previous_dt = 0.0;
        for (d, p) in g.stretch_targets.iter_mut().zip(points.windows(2)) {
            *d = (p[0] - p[1]).length();
        }
        for (d, p) in g.bend_targets.iter_mut().zip(points.windows(3)) {
            *d = (p[0] - p[2]).length();
        }
        for (i, p) in points.windows(4).enumerate() {
            g.shape_targets[i] = (p[0] - p[3]).length();
            g.twist_targets[i] = torsion_data([p[0], p[1], p[2], p[3]]).map(|x| x.0);
        }
        Self::parameterize(&g.stretch_targets, &mut self.arc_fraction);
        if let Some(d) = self.dynamics {
            self.dynamics = Some(DriveGeometry::measure(g, d.kind));
        }
        self.last_pose.copy_from_slice(points);
        self.saved_dt = None;
        true
    }

    /// Undo this guide's successful frame when a sibling guide, deformation
    /// or full realized mesh check rejects. A failed step already rolls back.
    pub fn rollback(&mut self) -> bool {
        let Some(dt) = self.saved_dt.take() else { return false; };
        std::mem::swap(&mut self.last_pose, &mut self.saved_pose);
        std::mem::swap(&mut self.guide.position, &mut self.saved_positions);
        std::mem::swap(&mut self.guide.previous, &mut self.saved_previous);
        self.guide.previous_dt = dt;
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, previous_root: Vec3, root: Vec3, inertia: Vec3,
        capsules: &[Capsule], cfg: &Config, style: &StylePhysics, projection: &ProjectionConfig,
    ) -> Result<DrivenReport, DrivenError> {
        self.step_with_surfaces(previous_root, root, inertia, capsules, cfg, style, projection,
            |_, _, _, _| true)
    }

    /// Sample the same linear pose interval for roots, surfaces and capsules.
    /// Projection and relative velocity run at every physics substep. The
    /// surface callback receives zero-based index, total, old and proposed
    /// positions. It must preserve the root and reject unresolved motion.
    /// The callback may run a second time after a capsule projection; it
    /// must be idempotent when the candidate is already clear and must not
    /// mutate external state. Full realized mesh proof remains mandatory.
    #[allow(clippy::too_many_arguments)]
    pub fn step_with_surfaces<F>(&mut self, previous_root: Vec3, root: Vec3, inertia: Vec3,
        capsules: &[Capsule], cfg: &Config, style: &StylePhysics, projection: &ProjectionConfig,
        surfaces: F,
    ) -> Result<DrivenReport, DrivenError>
    where F: FnMut(usize, usize, &[Vec3], &mut [Vec3]) -> bool {
        self.step_with_contacts(previous_root, root, inertia, capsules, cfg, style, projection,
            surfaces, |_, _, _, _, _, _| true)
    }

    /// The second callback stabilizes surface velocity in the sampled pose.
    /// It must be idempotent once resolved. Recheck after any capsule impulse
    /// so a later response cannot silently cancel an earlier constraint.
    #[allow(clippy::too_many_arguments)]
    pub fn step_with_contacts<F, C>(&mut self, previous_root: Vec3, root: Vec3, inertia: Vec3,
        capsules: &[Capsule], cfg: &Config, style: &StylePhysics, projection: &ProjectionConfig,
        surfaces: F, surface_velocity: C,
    ) -> Result<DrivenReport, DrivenError>
    where F: FnMut(usize, usize, &[Vec3], &mut [Vec3]) -> bool,
          C: FnMut(usize, usize, &[Vec3], &mut [Vec3], f32, ContactConfig) -> bool {
        self.advance(previous_root, root, inertia, capsules, cfg, style, projection,
            surfaces, surface_velocity, None)
    }

    /// Absolute undeformed sampled world positions in guide order. Validate
    /// non-root continuity too. Reset on discontinuities and replace the
    /// guide whenever identity or topology changes.
    #[allow(clippy::too_many_arguments)]
    pub fn step_posed<F, C>(&mut self, previous_pose: &[Vec3], current_pose: &[Vec3], inertia: Vec3,
        capsules: &[Capsule], cfg: &Config, style: &StylePhysics, projection: &ProjectionConfig,
        surfaces: F, surface_velocity: C,
    ) -> Result<DrivenReport, DrivenError>
    where F: FnMut(usize, usize, &[Vec3], &mut [Vec3]) -> bool,
          C: FnMut(usize, usize, &[Vec3], &mut [Vec3], f32, ContactConfig) -> bool {
        self.saved_dt = None;
        if previous_pose != self.last_pose { return Err(DrivenError::StalePose); }
        if current_pose.len() != previous_pose.len() || !rest_ok(current_pose) {
            return Err(DrivenError::Invalid);
        }
        self.advance(previous_pose[0], current_pose[0], inertia, capsules, cfg, style, projection,
            surfaces, surface_velocity, Some((previous_pose, current_pose)))
    }

    #[allow(clippy::too_many_arguments)]
    fn advance<F, C>(&mut self, previous_root: Vec3, root: Vec3, inertia: Vec3,
        capsules: &[Capsule], cfg: &Config, style: &StylePhysics, projection: &ProjectionConfig,
        mut surfaces: F, mut surface_velocity: C, pose: Option<(&[Vec3], &[Vec3])>,
    ) -> Result<DrivenReport, DrivenError>
    where F: FnMut(usize, usize, &[Vec3], &mut [Vec3]) -> bool,
          C: FnMut(usize, usize, &[Vec3], &mut [Vec3], f32, ContactConfig) -> bool {
        self.saved_dt = None;
        if !bounded(root) || !bounded(inertia) || !config_ok(cfg) || !style_ok(style) {
            return Err(DrivenError::Invalid);
        }
        if previous_root != self.guide.position[0] { return Err(DrivenError::StaleRoot); }
        if capsules.len() > self.swept.len() { return Err(DrivenError::Capacity); }
        let tailored = self.dynamics.map(|d| d.tailor(*style));
        let style = tailored.as_ref().unwrap_or(style);
        let swing = self.dynamics.and_then(|d| d.swing(style));
        self.saved_positions.copy_from_slice(&self.guide.position);
        self.saved_previous.copy_from_slice(&self.guide.previous);
        self.saved_pose.copy_from_slice(&self.last_pose);
        self.saved_dt = Some(self.guide.previous_dt);
        let count = ((cfg.dt / STEP_DT).ceil() as usize).max(1);
        let sub = Config { dt: cfg.dt / count as f32, ..*cfg };
        let friction = ContactConfig {
            static_friction: style.static_friction,
            dynamic_friction: style.dynamic_friction,
            ..ContactConfig::from_projection(projection)
        };
        let mut out = DrivenReport::default();
        let sample = |a: Vec3, b: Vec3, t: usize| {
            if t == 0 { a } else if t == count { b }
            else { a + (b - a) * (t as f32 / count as f32) }
        };
        for i in 0..count {
            let swept = &mut self.swept[..capsules.len()];
            for (s, c) in swept.iter_mut().zip(capsules) {
                *s = Capsule {
                    previous_a: sample(c.previous_a, c.current_a, i),
                    previous_b: sample(c.previous_b, c.current_b, i),
                    current_a: sample(c.previous_a, c.current_a, i + 1),
                    current_b: sample(c.previous_b, c.current_b, i + 1),
                    radius: c.radius,
                };
            }
            let anchor = sample(previous_root, root, i + 1);
            let mut projection_error = None;
            let mut contact_error = None;
            let ok = integrate::<true, _, _, _>(
                &mut self.guide, anchor, inertia, &[], &sub, Some(style),
                Some(|old: &[Vec3], x: &mut [Vec3]| {
                    self.unprojected.copy_from_slice(x);
                    if !surfaces(i, count, old, x) || x[0] != anchor {
                        projection_error = Some(DrivenError::Surface(i));
                        return false;
                    }
                    // Bound the surface response and total correction even
                    // when two contact solvers push in different directions.
                    let peak = |corrected: &[Vec3]| corrected.iter().zip(&self.unprojected)
                        .map(|(&a, &b)| bounded_norm(a - b)).fold(0., f32::max);
                    let surface_delta = peak(x);
                    if surface_delta > projection.max_correction {
                        projection_error = Some(DrivenError::CorrectionLimit(i));
                        return false;
                    }
                    let p = project_guide(old, x, swept, projection, &mut self.projection_scratch);
                    if !p.accepted() {
                        projection_error = Some(DrivenError::Projection(i, p));
                        return false;
                    }
                    out.samples += p.samples;
                    let total = if surface_delta > 0. { peak(x) } else { p.max_correction };
                    if total > projection.max_correction {
                        projection_error = Some(DrivenError::CorrectionLimit(i));
                        return false;
                    }
                    out.max_correction = out.max_correction.max(p.max_correction).max(total).max(surface_delta);
                    // A capsule projection can undo the earlier posed-surface
                    // clearance. Recheck only when it actually moved a node.
                    // If posed projection itself needs to change the candidate,
                    // reject this substep rather than undoing capsule clearance.
                    // Use preallocated recheck scratch; no hot allocation.
                    if p.max_correction > 0. {
                        self.surface_recheck.copy_from_slice(x);
                        if !surfaces(i, count, old, x) || x != self.surface_recheck.as_slice() {
                            projection_error = Some(DrivenError::Surface(i));
                            return false;
                        }
                    }
                    true
                }),
                Some(|x: &[Vec3], history: &mut [Vec3], h| {
                    self.unstabilized.copy_from_slice(history);
                    let exceeds_limit = |updated: &[Vec3]| updated.iter().zip(&self.unstabilized)
                        .any(|(&a, &b)| bounded_norm(a - b) > friction.max_velocity_change * h);
                    for _ in 0..=friction.iterations {
                        if !surface_velocity(i, count, x, history, h, friction) {
                            contact_error = Some(DrivenError::Surface(i));
                            return false;
                        }
                        if exceeds_limit(history) {
                            contact_error = Some(DrivenError::VelocityLimit(i));
                            return false;
                        }
                        let c = stabilize_capsule_contact(x, history, swept, sub.dt, h,
                            &friction, &mut self.contact_scratch);
                        if !c.accepted() {
                            contact_error = Some(DrivenError::Contact(i, c));
                            return false;
                        }
                        out.pair_checks += c.pair_checks;
                        if c.max_velocity_change != 0. && exceeds_limit(history) {
                            contact_error = Some(DrivenError::VelocityLimit(i));
                            return false;
                        }
                        if c.max_velocity_change == 0.0 {
                            out.active_constraints += c.active_constraints;
                            out.max_residual_inward_speed = out.max_residual_inward_speed.max(c.max_residual_inward_speed);
                            return true;
                        }
                    }
                    contact_error = Some(DrivenError::Constraint(i));
                    false
                }),
                |j, now, predicted, h| {
                    let Some((before, after)) = pose else { return predicted; };
                    let a = sample(before[j], after[j], i);
                    let b = sample(before[j], after[j], i + 1);
                    // Implicit damped attachment to the moving rest shape.
                    // Taper by arc length. Relative damping preserves uniform
                    // co-motion. Enforce shape and contacts after prediction.
                    let proximal = 1. - self.arc_fraction[j];
                    let (omega, damping) = self.dynamics.and_then(|d| d.response(proximal, style))
                        .unwrap_or_else(|| ((12. + 36. * proximal * proximal)
                        * (style.inverse_mass_scale / style.bend_scale.max(0.1)).sqrt(), 1.4));
                    let wh = omega * h;
                    let spring = wh * wh;
                    let drag = damping * wh;
                    predicted + ((b - predicted) * spring
                        + ((b - a) - (predicted - now)) * drag) / (1. + spring + drag)
                },
                swing,
                self.dynamics.is_some(),
            );
            if !ok {
                self.rollback();
                return Err(projection_error.or(contact_error).unwrap_or(DrivenError::Constraint(i)));
            }
            out.substeps += 1;
        }
        if let Some((_, current)) = pose {
            self.last_pose.copy_from_slice(current);
        } else {
            let delta = root - previous_root;
            for p in &mut self.last_pose { *p += delta; }
            self.last_pose[0] = root;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn swinging(kind: SolverStyle, length: f32, hz: usize, sign: f32)
        -> (Vec<f32>, f32) {
        // Translate the tie once over 100 ms, then hold the exact same pose.
        // This is input kinematics only; there is no prescribed hair motion.
        let pose = |i: usize| {
            let t = (i as f32 / hz as f32 * 10.).min(1.);
            let x = sign * 0.01 * t * t * (3. - 2. * t);
            [0.,0.2,0.4,0.6,0.8,1.].map(|s| Vec3::new(x, 0., -length * s))
        };
        let mut g=DrivenGuide::new_styled(pose(0).to_vec(), 0, kind).unwrap();
        let cfg=Config { dt: 1. / hz as f32, ..Config::default() };
        let s=StylePhysics::for_kind(kind);
        let mut lag=vec![0.];
        let mut stretch=0f32;
        for tick in 1..=hz*5 {
            let p = pose(tick);
            g.step_posed(&pose(tick-1), &p, Vec3::ZERO, &[], &cfg, &s, &ProjectionConfig::default(),
                |_,_,_,_|true, |_,_,_,_,_,_|true).unwrap();
            assert_eq!(g.positions()[0],p[0]);
            lag.push(g.positions()[5].x - p[0].x);
            for edge in g.positions().windows(2) {
                let ratio = (edge[1]-edge[0]).length() * 5. / length;
                stretch = stretch.max((ratio - 1.).abs());
            }
        }
        (lag,stretch)
    }

    #[test]
    fn ponytail_signed_swing_and_settling_are_distinct_from_a_braid() {
        let (tail,stretch)=swinging(SolverStyle::Ponytail,0.4,120,1.);
        let (mirror,_)=swinging(SolverStyle::Ponytail,0.4,120,-1.);
        let (braid,_)=swinging(SolverStyle::Coherent,0.4,120,1.);
        let (short,short_stretch)=swinging(SolverStyle::ShortAnchored,0.045,120,1.);
        let (flow,_)=swinging(SolverStyle::LongDrape,0.4,120,1.);
        let peak=|x:&[f32]| x.iter().map(|v|v.abs()).fold(0.,f32::max);
        eprintln!("100 ms lag: tail {} braid {} short {} flow {}, stretch {stretch} short {short_stretch} rest {}",
            tail[12],braid[12],short[12],flow[12],peak(&tail[480..]));
        assert!(tail[12] < -0.005);
        assert!(tail.iter().zip(mirror).all(|(a,b)|(a+b).abs()<1e-6));
        assert!(tail[12].abs()>braid[12].abs());
        assert!(peak(&short)<0.25*peak(&flow));
        assert!(stretch<0.05 && short_stretch<0.05);
        assert!(peak(&tail[480..])<0.0005);
    }

    #[test]
    fn ponytail_moments_are_independent_of_resampling_and_follow_reset() {
        let rest = |s: &[f32]| s.iter().map(|&z|Vec3::new(0.,0.,-z)).collect::<Vec<_>>();
        for knots in [&[0.,0.3][..], &[0.,0.005,0.015,0.14,0.3]] {
            let mut tail = DrivenGuide::new_styled(rest(knots), 0, SolverStyle::Ponytail).unwrap();
            assert!((tail.dynamics.unwrap().pendulum - 0.2).abs() < 1e-6);
            let next: Vec<_> = rest(knots).into_iter().map(|p| p * 2.).collect();
            assert!(tail.reset(&next));
            assert!((tail.dynamics.unwrap().pendulum - 0.4).abs() < 1e-6);
        }
    }

    #[test]
    fn ponytail_uniform_translation_creates_no_fictitious_drag() {
        let delta = Vec3::new(0.00390625,0.,0.);
        let pose = |i: f32| [0.,0.125,0.25,0.375].map(|z| Vec3::new(0.,0.,-z) + delta * i);
        let mut tail = DrivenGuide::new_styled(pose(0.).to_vec(),0,SolverStyle::Ponytail).unwrap();
        let cfg = Config { gravity:0., ..Config::default() };
        let style = StylePhysics::for_kind(SolverStyle::Ponytail);
        // A Galilean boost applies to both current and previous positions.
        tail.guide.previous.copy_from_slice(&pose(-1.));
        tail.guide.previous_dt = cfg.dt;
        for i in 0..240 {
            let current = pose(i as f32+1.);
            tail.step_posed(&pose(i as f32), &current, Vec3::ZERO, &[], &cfg, &style,
                &ProjectionConfig::default(), |_,_,_,_|true, |_,_,_,_,_,_|true).unwrap();
            assert_eq!(tail.positions(), current);
        }
    }

    #[test]
    fn ponytail_contact_is_transactional_and_does_not_rebound_at_rest() {
        let (base,mut cfg,_,p,mut hand)=driven_fixture();
        let rest = base.positions();
        let mut tail = DrivenGuide::new_styled(rest.to_vec(),1,SolverStyle::Ponytail).unwrap();
        let style=StylePhysics::for_kind(SolverStyle::Ponytail);
        let pushed=tail.step_posed(rest,rest,Vec3::ZERO,&[hand],&cfg,&style,&p,
            |_,_,_,_|true, |_,_,_,_,_,_|true).unwrap();
        assert!(pushed.active_constraints>0 && tail.positions()[2].x>0.0078);
        assert!(tail.rollback());
        assert_eq!(tail.positions(),rest);
        cfg.dt=STEP_DT;
        hand.current_a.x=-hand.radius;
        hand.current_b=hand.current_a;
        hand.previous_a=hand.current_a;
        hand.previous_b=hand.current_b;
        for _ in 0..600 {
            tail.step_posed(rest,rest,Vec3::new(-2.,0.,0.),&[hand],&cfg,&style,&p,
                |_,_,_,_|true, |_,_,_,_,_,_|true).unwrap();
            let tip=tail.positions()[2];
            let gap=(tip-hand.current_a).length()-hand.radius;
            assert!(gap>=-p.tolerance && gap<0.0003, "resting gap {gap}");
            let lift=(tip.x-tail.guide.previous[2].x)/cfg.dt;
            assert!(lift<0.002,"stationary contact rebound {lift}");
        }
    }

    #[test]
    fn ponytail_frequency_follows_measured_length_and_is_rate_stable() {
        let period=|lag:&[f32]| {
            let crossings:Vec<_>=lag.windows(2).enumerate()
                .filter(|(_,w)|w[0]<0.&&w[1]>=0.).map(|(i,_)|i).collect();
            (crossings[1]-crossings[0]) as f32 / 120.
        };
        let (long,_)=swinging(SolverStyle::Ponytail,0.4,120,1.);
        let (short,_)=swinging(SolverStyle::Ponytail,0.2,120,1.);
        eprintln!("swing periods .4 m {} s, .2 m {} s",period(&long),period(&short));
        assert!((1.2..1.7).contains(&(period(&long)/period(&short))));
        for hz in [30,60,144] {
            let (lag,stretch)=swinging(SolverStyle::Ponytail,0.4,hz,1.);
            let mut mse=0.;
            for (i,tip) in long.iter().enumerate() {
                let frame=i*hz/120;
                let fraction=(i*hz%120)as f32 / 120.;
                let value=lag[frame]+(lag[(frame+1).min(lag.len()-1)]-lag[frame])*fraction;
                mse+=(tip-value)*(tip-value);
            }
            let rms=(mse/long.len() as f32).sqrt();
            eprintln!("{hz} Hz vs 120 Hz RMS {rms} m, stretch {stretch}");
            assert!(rms<0.001 && stretch < 0.05);
        }
    }


    fn driven_fixture() -> (DrivenGuide, Config, StylePhysics, ProjectionConfig, Capsule) {
        let g = DrivenGuide::new(vec![Vec3::ZERO, Vec3::new(0., 0., -0.1),
            Vec3::new(0., 0., -0.2)], 1).unwrap();
        let cfg = Config { gravity: 0., dt: 1. / 60., ..Config::default() };
        let style = StylePhysics::for_kind(SolverStyle::LongDrape);
        let p = ProjectionConfig { margin: 0., ..ProjectionConfig::default() };
        let tip = |x| Vec3::new(x, 0., -0.2);
        let hand = Capsule { previous_a: tip(-0.032), previous_b: tip(-0.032),
            current_a: tip(-0.022), current_b: tip(-0.022), radius: 0.03 };
        (g, cfg, style, p, hand)
    }

    #[test]
    fn driven_contact_changes_motion_and_rejects_cross_instance_history() {
        let (mut g, cfg, style, p, mut hand) = driven_fixture();
        let z = Vec3::ZERO;
        let rest = g.positions().to_vec();
        let report = g.step(z, z, z, &[hand], &cfg, &style, &p).unwrap();
        assert_eq!(report.substeps, 2);
        assert!(report.samples > 0 && report.active_constraints > 0, "{report:?}");
        assert!(g.positions()[2].x >= 0.0079);
        assert_eq!(g.positions()[0], z);
        assert!(g.rollback());
        assert!(!g.rollback());
        assert_eq!(g.positions(), rest);
        assert_eq!(g.guide.previous, rest);
        hand.current_a = hand.previous_a;
        hand.current_b = hand.previous_b;
        g.step(z, z, z, &[hand], &cfg, &style, &p).unwrap();
        assert_eq!(g.positions(), rest);
        assert_eq!(g.step(hand.previous_a, z, z, &[hand], &cfg, &style, &p), Err(DrivenError::StaleRoot));
        assert_eq!(g.step(z, z, z, &[hand, hand], &cfg, &style, &p), Err(DrivenError::Capacity));
    }

    #[test]
    fn driven_late_surface_failure_restores_entire_frame() {
        let (mut g, cfg, style, p, hand) = driven_fixture();
        let z = Vec3::ZERO;
        let rest = g.positions().to_vec();
        let mut calls = 0;
        let r = g.step_with_contacts(z, z, z, &[hand], &cfg, &style, &p,
            |i, n, prev, _| {
                assert_eq!(n, 2);
                if i == 1 { assert!(prev[2].x > 0.); }
                calls += 1;
                true
            },
            |i, _, _, _, h, c| {
                assert_eq!(h, STEP_DT);
                assert_eq!(c.dynamic_friction, style.dynamic_friction);
                i == 0
            });
        assert_eq!(r, Err(DrivenError::Surface(1)));
        assert_eq!(calls, 4);
        assert_eq!(g.positions(), rest);
        assert_eq!(g.guide.previous, rest);
        assert_eq!(g.guide.previous_dt, 0.);
        assert!(!g.rollback());
    }

    #[test]
    fn driven_posed_render_schedules_and_discontinuities() {
        // Metre fixture, R = 100 mm. Same smooth root motion, identical
        // physical time sampled at 720 Hz ticks and compared at 120 Hz.
        let pose = |tick: usize| {
            let x = 0.01 * (std::f32::consts::TAU * tick as f32 / 720.).sin();
            [Vec3::new(x, 0., 0.), Vec3::new(x, 0., -0.1), Vec3::new(x, 0., -0.2)]
        };
        let trace = |schedule: &[usize]| {
            let (_, mut cfg, style, p, _) = driven_fixture();
            cfg.gravity = 9.81;
            let mut g = DrivenGuide::new(pose(0).to_vec(), 0).unwrap();
            let mut trace = Vec::new();
            let mut tick = 0;
            let mut next = 6;
            for &delta in schedule.iter().cycle() {
                let end = (tick + delta).min(720 * 4);
                let old_tip = g.positions()[2];
                cfg.dt = (end - tick) as f32 / 720.;
                g.step_posed(&pose(tick), &pose(end), Vec3::ZERO, &[], &cfg, &style, &p,
                    |_, _, _, _| true, |_, _, _, _, _, _| true).unwrap();
                assert_eq!(g.positions()[0], pose(end)[0]);
                for edge in g.positions().windows(2) {
                    assert!(((edge[1] - edge[0]).length() - 0.1).abs() <= 0.005);
                }
                while next <= end {
                    let t = (next - tick) as f32 / (end - tick) as f32;
                    trace.push(old_tip + (g.positions()[2] - old_tip) * t);
                    next += 6;
                }
                tick = end;
                if tick == 720 * 4 { break; }
            }
            let before = g.positions().to_vec();
            for dt in [0., 1., f32::NAN] {
                cfg.dt = dt;
                assert_eq!(g.step_posed(&pose(tick), &pose(tick), Vec3::ZERO, &[], &cfg, &style, &p,
                    |_, _, _, _| true, |_, _, _, _, _, _| true), Err(DrivenError::Invalid));
                assert_eq!(g.positions(), before);
            }
            let teleported = pose(tick).map(|v| v + Vec3::new(5., 3., 1.));
            assert!(g.reset(&teleported));
            assert_eq!(g.positions(), teleported);
            assert_eq!(g.guide.previous, teleported);
            trace
        };
        let baseline = trace(&[6]);
        assert_eq!(baseline.len(), 480);
        for schedule in [&[48][..], &[24], &[12], &[6], &[5], &[6, 8, 15, 4, 20, 10]] {
            let actual = trace(schedule);
            assert_eq!(actual.len(), baseline.len());
            let mse = actual.iter().zip(&baseline).map(|(&a, &b)| (a - b).dot(a - b))
                .sum::<f32>() / baseline.len() as f32;
            eprintln!("ticks {schedule:?}, RMS {} mm", mse.sqrt() * 1000.);
            assert!(mse.sqrt() <= 0.001);
        }
    }

    #[test]
    fn driven_rejects_excess_surface_correction_and_velocity() {
        let (mut g, cfg, style, mut p, _) = driven_fixture();
        p.max_correction = 0.001;
        let z = Vec3::ZERO;
        let old = g.positions().to_vec();
        let result = g.step_with_surfaces(z, z, z, &[], &cfg, &style, &p,
            |_, _, _, x| { x[2].x += 0.002; true });
        assert_eq!(result, Err(DrivenError::CorrectionLimit(0)));
        let result = g.step_with_contacts(z, z, z, &[], &cfg, &style, &p,
            |_, _, _, _| true, |_, _, _, prev, h, c| {
                prev[2].x += h * (c.max_velocity_change + 1.);
                true
            });
        assert_eq!(result, Err(DrivenError::VelocityLimit(0)));
        assert_eq!(g.positions(), old);
        assert_eq!(g.guide.previous, old);
    }

    #[test]
    fn driven_posed_rotation_lags_settles_and_rejects_stale_nonroot() {
        let (mut g, cfg, style, p, _) = driven_fixture();
        let old = g.positions().to_vec();
        let new: Vec<_> = old.iter().map(|v| Vec3::new(-0.28 * v.z, 0., 0.96 * v.z)).collect();
        let step = |g: &mut DrivenGuide, a: &[Vec3], b: &[Vec3]| {
            g.step_posed(a, b, Vec3::ZERO, &[], &cfg, &style, &p,
                |_, _, _, _| true, |_, _, _, _, _, _| true)
        };
        step(&mut g, &old, &new).unwrap();
        assert_eq!(g.positions()[0], old[0]);
        let lag = g.positions()[2].x;
        assert!(lag > 0. && lag < new[2].x);
        assert!(g.rollback());
        assert_eq!(g.positions(), old);
        step(&mut g, &old, &new).unwrap();
        assert_eq!(g.positions()[2].x, lag);
        assert_eq!(step(&mut g, &old, &new), Err(DrivenError::StalePose));
        for _ in 0..180 { step(&mut g, &new, &new).unwrap(); }
        assert!((g.positions()[2] - new[2]).length() < 0.0005, "{:?}", g.positions());
        assert!(g.reset(&old));
        step(&mut g, &old, &old).unwrap();
        assert_eq!(g.positions(), old);
    }

    #[test]
    fn driven_resting_contact_is_stable_without_normal_bounce() {
        let (mut g, mut cfg, style, p, mut hand) = driven_fixture();
        let z = Vec3::ZERO;
        cfg.dt = STEP_DT;
        hand.current_a.x = -hand.radius;
        hand.current_b = hand.current_a;
        hand.previous_a = hand.current_a;
        hand.previous_b = hand.current_b;
        let mut max_gap = 0f32;
        let mut peak = 0f32;
        for _ in 0..600 {
            let report = g.step(z, z, Vec3::new(-2., 0., 0.), &[hand], &cfg, &style, &p).unwrap();
            let tip = g.positions()[2];
            let gap = (tip - hand.current_a).length() - hand.radius;
            assert!(gap >= -p.tolerance);
            max_gap = max_gap.max(gap);
            peak = peak.max((tip.x - g.guide.previous[2].x) / cfg.dt);
            assert!(report.max_residual_inward_speed <= 0.001);
        }
        assert!(max_gap < 0.0003, "resting gap {max_gap}");
        assert!(peak < 0.002, "rebound {peak}");
    }

    #[test]
    fn driven_large_contact_set_checks_even_last_collider() {
        let (base, cfg, style, p, hand) = driven_fixture();
        let mut g = DrivenGuide::new(base.positions().to_vec(), 80).unwrap();
        let z = Vec3::ZERO;
        let remote = Vec3::new(1., 0., 0.);
        let mut caps = [Capsule { previous_a: remote, previous_b: remote,
            current_a: remote, current_b: remote, radius: 0.01 }; 80];
        caps[79] = hand;
        let report = g.step(z, z, z, &caps, &cfg, &style, &p).unwrap();
        assert!(report.active_constraints > 0 && g.positions()[2].x >= 0.0079);
    }

    #[test]
    fn driven_reset_and_subframe_replay_match() {
        let (mut g, cfg, style, p, hand) = driven_fixture();
        let z = Vec3::ZERO;
        let rest = g.positions().to_vec();
        g.step(z, z, z, &[hand], &cfg, &style, &p).unwrap();
        let expected = g.positions().to_vec();
        let history = g.guide.previous.clone();
        assert!(!g.reset(&[z, z, z]));
        assert_eq!(g.positions(), expected);
        assert!(g.reset(&rest));
        let mid = hand.previous_a + (hand.current_a - hand.previous_a) * 0.5;
        for c in [Capsule { current_a: mid, current_b: mid, ..hand },
                  Capsule { previous_a: mid, previous_b: mid, ..hand }] {
            g.step(z, z, z, &[c], &Config { dt: STEP_DT, ..cfg }, &style, &p).unwrap();
        }
        assert_eq!(g.positions(), expected);
        assert_eq!(g.guide.previous, history);
    }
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

    fn authored_curve() -> Vec<Vec3> {
        vec![Vec3::ZERO,Vec3::new(0.2,0.05,-0.1),Vec3::new(0.3,0.2,-0.2),Vec3::new(0.25,0.31,-0.34)]
    }
    #[test]
    fn styled_torsion_gradient_and_frame_invariance() {
        let p: [Vec3;4]=authored_curve().try_into().unwrap();
        let (angle,g)=torsion_data(p).unwrap();
        let axes=[Vec3::new(1.0,0.0,0.0),Vec3::new(0.0,1.0,0.0),Vec3::new(0.0,0.0,1.0)];
        for i in 0..4 {
            for axis in axes {
                let mut plus=p;let mut minus=p;
                plus[i]+=axis*0.0001;minus[i]-=axis*0.0001;
                let fd=wrap_angle(torsion_data(plus).unwrap().0-torsion_data(minus).unwrap().0)/0.0002;
                assert!((fd-g[i].dot(axis)).abs()<0.04, "analytic {} numerical {}",g[i].dot(axis),fd);
            }
        }
        let transformed=p.map(|v|Vec3::new(-v.y,v.x,v.z)+Vec3::new(0.3,-0.2,0.4));
        assert!((wrap_angle(torsion_data(transformed).unwrap().0-angle)).abs()<0.00001);
        assert!(bounded_norm(g.into_iter().fold(Vec3::ZERO,|a,b|a+b))<0.00001);
        assert!(torsion_data([Vec3::ZERO,axes[0],axes[0]*2.0,axes[0]*3.0]).is_none());
    }
    #[test]
    fn styled_signed_rest_handedness_not_just_distance() {
        let rest=authored_curve();let rest_angle=torsion_data(rest.clone().try_into().unwrap()).unwrap().0;
        let mut g=Guide::default();assert!(initialize(&mut g,rest.clone()));
        for p in &mut g.position {p.y=-p.y;}
        g.previous.clone_from(&g.position);
        let angle_error=|guide:&Guide|wrap_angle(torsion_data(guide.position[..4].try_into().unwrap()).unwrap().0-rest_angle).abs();
        let initial=angle_error(&g);
        assert!(initial>0.1);
        let mut legacy=g.clone();
        let c=Config{gravity:0.0,damping:8.0,iterations:24,..Config::default()};
        let style=StylePhysics::for_kind(SolverStyle::Coherent);
        for _ in 0..240 {
            assert!(step(&mut legacy,Vec3::ZERO,Vec3::ZERO,&[],&c));
            assert!(step_styled(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&c,&style));
        }
        assert!(angle_error(&legacy)>initial*0.8);
        assert!(angle_error(&g)<initial*0.25, "before {initial}, after {}",angle_error(&g));
        assert_eq!(g.position[0],Vec3::ZERO);
        for (a,b) in g.position.windows(2).zip(rest.windows(2)) {
            assert!(((a[1]-a[0]).length()-(b[1]-b[0]).length()).abs()<0.005);
        }
    }
    #[test]
    fn styled_policy_wetness_and_invalid_transaction() {
        let loose=StylePhysics::for_kind(SolverStyle::Loose);
        let coherent=StylePhysics::for_kind(SolverStyle::Coherent);
        assert!(coherent.bend_scale<loose.bend_scale);
        assert!(coherent.twist_compliance<loose.twist_compliance);
        assert_eq!(loose.with_wetness(0.0),Some(loose));
        let wet=loose.with_wetness(1.0).unwrap();
        assert!(wet.inverse_mass_scale<loose.inverse_mass_scale&&wet.damping_scale>loose.damping_scale);
        assert!(loose.with_wetness(f32::NAN).is_none()&&loose.with_wetness(1.001).is_none());
        let mut g=chain(4);let old=g.clone();
        let bad=StylePhysics{dynamic_friction:f32::NAN,..loose};
        assert!(!step_styled(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&Config::default(),&bad));
        assert_eq!(g.position,old.position);assert_eq!(g.previous,old.previous);assert_eq!(g.previous_dt,old.previous_dt);
    }
    #[test]
    fn projection_contact_is_one_transaction_and_actual_substep() {
        let mut g=chain(4);let old=g.clone();let c=Config::default();
        let root=Vec3::ZERO;let acceleration=Vec3::new(0.5,0.0,0.0);
        assert!(!step_with_projection_and_contact(&mut g,root,acceleration,&[],&c,|_,_|true,|_,prev,h|{
            assert!(h>0.0&&h<=STEP_DT+f32::EPSILON);
            prev[1].x+=0.005;false
        }));
        assert_eq!(g.position,old.position);assert_eq!(g.previous,old.previous);assert_eq!(g.previous_dt,old.previous_dt);
        assert!(!step_with_projection_and_contact(&mut g,root,acceleration,&[],&c,|_,_|true,|_,prev,_|{
            prev[0].x+=0.005;true
        }));
        assert_eq!(g.position,old.position);assert_eq!(g.previous,old.previous);
        let mut base=old.clone();
        assert!(step_with_projection(&mut base,root,acceleration,&[],&c,|_,_|true));
        assert!(step_with_projection_and_contact(&mut g,root,acceleration,&[],&c,|_,_|true,|x,prev,_|{
            assert_eq!(x,base.position.as_slice());prev[1].x+=0.005;true
        }));
        assert_eq!(g.position,base.position);assert_eq!(g.previous[0],base.previous[0]);
        assert!((g.previous[1].x-base.previous[1].x-0.005).abs()<0.000001);
    }
    #[test]
    fn friction_preserves_normal_no_contact_no_stick() {
        let n=Vec3::new(0.0,0.0,1.0);
        let mut previous=Vec3::ZERO;
        friction_velocity(Vec3::new(1.0,0.0,1.0),&mut previous,n,1.0,0.4,0.2);
        assert_eq!(previous,Vec3::new(0.2,0.0,0.0));
        previous=Vec3::ZERO;
        friction_velocity(Vec3::new(0.2,0.0,1.0),&mut previous,n,1.0,0.4,0.2);
        assert_eq!(previous,Vec3::new(0.2,0.0,0.0));
        previous=Vec3::ZERO;
        friction_velocity(Vec3::new(0.2,0.0,1.0),&mut previous,n,0.0,0.4,0.2);
        assert_eq!(previous,Vec3::ZERO);
    }
    #[test]
    fn styled_buffers_reused_and_degenerate_chains_safe() {
        let c=Config{gravity:0.0,..Config::default()};
        let s=StylePhysics::for_kind(SolverStyle::Curly);
        for n in [2,3,8] {
            let mut g=chain(n);
            let shape=g.shape_multiplier.as_ptr();let twist=g.twist_multiplier.as_ptr();
            let offset=g.contact_offset.as_ptr();let load=g.contact_load.as_ptr();
            for i in 0..120 {
                let root=Vec3::new(0.01*(i as f32*0.03).sin(),0.0,0.0);
                assert!(step_styled_with_projection_and_contact(&mut g,root,Vec3::ZERO,&[],&c,&s,|_,_|true,|x,p,_|x.len()==p.len()));
                assert_eq!(g.position[0],root);
                assert!(g.position.iter().all(|p|p.finite()));
                assert_eq!(g.shape_multiplier.as_ptr(),shape);assert_eq!(g.twist_multiplier.as_ptr(),twist);
                assert_eq!(g.contact_offset.as_ptr(),offset);assert_eq!(g.contact_load.as_ptr(),load);
            }
        }
    }
}
