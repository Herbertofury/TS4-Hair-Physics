//! Synthetic composition seam: projected guide solve uses capsule certification
//! before committing. Actual TS4 draw selection, mesh binding and rendering are
//! not implemented. Caller always renders original native hair on fallback.
use crate::{capsule::{self,Capsule,CapsuleScratch,ProjectionConfig,ProjectionReport},solver::{self,Config,Guide,Sphere,Vec3}};

#[derive(Debug,Clone,Copy,PartialEq)]
pub enum ProjectedStep {
    Committed(ProjectionReport),
    /// Candidate solver or post-projection was rejected. Prior guide is unchanged.
    NativeFallback(Option<ProjectionReport>),
}
pub fn projected_step(guide:&mut Guide,root:Vec3,inertia:Vec3,spheres:&[Sphere],capsules:&[Capsule],solver_cfg:&Config,
    projection_cfg:&ProjectionConfig,scratch:&mut CapsuleScratch)->ProjectedStep{
    let mut result=None;
    let ok=solver::step_with_projection(guide,root,inertia,spheres,solver_cfg,|previous,candidate|{
        let r=capsule::project_guide(previous,candidate,capsules,projection_cfg,scratch);
        result=Some(r);
        r.accepted()
    });
    match (ok,result) { (true,Some(r))=>ProjectedStep::Committed(r),(_,r)=>ProjectedStep::NativeFallback(r) }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn transactional_complete_pipeline(){
        let mut g=Guide::default();
        assert!(solver::initialize(&mut g,vec![Vec3::new(0.,0.,0.),Vec3::new(0.,0.,-0.1),Vec3::new(0.,0.,-0.2)]));
        let s=Config{gravity:0.,..Config::default()};
        let p=ProjectionConfig::default();
        let mut scratch=CapsuleScratch::new(3);
        assert!(matches!(projected_step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&[],&s,&p,&mut scratch),ProjectedStep::Committed(_)));
        let before=g.position.clone();let velocity=g.previous.clone();
        // Root inside capsule: impossible pinned-root contract. No mutations
        // to previously committed visible state; caller selects native draw.
        let c=Capsule{previous_a:Vec3::ZERO,previous_b:Vec3::new(0.,0.,0.1),current_a:Vec3::ZERO,current_b:Vec3::new(0.,0.,0.1),radius:0.04};
        assert!(matches!(projected_step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&[c],&s,&p,&mut scratch),ProjectedStep::NativeFallback(_)));
        assert_eq!(g.position,before);
        assert_eq!(g.previous,velocity);
    }
}
