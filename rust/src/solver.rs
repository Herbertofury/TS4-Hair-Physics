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
pub enum SolverStyle { ShortAnchored, Loose, LongDrape, Coherent, Curly, AlphaCard }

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
// Four-node signed dihedral. Analytic gradients of atan2(t·(n0×n1),n0·n1)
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
fn torsion(x:&mut[Vec3],i:usize,target:f32,compliance:f32,h:f32,lambda:&mut f32,inverse_mass:f32)->bool {
    let Some((phi,g))=torsion_data([x[i],x[i+1],x[i+2],x[i+3]]) else {return true;};
    let alpha=compliance/(h*h);
    let mut w=0.0;for j in 0..4 {if i+j!=0 {w+=inverse_mass*g[j].dot(g[j]);}}
    if !w.is_finite()||w<=EPS {return false;}
    let dl=(-wrap_angle(phi-target)-alpha*(*lambda))/(w+alpha);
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
        let styled_contacts=STYLED&&!spheres.is_empty();
        if STYLED{guide.shape_multiplier.fill(0.0);guide.twist_multiplier.fill(0.0);}
        if styled_contacts{guide.contact_offset.fill(Vec3::ZERO);guide.contact_load.fill(0.0);}
        for _ in 0..cfg.iterations {
            if STYLED {
                let Some(p)=style else{return false;};
                for i in 0..x.len().saturating_sub(3) {
                    if let Some(target)=guide.twist_targets[i] {
                        if !torsion(x,i,target,p.twist_compliance,h,&mut guide.twist_multiplier[i],inverse_mass){return false;}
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
