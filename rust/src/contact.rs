//! Relative-velocity contact stabilization for continuously certified capsule
//! guides. No position displacement, inflated radius, restitution, allocations
//! during stepping, or mutation on conflict. Actual sampled collider poses
//! and the final solver Verlet substep are supplied by the native adapter.
use crate::{capsule::{current_contact_geometry,Capsule,ProjectionConfig},solver::Vec3};

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct ContactConfig {
    pub margin:f32,
    pub penetration_tolerance:f32,
    /// Detection tolerance only; never changes placement or collision radius.
    pub contact_slop:f32,
    pub static_friction:f32,
    pub dynamic_friction:f32,
    /// Maximum change in any movable particle velocity (world units/sec).
    pub max_velocity_change:f32,
    pub velocity_tolerance:f32,
    pub iterations:u32,
    /// Complete-pair budget; exceeding it rejects the transaction.
    pub max_pair_checks:u32,
}
impl Default for ContactConfig {
    fn default()->Self {
        Self{margin:0.003,penetration_tolerance:0.0001,contact_slop:0.0001,
            static_friction:0.42,dynamic_friction:0.28,max_velocity_change:20.0,
            velocity_tolerance:0.001,iterations:4,max_pair_checks:262_144}
    }
}
impl ContactConfig {
    pub fn from_projection(p:&ProjectionConfig)->Self {
        Self{margin:p.margin,penetration_tolerance:p.tolerance,
            contact_slop:p.tolerance.max(1e-6),max_pair_checks:p.max_samples.saturating_mul(4).max(1),
            ..Self::default()}
    }
    pub(crate) fn valid(self)->bool {
        [self.margin,self.penetration_tolerance,self.contact_slop,self.static_friction,
            self.dynamic_friction,self.max_velocity_change,self.velocity_tolerance].iter().all(|x|x.is_finite()&&*x>=0.0)
            &&self.dynamic_friction<=self.static_friction&&self.static_friction<=2.0
            &&self.max_velocity_change>0.0&&self.velocity_tolerance>0.0
            &&(1..=8).contains(&self.iterations)&&self.max_pair_checks>0
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ContactStatus { Clear,Stabilized,StaticFallback,Invalid }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ContactReason { None,MalformedInput,UncertifiedPenetration,PairBudget,VelocityLimit,ConflictingContacts }
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct ContactReport {
    pub status:ContactStatus,
    pub reason:ContactReason,
    /// Final geometric contact constraints (not unique colliders).
    pub active_constraints:u32,
    pub pair_checks:u32,
    pub iterations:u32,
    pub max_velocity_change:f32,
    pub max_residual_inward_speed:f32,
}
impl ContactReport {
    pub fn accepted(self)->bool { matches!(self.status,ContactStatus::Clear|ContactStatus::Stabilized) }
}
#[derive(Clone,Debug,Default)]
pub struct ContactScratch { previous:Vec<Vec3> }
impl ContactScratch {
    /// Allocate once at guide creation.
    pub fn new(nodes:usize)->Self {
        if (2..=4096).contains(&nodes) {Self{previous:vec![Vec3::ZERO;nodes]}} else {Self::default()}
    }
    pub fn node_count(&self)->usize{self.previous.len()}
}
type D=[f64;3];
fn d(v:Vec3)->D{[v.x as f64,v.y as f64,v.z as f64]}
fn add(a:D,b:D)->D{[a[0]+b[0],a[1]+b[1],a[2]+b[2]]}
fn sub(a:D,b:D)->D{[a[0]-b[0],a[1]-b[1],a[2]-b[2]]}
fn mul(a:D,s:f64)->D{[a[0]*s,a[1]*s,a[2]*s]}
fn dot(a:D,b:D)->f64{a[0]*b[0]+a[1]*b[1]+a[2]*b[2]}
fn norm(a:D)->f64{dot(a,a).sqrt()}
fn finite(v:Vec3)->bool{v.finite()&&v.x.abs()<=1e6&&v.y.abs()<=1e6&&v.z.abs()<=1e6}
fn as_vec(a:D)->Option<Vec3>{let v=Vec3::new(a[0]as f32,a[1]as f32,a[2]as f32);finite(v).then_some(v)}
fn aabb_near(p:Vec3,q:Vec3,c:&Capsule,clearance:f64)->bool{
    let (p,q,a,b)=(d(p),d(q),d(c.current_a),d(c.current_b));
    (0..3).all(|k|p[k].max(q[k])+clearance>=a[k].min(b[k])&&a[k].max(b[k])+clearance>=p[k].min(q[k]))
}
#[derive(Clone,Copy)]
struct Constraint{a:f64,b:f64,n:D,surface_delta:D}
/// Centerline displacement at the actual contact parameter supplies the
/// sampled capsule's translational velocity. Capsule-axis spin is not encoded
/// by endpoints and is deliberately not invented.
fn constraint(p:Vec3,q:Vec3,c:&Capsule,cfg:&ContactConfig,ratio:f64)->Result<Option<Constraint>,ContactReason>{
    let clearance=c.radius as f64+cfg.margin as f64;
    if clearance==0.0{return Ok(None);}
    if !aabb_near(p,q,c,clearance+cfg.contact_slop as f64){return Ok(None);}
    let hit=current_contact_geometry(p,q,c);
    if hit.distance+(cfg.penetration_tolerance as f64)<clearance{return Err(ContactReason::UncertifiedPenetration);}
    if hit.distance>clearance+cfg.contact_slop as f64{return Ok(None);}
    let n=hit.normal.ok_or(ContactReason::UncertifiedPenetration)?;
    let t=hit.capsule_t.clamp(0.0,1.0);
    let surface_delta=mul(add(mul(sub(d(c.current_a),d(c.previous_a)),1.0-t),
        mul(sub(d(c.current_b),d(c.previous_b)),t)),ratio);
    let b=hit.guide_t.clamp(0.0,1.0);
    Ok(Some(Constraint{a:1.0-b,b,n,surface_delta}))
}
fn relative(c:Constraint,p:Vec3,q:Vec3,prev_p:Vec3,prev_q:Vec3)->D{
    sub(add(mul(sub(d(p),d(prev_p)),c.a),mul(sub(d(q),d(prev_q)),c.b)),c.surface_delta)
}
fn report(status:ContactStatus,reason:ContactReason,active:u32,checks:u32,it:u32,change:f64,residual:f64)->ContactReport{
    ContactReport{status,reason,active_constraints:active,pair_checks:checks,iterations:it,
        max_velocity_change:change as f32,max_residual_inward_speed:residual as f32}
}
fn velocity_change(now:&[Vec3],original:&[Vec3],h:f64)->f64{
    now.iter().zip(original).map(|(&a,&b)|norm(sub(d(a),d(b)))/h).fold(0.0,f64::max)
}
/// A continuously certified projected guide is the required input. Modifies
/// only private Verlet history, preserving CCD geometry and root placement.
/// Coulomb friction is bounded by actual inward normal correction: no normal
/// pressure means no friction, no magnetic attachment or rebound.
/// outer_dt is collider elapsed sample time; velocity_dt is final solver step.
pub fn stabilize_capsule_contact(positions:&[Vec3],previous:&mut[Vec3],capsules:&[Capsule],
    outer_dt:f32,velocity_dt:f32,cfg:&ContactConfig,scratch:&mut ContactScratch)->ContactReport {
    if positions.len()!=previous.len()||positions.len()!=scratch.node_count()||
        !(2..=4096).contains(&positions.len())||!cfg.valid()||
        !outer_dt.is_finite()||!velocity_dt.is_finite()||outer_dt<=0.0||velocity_dt<=0.0||
        velocity_dt>outer_dt||!positions.iter().chain(previous.iter()).all(|&v|finite(v))||
        !capsules.iter().all(|c|[c.previous_a,c.previous_b,c.current_a,c.current_b].iter().all(|&v|finite(v))
            &&c.radius.is_finite()&&(0.0..=1e5).contains(&c.radius)){
        return report(ContactStatus::Invalid,ContactReason::MalformedInput,0,0,0,0.0,0.0);
    }
    let h=velocity_dt as f64;let ratio=h/outer_dt as f64;
    let tol=cfg.velocity_tolerance as f64*h;
    let work=&mut scratch.previous;work.copy_from_slice(previous);
    let mut checks=0u32;let mut passes=0;
    for it in 0..cfg.iterations {
        passes=it+1;let mut moved=false;
        for i in 1..positions.len(){
            for c in capsules{
                if checks>=cfg.max_pair_checks{return report(ContactStatus::StaticFallback,ContactReason::PairBudget,0,checks,it,0.0,0.0);}
                checks+=1;
                let hit=match constraint(positions[i-1],positions[i],c,cfg,ratio){
                    Ok(Some(x))=>x,Ok(None)=>continue,Err(e)=>return report(ContactStatus::StaticFallback,e,0,checks,it,0.0,0.0)};
                let r=relative(hit,positions[i-1],positions[i],work[i-1],work[i]);
                let inward=dot(r,hit.n);
                if inward>=-tol {continue;}
                let normal_impulse=-inward;
                let tangent=sub(r,mul(hit.n,inward));let tangent_len=norm(tangent);
                let friction=if tangent_len<=cfg.static_friction as f64*normal_impulse{tangent_len}
                    else {tangent_len.min(cfg.dynamic_friction as f64*normal_impulse)};
                let tangential_delta=if tangent_len>0.0{mul(tangent,-friction/tangent_len)}else{[0.0;3]};
                let impulse=add(mul(hit.n,normal_impulse),tangential_delta);
                let wa=if i==1{0.0}else{1.0};let denom=wa*hit.a*hit.a+hit.b*hit.b;
                if denom<=1e-12{return report(ContactStatus::StaticFallback,ContactReason::ConflictingContacts,0,checks,it,0.0,-inward/h);}
                // Root velocity participates, but root history never changes.
                if wa!=0.0{
                    let Some(v)=as_vec(sub(d(work[i-1]),mul(impulse,wa*hit.a/denom)))else{
                        return report(ContactStatus::StaticFallback,ContactReason::VelocityLimit,0,checks,it,0.0,0.0);};work[i-1]=v;
                }
                let Some(v)=as_vec(sub(d(work[i]),mul(impulse,hit.b/denom)))else{
                    return report(ContactStatus::StaticFallback,ContactReason::VelocityLimit,0,checks,it,0.0,0.0);};work[i]=v;
                // Local bound check, not an O(n) scan per contact.
                for j in [i-1,i]{
                    let change=norm(sub(d(work[j]),d(previous[j])))/h;
                    if change>cfg.max_velocity_change as f64{return report(ContactStatus::StaticFallback,
                        ContactReason::VelocityLimit,0,checks,it,change,0.0);}
                }
                moved=true;
            }
        }
        if !moved {break;}
    }
    // Final complete check: sequential colliders cannot silently undo another.
    let mut active=0;let mut residual=0.0f64;
    for i in 1..positions.len(){
        for c in capsules{
            if checks>=cfg.max_pair_checks{return report(ContactStatus::StaticFallback,ContactReason::PairBudget,active,checks,passes,0.0,residual/h);}
            checks+=1;
            let hit=match constraint(positions[i-1],positions[i],c,cfg,ratio){
                Ok(Some(x))=>x,Ok(None)=>continue,Err(e)=>return report(ContactStatus::StaticFallback,e,active,checks,passes,0.0,residual/h)};
            active+=1;
            let r=relative(hit,positions[i-1],positions[i],work[i-1],work[i]);
            residual=residual.max((-dot(r,hit.n)).max(0.0));
        }
    }
    let change=velocity_change(work,previous,h);
    if residual>tol{return report(ContactStatus::StaticFallback,ContactReason::ConflictingContacts,active,checks,passes,change,residual/h);}
    if change>cfg.max_velocity_change as f64{return report(ContactStatus::StaticFallback,ContactReason::VelocityLimit,active,checks,passes,change,residual/h);}
    debug_assert_eq!(work[0],previous[0]);
    previous.copy_from_slice(work);
    report(if change>0.0{ContactStatus::Stabilized}else{ContactStatus::Clear},
        ContactReason::None,active,checks,passes,change,residual/h)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn v(x:f32,y:f32,z:f32)->Vec3{Vec3::new(x,y,z)}
    fn capsule(a0:f32,a1:f32)->Capsule{Capsule{previous_a:v(a0,0.0,-0.1),previous_b:v(a0,0.0,0.1),
        current_a:v(a1,0.0,-0.1),current_b:v(a1,0.0,0.1),radius:0.1}}
    fn config()->ContactConfig{ContactConfig{margin:0.0,..ContactConfig::default()}}
    fn positions()->[Vec3;2]{[v(0.2,0.0,0.0),v(0.1,0.0,0.0)]}
    fn run(p:&[Vec3],prev:&mut[Vec3],caps:&[Capsule],outer:f32,h:f32,cfg:&ContactConfig)->ContactReport{
        stabilize_capsule_contact(p,prev,caps,outer,h,cfg,&mut ContactScratch::new(p.len()))
    }
    #[test]fn no_contact_and_outward_contact_bit_exact(){
        let p=positions();let mut prev=[p[0],v(0.08,-0.02,0.0)];let before=prev;
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&config());
        assert_eq!(r.status,ContactStatus::Clear);assert_eq!(prev,before);
        let r=run(&p,&mut prev,&[capsule(3.0,3.0)],0.02,0.01,&config());
        assert_eq!(r.status,ContactStatus::Clear);assert_eq!(r.active_constraints,0);assert_eq!(prev,before);
    }
    #[test]fn zero_restitution_and_dynamic_friction_keep_sliding(){
        let p=positions();let mut prev=[p[0],v(0.12,-0.04,0.0)];
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&config());
        assert_eq!(r.status,ContactStatus::Stabilized,"{r:?}");let velocity=p[1]-prev[1];
        assert!(velocity.x.abs()<1e-6,"{velocity:?}");assert!(velocity.y>0.03&&velocity.y<0.04);
        assert_eq!(prev[0],p[0]);
    }
    #[test]fn static_friction_only_when_normal_pressure_suffices(){
        let p=positions();let mut prev=[p[0],v(0.12,-0.004,0.0)];
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&config());assert!(r.accepted(),"{r:?}");
        assert!((p[1]-prev[1]).length()<1e-6);
        let mut tangent=[p[0],v(0.1,-0.02,0.0)];let old=tangent;
        assert!(run(&p,&mut tangent,&[capsule(0.0,0.0)],0.02,0.01,&config()).accepted());
        assert_eq!(tangent,old,"no pressure must not glue hair to surface");
    }
    #[test]fn moving_hand_pushes_relatively_and_scales_with_solver_substep(){
        let p=positions();let mut a=p;let mut b=p;
        let c=capsule(-0.02,0.0);let r=run(&p,&mut a,&[c],0.02,0.01,&config());assert!(r.accepted(),"{r:?}");
        let r=run(&p,&mut b,&[c],0.02,0.005,&config());assert!(r.accepted(),"{r:?}");
        let v1=(p[1]-a[1]).x/0.01;let v2=(p[1]-b[1]).x/0.005;
        assert!((v1-1.0).abs()<1e-5&&(v1-v2).abs()<1e-5,"{v1} {v2}");
        let mut away=p;assert!(run(&p,&mut away,&[capsule(0.02,0.0)],0.02,0.01,&config()).accepted());
        assert_eq!(away,p,"moving away is not magnetic attachment");
    }
    #[test]fn segment_interior_contact_uses_barycentric_weights_and_pin(){
        let p=[v(0.1,-0.2,0.0),v(0.1,0.2,0.0)];let mut prev=[p[0],v(0.12,0.2,0.0)];
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&config());assert!(r.accepted(),"{r:?}");
        assert_eq!(prev[0],p[0]);assert!((p[1]-prev[1]).x.abs()<1e-5);
        assert_eq!(r.active_constraints,1);
    }
    #[test]fn uncertified_penetration_invalid_and_budget_are_transactional(){
        let p=[v(0.2,0.0,0.0),v(0.05,0.0,0.0)];let mut prev=p;
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&config());assert_eq!(r.reason,ContactReason::UncertifiedPenetration);assert_eq!(prev,p);
        let p=positions();let mut prev=[p[0],v(0.12,0.0,0.0)];let before=prev;
        let r=run(&p,&mut prev,&[capsule(0.0,0.0)],0.02,0.01,&ContactConfig{max_pair_checks:1,..config()});
        assert_eq!(r.reason,ContactReason::PairBudget);assert_eq!(prev,before);
        let r=run(&p,&mut prev,&[Capsule{radius:f32::NAN,..capsule(0.0,0.0)}],0.02,0.01,&config());
        assert_eq!(r.status,ContactStatus::Invalid);assert_eq!(prev,before);
    }
    #[test]fn velocity_cap_and_pinned_incompatible_contact_reject_without_commit(){
        let p=positions();let mut prev=p;
        let r=run(&p,&mut prev,&[capsule(-0.5,0.0)],0.02,0.01,&ContactConfig{max_velocity_change:1.0,..config()});
        assert_eq!(r.reason,ContactReason::VelocityLimit);assert_eq!(prev,p);
        let p=[v(0.1,0.0,0.0),v(0.2,0.0,0.0)];let mut prev=p;
        let r=run(&p,&mut prev,&[capsule(-0.02,0.0)],0.02,0.01,&config());
        assert_eq!(r.reason,ContactReason::ConflictingContacts);assert_eq!(prev,p);
    }
    #[test]fn scratch_reused_without_allocation(){
        let p=positions();let mut prev=p;let mut scratch=ContactScratch::new(2);let ptr=scratch.previous.as_ptr();
        for _ in 0..100{
            assert!(stabilize_capsule_contact(&p,&mut prev,&[],0.02,0.01,&config(),&mut scratch).accepted());
            assert_eq!(scratch.previous.as_ptr(),ptr);
        }
    }
    #[test]fn actual_cc_derived_edge_scale_contact_replay(){
        // Actual immutable authored GEOM median edge length; see
        // docs/contact-source-fixture.json. Synthetic contact layout at this
        // measured scale is not an evaluated in-game pose/collider.
        let r=0.009_922_977_f32;
        let p=[v(2.0*r,0.0,0.0),v(r,0.0,0.0)];
        let mut prev=[p[0],v(1.2*r,-0.4*r,0.0)];
        let c=Capsule{previous_a:v(0.0,0.0,-r),previous_b:v(0.0,0.0,r),
            current_a:v(0.0,0.0,-r),current_b:v(0.0,0.0,r),radius:r};
        let result=run(&p,&mut prev,&[c],0.02,0.01,&config());
        assert_eq!(result.status,ContactStatus::Stabilized,"{result:?}");
        let motion=p[1]-prev[1];
        assert!(motion.x.abs()<r*0.001);
        assert!((motion.y/r-0.344).abs()<0.001);
        assert_eq!(prev[0],p[0]);
    }

}
