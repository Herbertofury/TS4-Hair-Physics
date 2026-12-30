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
/// New opt-in composition seam. Position projection and relative-surface
/// velocity stabilization are one solver transaction; failure retains both
/// previously committed position and velocity state. Existing projected_step
/// retains its exact prior behavior for current clients.
pub enum ProjectedContactStep {
    Committed { projection: ProjectionReport, contact: crate::contact::ContactReport },
    NativeFallback { projection: Option<ProjectionReport>, contact: Option<crate::contact::ContactReport> },
}

#[allow(clippy::too_many_arguments)]
pub fn projected_contact_step(
    guide: &mut Guide, root: Vec3, inertia: Vec3, spheres: &[Sphere],
    capsules: &[Capsule], solver_cfg: &Config, style: Option<&solver::StylePhysics>,
    projection_cfg: &ProjectionConfig, projection_scratch: &mut CapsuleScratch,
    contact_cfg: &crate::contact::ContactConfig, contact_scratch: &mut crate::contact::ContactScratch,
) -> ProjectedContactStep {
    let mut projection = None;
    let mut contact = None;
    let project = |previous: &[Vec3], candidate: &mut [Vec3]| {
        let report = capsule::project_guide(previous, candidate, capsules, projection_cfg, projection_scratch);
        let accepted = report.accepted();
        projection = Some(report);
        accepted
    };
    let stabilize = |positions: &[Vec3], previous: &mut [Vec3], velocity_dt: f32| {
        let report = crate::contact::stabilize_capsule_contact(positions, previous, capsules,
            solver_cfg.dt, velocity_dt, contact_cfg, contact_scratch);
        let accepted = report.accepted();
        contact = Some(report);
        accepted
    };
    let ok = match style {
        Some(style) => solver::step_styled_with_projection_and_contact(guide, root, inertia, spheres, solver_cfg, style, project, stabilize),
        None => solver::step_with_projection_and_contact(guide, root, inertia, spheres, solver_cfg, project, stabilize),
    };
    match (ok, projection, contact) {
        (true, Some(projection), Some(contact)) => ProjectedContactStep::Committed { projection, contact },
        (_, projection, contact) => ProjectedContactStep::NativeFallback { projection, contact },
    }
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
    #[test] fn transactional_contact_pipeline_preserves_native_fallback(){
        let mut g=Guide::default();
        assert!(solver::initialize(&mut g,vec![Vec3::ZERO,Vec3::new(0.,0.,-0.1),Vec3::new(0.,0.,-0.2)]));
        let s=Config{gravity:0.,..Config::default()};let p=ProjectionConfig::default();
        let c=crate::contact::ContactConfig::from_projection(&p);let mut ps=CapsuleScratch::new(3);let mut cs=crate::contact::ContactScratch::new(3);
        assert!(matches!(projected_contact_step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&[],&s,None,&p,&mut ps,&c,&mut cs),ProjectedContactStep::Committed{..}));
        let before=g.position.clone();let velocity=g.previous.clone();
        let body=Capsule{previous_a:Vec3::ZERO,previous_b:Vec3::new(0.,0.,0.1),current_a:Vec3::ZERO,current_b:Vec3::new(0.,0.,0.1),radius:0.04};
        assert!(matches!(projected_contact_step(&mut g,Vec3::ZERO,Vec3::ZERO,&[],&[body],&s,None,&p,&mut ps,&c,&mut cs),ProjectedContactStep::NativeFallback{..}));
        assert_eq!(g.position,before);assert_eq!(g.previous,velocity);
    }

}
