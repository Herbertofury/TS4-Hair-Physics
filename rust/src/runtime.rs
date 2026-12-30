//! Portable scheduling and generation-safe handoff, independent of game APIs.
//! The render side never blocks on the simulation worker. This is not a TS4 hook.
use crate::{classifier,solver::Vec3};
use std::sync::{Arc, Mutex, TryLockError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HairIdentity {
    pub sim: u64,
    pub mesh: u64,
    pub rig: u64,
    pub material: u64,
    pub outfit: u64,
    pub occult_form: u64,
    pub lot_generation: u64,
    pub device_generation: u64,
    pub instance_generation: u64,
    pub lod: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifeStage { Infant, Toddler, Child, Teen, YoungAdult, Adult, Elder, Pet, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HairSemantic { SeparateVerified, MixedHeadOrHat, NotHair, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKind { Short, Long, Braid, Bun, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eligibility { Candidate, StaticRootOrRigid, StaticUnqualifiedRig, StaticMixedSemantic, StaticUnknownStyle, StaticNotHair }

/// No arbitrary age exclusion: each verified rig gets the same semantic gate.
/// A life stage enum is not itself a verified real-game rig profile.
pub fn eligibility(age:LifeStage, semantic:HairSemantic, rig_profile_verified:bool, style:StyleKind, has_mobile_component:bool)->Eligibility {
    if semantic==HairSemantic::NotHair {return Eligibility::StaticNotHair;}
    if semantic!=HairSemantic::SeparateVerified {return Eligibility::StaticMixedSemantic;}
    if age==LifeStage::Unknown || !rig_profile_verified {return Eligibility::StaticUnqualifiedRig;}
    if style==StyleKind::Unknown {return Eligibility::StaticUnknownStyle;}
    if !has_mobile_component || style==StyleKind::Bun {return Eligibility::StaticRootOrRigid;}
    Eligibility::Candidate
}

/// Allow a shorter independently verified strand to move its tips subtly,
/// preserving scalp anchors and all original geometry. Scale input is in
/// synthetic mesh units and must be calibrated against an actual rig fixture.
/// Returning None means static fallback, not animation coverage success.
pub fn style_config(style:StyleKind, verified_scale:f32)->Option<classifier::Config>{
    if !verified_scale.is_finite() || !(0.05..=100.0).contains(&verified_scale) {return None;}
    let mut c=classifier::Config::default();
    c.root_proximity*=verified_scale;
    c.minimum_geodesic_length*=verified_scale;
    c.full_mobility_distance*=verified_scale;
    match style {
        StyleKind::Short=>{
            c.minimum_geodesic_length*=0.5;
            // Keep full mobility distance unchanged. Short tips receive a
            // gradual, naturally smaller displacement; roots never move.
            Some(c)
        },
        StyleKind::Long|StyleKind::Braid=>Some(c),
        StyleKind::Bun|StyleKind::Unknown=>None,
    }
}

/// The game adapter, when it exists, must establish these facts from current
/// process/resource observations. Flags are not guessed by this library.
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]
pub struct ActivationProof {
    pub installed_patch_verified:bool,
    pub renderer_verified:bool,
    pub exact_hair_draw_verified:bool,
    pub actual_pose_and_morph_generation_verified:bool,
    pub exclusive_deformation_ownership_verified:bool,
    pub body_physics_present:bool,
    pub body_physics_pose_interop_verified:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ActivationDecision {EligibleCandidate,UnsupportedBuild,UnverifiedDraw,UnverifiedPose,OwnershipConflict,BodyPhysicsInteropUnknown}
pub fn activation(proof:ActivationProof)->ActivationDecision {
    if !proof.installed_patch_verified||!proof.renderer_verified {return ActivationDecision::UnsupportedBuild;}
    if !proof.exact_hair_draw_verified {return ActivationDecision::UnverifiedDraw;}
    if !proof.actual_pose_and_morph_generation_verified {return ActivationDecision::UnverifiedPose;}
    if !proof.exclusive_deformation_ownership_verified {return ActivationDecision::OwnershipConflict;}
    if proof.body_physics_present&&!proof.body_physics_pose_interop_verified {return ActivationDecision::BodyPhysicsInteropUnknown;}
    ActivationDecision::EligibleCandidate
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Priority { ActiveCas, Nearby, MidDistance, Far, Hidden, Paused }
/// Worker simulation rate only; never changes native mesh/texture/graphics LOD.
pub fn target_update_hz(priority:Priority)->u16{
    match priority {Priority::ActiveCas|Priority::Nearby=>60,Priority::MidDistance=>30,Priority::Far=>15,Priority::Hidden|Priority::Paused=>0}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum WorkDecision { Due, NotDue, Inactive, ResetGeneration, DeferBudget }
/// Called by scheduling worker; no allocations or waits, no game writes.
/// Tick units are a 60Hz monotonic schedule. Time reversal forces re-anchor.
pub fn schedule_step(priority:Priority, previous:HairIdentity, expected:HairIdentity, last_tick:u64, tick:u64, available_budget:bool)->WorkDecision {
    if previous!=expected || tick<last_tick {return WorkDecision::ResetGeneration;}
    let hz=target_update_hz(priority);
    if hz==0 {return WorkDecision::Inactive;}
    let interval=(60 / hz) as u64;
    if tick-last_tick<interval {return WorkDecision::NotDue;}
    if !available_budget {return WorkDecision::DeferBudget;}
    WorkDecision::Due
}

#[derive(Debug)]
pub struct CompletedFrame {
    pub key: HairIdentity,
    pub tick:u64,
    pub pose_generation:u64,
    pub topology_generation:u64,
    pub collider_generation:u64,
    pub positions:Box<[Vec3]>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum PublishResult { Accepted, Invalid, Obsolete, Poisoned }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RenderFallback { Missing, Busy, Poisoned, Stale, WrongIdentity }
/// One mailbox per tracked render instance. Worker may wait to publish; renderer
/// only calls try_read. No GPU readback, no I/O, no physics on render thread.
/// Arc allocation/position storage are prepared on the worker. Prefer the
/// bounded borrowed callback path on the render thread; no Arc clone/drop or
/// mesh copy. A failed read means native draw.
pub struct FrameMailbox { owner: HairIdentity, latest:Mutex<Option<Arc<CompletedFrame>>> }
impl FrameMailbox {
    /// Bind to one authoritative, immutable render-instance generation before
    /// dispatching work. The owner creates a new mailbox on outfit/mesh/rig,
    /// lot, device, form or instance transition; delayed jobs retain the old
    /// mailbox and cannot repopulate the new one.
    pub fn new(owner:HairIdentity)->Self {Self{owner,latest:Mutex::new(None)}}
    pub fn publish_worker(&self, expected:HairIdentity, frame:Arc<CompletedFrame>)->PublishResult{
        if frame.key!=expected {return PublishResult::Invalid;}
        if expected!=self.owner {return PublishResult::Obsolete;}
        if frame.pose_generation==0 || frame.topology_generation==0 || frame.collider_generation==0 || frame.positions.is_empty() || frame.positions.len()>250_000 ||
            !frame.positions.iter().all(|v| v.finite() && v.x.abs()<=1e6 && v.y.abs()<=1e6 && v.z.abs()<=1e6)
        {return PublishResult::Invalid;}
        let mut lock=match self.latest.lock(){Ok(v)=>v,Err(_)=>return PublishResult::Poisoned};
        if lock.as_ref().is_some_and(|old| old.tick>=frame.tick){return PublishResult::Obsolete;}
        *lock=Some(frame);
        PublishResult::Accepted
    }
    /// Synchronous borrowed view for a short render-side copy into an already
    /// owned buffer. Never waits for the worker and never frees a frame on the
    /// caller thread. The callback MUST be bounded/nonblocking, perform no
    /// nested mailbox call, I/O, allocation or simulation.
    pub fn try_with_frame<T>(&self, expected:HairIdentity,tick:u64,max_age:u64,read:impl FnOnce(&CompletedFrame)->T)->Result<T,RenderFallback>{
        let lock=match self.latest.try_lock(){
            Ok(v)=>v,
            Err(TryLockError::WouldBlock)=>return Err(RenderFallback::Busy),
            Err(TryLockError::Poisoned(_))=>return Err(RenderFallback::Poisoned)
        };
        let frame=lock.as_ref().ok_or(RenderFallback::Missing)?;
        if frame.key!=expected {return Err(RenderFallback::WrongIdentity);}
        if tick<frame.tick || tick-frame.tick>max_age {return Err(RenderFallback::Stale);}
        Ok(read(frame))
    }
    /// Offline/host access only. A shared Arc can release its final allocation
    /// on the caller thread; do not use this path on a latency-critical render.
    pub fn try_read(&self, expected:HairIdentity,tick:u64,max_age:u64)->Result<Arc<CompletedFrame>,RenderFallback>{
        let lock=match self.latest.try_lock(){
            Ok(v)=>v,
            Err(TryLockError::WouldBlock)=>return Err(RenderFallback::Busy),
            Err(TryLockError::Poisoned(_))=>return Err(RenderFallback::Poisoned)
        };
        let frame=lock.as_ref().ok_or(RenderFallback::Missing)?;
        if frame.key!=expected {return Err(RenderFallback::WrongIdentity);}
        if tick<frame.tick || tick-frame.tick>max_age {return Err(RenderFallback::Stale);}
        Ok(Arc::clone(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(sim:u64)->HairIdentity{HairIdentity{sim,mesh:1,rig:2,material:3,outfit:4,occult_form:5,lot_generation:6,device_generation:7,instance_generation:8,lod:0}}
    fn frame(k:HairIdentity,tick:u64)->Arc<CompletedFrame>{Arc::new(CompletedFrame{key:k,tick,pose_generation:1,topology_generation:1,collider_generation:1,positions:vec![Vec3::new(0.,0.,0.),Vec3::new(0.,0.,0.1)].into_boxed_slice()})}
    #[test] fn age_and_short_hair_semantic(){
        for age in [LifeStage::Infant,LifeStage::Toddler,LifeStage::Pet,LifeStage::Elder] {
            assert_eq!(eligibility(age,HairSemantic::SeparateVerified,true,StyleKind::Short,true),Eligibility::Candidate);
            assert_eq!(eligibility(age,HairSemantic::SeparateVerified,false,StyleKind::Short,true),Eligibility::StaticUnqualifiedRig);
        }
        assert_eq!(eligibility(LifeStage::Adult,HairSemantic::MixedHeadOrHat,true,StyleKind::Long,true),Eligibility::StaticMixedSemantic);
        let s=style_config(StyleKind::Short,1.).unwrap(); let l=style_config(StyleKind::Long,1.).unwrap();
        assert!(s.minimum_geodesic_length<l.minimum_geodesic_length);
        assert_eq!(s.full_mobility_distance,l.full_mobility_distance);
        assert!(style_config(StyleKind::Bun,1.).is_none());
        assert!(style_config(StyleKind::Short,f32::NAN).is_none());
    }
    #[test] fn nonblocking_and_identity_rejection(){
        let a=key(1);let b=key(2);let m=FrameMailbox::new(a);
        assert_eq!(m.try_read(a,1,2).unwrap_err(),RenderFallback::Missing);
        assert_eq!(m.publish_worker(a,frame(a,10)),PublishResult::Accepted);
        assert_eq!(m.try_read(a,10,2).unwrap().tick,10);
        let n=m.try_with_frame(a,10,2,|f| f.positions.len()).unwrap();assert_eq!(n,2);
        assert_eq!(m.try_read(b,10,2).unwrap_err(),RenderFallback::WrongIdentity);
        assert_eq!(m.try_read(a,13,2).unwrap_err(),RenderFallback::Stale);
        assert_eq!(m.publish_worker(a,frame(a,9)),PublishResult::Obsolete);
        let guard=m.latest.lock().unwrap();
        assert_eq!(m.try_read(a,10,2).unwrap_err(),RenderFallback::Busy);
        assert_eq!(m.try_with_frame(a,10,2,|_|()).unwrap_err(),RenderFallback::Busy);
        drop(guard);
        let mut occult=a;occult.occult_form=6;
        assert_eq!(m.try_read(occult,10,2).unwrap_err(),RenderFallback::WrongIdentity);
    }
    #[test] fn delayed_worker_cannot_replace_other_instance_frame(){
        let a=key(1); let b=key(2); let mailbox=FrameMailbox::new(b);
        assert_eq!(mailbox.publish_worker(a,frame(a,1)),PublishResult::Obsolete);
        assert_eq!(mailbox.publish_worker(b,frame(b,10)),PublishResult::Accepted);
        assert_eq!(mailbox.publish_worker(a,frame(a,11)),PublishResult::Obsolete);
        assert_eq!(mailbox.try_read(b,11,1).unwrap().tick,10);
        assert_eq!(mailbox.publish_worker(b,frame(b,10)),PublishResult::Obsolete);
        let old=FrameMailbox::new(a);
        assert_eq!(old.publish_worker(a,frame(a,12)),PublishResult::Accepted);
        let mut returned=a; returned.instance_generation+=1;
        let new=FrameMailbox::new(returned);
        assert_eq!(new.publish_worker(returned,frame(returned,13)),PublishResult::Accepted);
        assert_eq!(new.publish_worker(a,frame(a,14)),PublishResult::Obsolete);
        assert_eq!(new.try_read(returned,14,1).unwrap().tick,13);
    }
    #[test] fn body_physics_conflict_and_short_tip_policy(){
        let mut p=ActivationProof{installed_patch_verified:true,renderer_verified:true,exact_hair_draw_verified:true,actual_pose_and_morph_generation_verified:true,exclusive_deformation_ownership_verified:true,..ActivationProof::default()};
        assert_eq!(activation(p),ActivationDecision::EligibleCandidate);
        p.body_physics_present=true;
        assert_eq!(activation(p),ActivationDecision::BodyPhysicsInteropUnknown);
        p.body_physics_pose_interop_verified=true;
        assert_eq!(activation(p),ActivationDecision::EligibleCandidate);
        p.exclusive_deformation_ownership_verified=false;
        assert_eq!(activation(p),ActivationDecision::OwnershipConflict);
        assert_eq!(activation(ActivationProof::default()),ActivationDecision::UnsupportedBuild);
        use classifier::{Vertex,Triangle};
        let mesh=[Vertex{x:0.,y:0.,z:0.,scalp_distance:0.,rigid:false},
        Vertex{x:0.01,y:0.,z:0.,scalp_distance:0.,rigid:false},
        Vertex{x:0.,y:0.,z:-0.025,scalp_distance:0.025,rigid:false},
        Vertex{x:0.01,y:0.,z:-0.025,scalp_distance:0.025,rigid:false}];
        let tri:[Triangle;2]=[[0,1,2],[1,3,2]];
        let long=classifier::classify(&mesh,&tri,true,style_config(StyleKind::Long,1.).unwrap());
        let short=classifier::classify(&mesh,&tri,true,style_config(StyleKind::Short,1.).unwrap());
        assert!(!long.has_mobile());
        assert!(short.has_mobile());
        assert_eq!(short.weights[0],0.);
        assert_eq!(short.weights[1],0.);
        assert!(short.weights[2]>0.&&short.weights[2]<1.);
    }
    #[test] fn scheduler_boundaries_and_reset(){
        let k=key(1);
        assert_eq!(schedule_step(Priority::ActiveCas,k,k,10,11,true),WorkDecision::Due);
        assert_eq!(schedule_step(Priority::MidDistance,k,k,10,11,true),WorkDecision::NotDue);
        assert_eq!(schedule_step(Priority::Far,k,k,10,14,false),WorkDecision::DeferBudget);
        assert_eq!(schedule_step(Priority::Hidden,k,k,10,11,true),WorkDecision::Inactive);
        let mut k2=k;k2.device_generation+=1;
        assert_eq!(schedule_step(Priority::ActiveCas,k,k2,10,11,true),WorkDecision::ResetGeneration);
    }
}
