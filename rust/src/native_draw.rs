//! Supported-host render transaction contract. No Sims-specific offsets, injection,
//! or proof-by-boolean: the independently qualified adapter must supply exact draw,
//! pose and ownership evidence. A failed preflight always preserves native rendering.
use crate::{runtime::{self, ActivationDecision, ActivationProof, FrameMailbox, HairIdentity, RenderFallback}, solver::Vec3};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ResourceIdentity { pub handle:u64,pub generation:u64,pub device_generation:u64 }
impl ResourceIdentity {fn valid(self)->bool{self.handle!=0&&self.generation!=0&&self.device_generation!=0}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DrawArguments{pub index_count:u32,pub instance_count:u32,pub first_index:u32,pub vertex_offset:i32,pub first_instance:u32}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DrawIdentity{
 pub hair:HairIdentity,pub context_generation:u64,pub original_vertex:ResourceIdentity,pub original_index:ResourceIdentity,
 pub pipeline:ResourceIdentity,pub pass_generation:u64,pub pose_generation:u64,pub topology_generation:u64,pub collider_generation:u64,pub vertex_count:u32,pub position_slot:u8,pub stride:u32,pub position_offset:u32,
 pub args:DrawArguments,
}
impl DrawIdentity{
 pub fn valid(self)->bool{
  let d=self.hair.device_generation;
  d!=0&&self.hair.instance_generation!=0&&self.hair.sim!=0&&self.context_generation!=0&&self.pass_generation!=0&&self.pose_generation!=0&&self.topology_generation!=0&&self.collider_generation!=0&&
  self.original_vertex.valid()&&self.original_index.valid()&&self.pipeline.valid()&&
  self.original_vertex.device_generation==d&&self.original_index.device_generation==d&&self.pipeline.device_generation==d&&
  self.vertex_count>0&&self.args.index_count>0&&self.args.instance_count==1&&self.position_slot<32&&self.stride>0&&
  self.position_offset.checked_add(12).is_some_and(|n|n<=self.stride)
 }
}
/// Additional host evidence is separate from CPU classifier eligibility. It must
/// establish original evaluated vertex order, no double skinning, unchanged other
/// vertex channels and all relevant passes, and a mod-owned replacement stream.
/// Separate from guide contact acceptance: this certificate attests that the
/// entire displaced native mesh (vertices and indexed faces) was checked against
/// every relevant current collider surface. It must come from a qualified real
/// full-mesh contact evaluator, never from guide-only convergence or the asset classifier.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct FullMeshContactCertificate {
 pub hair:HairIdentity,pub pose_generation:u64,pub topology_generation:u64,pub collider_generation:u64,pub frame_tick:u64,
 pub vertex_count:u32,pub index_count:u32,pub every_displaced_vertex_and_face_verified:bool,
 pub every_relevant_current_collider_verified:bool,pub no_disallowed_penetration:bool,
}
impl FullMeshContactCertificate {
 fn exact(self,draw:DrawIdentity,frame:&runtime::CompletedFrame)->bool {
  self.hair==draw.hair&&self.pose_generation==draw.pose_generation&&self.topology_generation==draw.topology_generation&&self.collider_generation==draw.collider_generation&&
  self.frame_tick==frame.tick&&self.vertex_count==draw.vertex_count&&self.index_count==draw.args.index_count&&
  self.every_displaced_vertex_and_face_verified&&self.every_relevant_current_collider_verified&&self.no_disallowed_penetration
 }
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct NativeBindingProof{
 pub activation:ActivationProof,pub evaluated_vertex_order:bool,pub coordinate_space:bool,pub position_and_normal_contract:bool,
 pub all_required_passes:bool,pub original_index_and_other_streams:bool,pub mod_owned_stream:bool,pub no_gpu_readback_or_wait:bool,
 pub full_mesh_contact:Option<FullMeshContactCertificate>,
}
impl NativeBindingProof{
 pub(crate) fn verified(self)->bool{runtime::activation(self.activation)==ActivationDecision::EligibleCandidate&&self.evaluated_vertex_order&&self.coordinate_space&&self.position_and_normal_contract&&self.all_required_passes&&self.original_index_and_other_streams&&self.mod_owned_stream&&self.no_gpu_readback_or_wait}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Reject{Unqualified,WrongDraw,Disabled,Reentrant,Frame(RenderFallback),WrongFrameGeneration,UncertifiedFullMeshContact,WrongVertexCount,UploadUnavailable,ForeignStream,BackendDeclined}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Decision{NativeOriginal(Reject),Handled,HandledDisable}
impl Decision{pub fn suppress_original(self)->bool{matches!(self,Self::Handled|Self::HandledDisable)}}
/// Backend must not take over unrelated state, allocate, read back, or block in
/// these render-thread methods. Before replacement, exact previous bindings are
/// captured by the host. If a draw was issued, it is NEVER replayed by the caller.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Issue{NotIssued,IssuedAndRestored,IssuedRestoreFailed,UnknownIssuance}
pub trait NativeDrawBackend{
 fn upload_owned_positions(&mut self,identity:DrawIdentity,positions:&[Vec3])->Option<ResourceIdentity>;
 fn issue_once_restore_original(&mut self,identity:DrawIdentity,owned:ResourceIdentity)->Issue;
}
/// One owner per actual context/lifetime. Reentrant callbacks must use original
/// native behavior (supported host callbacks own the recursion guard). No global
/// address-based cache or shared mutable draw ownership is used here.
#[derive(Default)]
pub struct DrawTransaction{disabled:bool,in_flight:bool}
impl DrawTransaction{
 pub fn disabled(&self)->bool{self.disabled}
 pub fn execute(&mut self,observed:DrawIdentity,qualified:DrawIdentity,proof:NativeBindingProof,mailbox:&FrameMailbox,tick:u64,max_age:u64,backend:&mut impl NativeDrawBackend)->Decision{
  if self.disabled{return Decision::NativeOriginal(Reject::Disabled);}
  if self.in_flight{return Decision::NativeOriginal(Reject::Reentrant);}
  if !proof.verified()||!observed.valid(){return Decision::NativeOriginal(Reject::Unqualified);}
  if observed!=qualified{return Decision::NativeOriginal(Reject::WrongDraw);}
  self.in_flight=true;
  let result=mailbox.try_with_frame(observed.hair,tick,max_age,|frame|{
   if frame.pose_generation!=observed.pose_generation || frame.topology_generation!=observed.topology_generation || frame.collider_generation!=observed.collider_generation{return Decision::NativeOriginal(Reject::WrongFrameGeneration);}
   if !proof.full_mesh_contact.is_some_and(|cert|cert.exact(observed,frame)){return Decision::NativeOriginal(Reject::UncertifiedFullMeshContact);}
   if frame.positions.len()!=observed.vertex_count as usize{return Decision::NativeOriginal(Reject::WrongVertexCount);}
   let Some(owned)=backend.upload_owned_positions(observed,&frame.positions)else{return Decision::NativeOriginal(Reject::UploadUnavailable);};
   if !owned.valid()||owned.device_generation!=observed.hair.device_generation||owned.handle==observed.original_vertex.handle||owned.handle==observed.original_index.handle{return Decision::NativeOriginal(Reject::ForeignStream);}
   match backend.issue_once_restore_original(observed,owned){Issue::NotIssued=>Decision::NativeOriginal(Reject::BackendDeclined),Issue::IssuedAndRestored=>Decision::Handled,Issue::IssuedRestoreFailed|Issue::UnknownIssuance=>Decision::HandledDisable}
  }).unwrap_or_else(|e|Decision::NativeOriginal(Reject::Frame(e)));
  self.in_flight=false;
  if result==Decision::HandledDisable{self.disabled=true;}
  result
 }
}
#[cfg(test)]
mod tests{
 use super::*;use crate::runtime::{CompletedFrame,PublishResult};use std::sync::Arc;
 fn id()->DrawIdentity{let r=|id|ResourceIdentity{handle:id,generation:1,device_generation:7};DrawIdentity{hair:HairIdentity{sim:1,mesh:2,rig:3,material:4,outfit:5,occult_form:6,lot_generation:1,device_generation:7,instance_generation:2,lod:0},context_generation:3,original_vertex:r(10),original_index:r(11),pipeline:r(12),pass_generation:4,pose_generation:5,topology_generation:6,collider_generation:7,vertex_count:2,position_slot:0,stride:24,position_offset:0,args:DrawArguments{index_count:3,instance_count:1,first_index:0,vertex_offset:0,first_instance:0}}}
 fn proof()->NativeBindingProof{NativeBindingProof{activation:ActivationProof{installed_patch_verified:true,renderer_verified:true,exact_hair_draw_verified:true,actual_pose_and_morph_generation_verified:true,exclusive_deformation_ownership_verified:true,..ActivationProof::default()},evaluated_vertex_order:true,coordinate_space:true,position_and_normal_contract:true,all_required_passes:true,original_index_and_other_streams:true,mod_owned_stream:true,no_gpu_readback_or_wait:true,full_mesh_contact:Some(FullMeshContactCertificate{hair:id().hair,pose_generation:id().pose_generation,topology_generation:id().topology_generation,collider_generation:id().collider_generation,frame_tick:10,vertex_count:id().vertex_count,index_count:id().args.index_count,every_displaced_vertex_and_face_verified:true,every_relevant_current_collider_verified:true,no_disallowed_penetration:true})}}
 struct Host{upload:Option<ResourceIdentity>,issue:Issue,uploads:usize,draws:usize}
 impl NativeDrawBackend for Host{fn upload_owned_positions(&mut self,_:DrawIdentity,p:&[Vec3])->Option<ResourceIdentity>{assert_eq!(p.len(),2);self.uploads+=1;self.upload}fn issue_once_restore_original(&mut self,_:DrawIdentity,_:ResourceIdentity)->Issue{self.draws+=1;self.issue}}
 fn host()->Host{Host{upload:Some(ResourceIdentity{handle:20,generation:8,device_generation:7}),issue:Issue::IssuedAndRestored,uploads:0,draws:0}}
 fn frame(m:&FrameMailbox,i:DrawIdentity,tick:u64){assert_eq!(m.publish_worker(i.hair,Arc::new(CompletedFrame{key:i.hair,tick,pose_generation:i.pose_generation,topology_generation:i.topology_generation,collider_generation:i.collider_generation,positions:vec![Vec3::ZERO,Vec3::new(0.,0.,0.2)].into_boxed_slice()})),PublishResult::Accepted)}
 #[test]fn verified_actual_host_contract_issues_once_and_never_replays(){let i=id();let m=FrameMailbox::new(i.hair);frame(&m,i,10);let mut h=host();let mut t=DrawTransaction::default();assert_eq!(t.execute(i,i,proof(),&m,10,1,&mut h),Decision::Handled);assert_eq!((h.uploads,h.draws),(1,1));assert!(!t.disabled());}
 #[test]fn all_preflight_rejections_keep_native_original(){let i=id();let m=FrameMailbox::new(i.hair);frame(&m,i,10);let mut h=host();let mut t=DrawTransaction::default();let mut stale=i;stale.pose_generation+=1;assert_eq!(t.execute(stale,i,proof(),&m,10,1,&mut h),Decision::NativeOriginal(Reject::WrongDraw));assert_eq!(t.execute(i,i,NativeBindingProof::default(),&m,10,1,&mut h),Decision::NativeOriginal(Reject::Unqualified));assert_eq!(t.execute(i,i,proof(),&m,20,1,&mut h),Decision::NativeOriginal(Reject::Frame(RenderFallback::Stale)));assert_eq!((h.uploads,h.draws),(0,0));h.upload=Some(i.original_vertex);assert_eq!(t.execute(i,i,proof(),&m,10,1,&mut h),Decision::NativeOriginal(Reject::ForeignStream));assert_eq!(h.draws,0);}
 #[test]fn issued_but_restore_failure_disables_without_double_draw(){let i=id();let m=FrameMailbox::new(i.hair);frame(&m,i,10);let mut h=host();h.issue=Issue::IssuedRestoreFailed;let mut t=DrawTransaction::default();let d=t.execute(i,i,proof(),&m,10,1,&mut h);assert!(d.suppress_original()&&t.disabled());assert_eq!(t.execute(i,i,proof(),&m,10,1,&mut h),Decision::NativeOriginal(Reject::Disabled));assert_eq!(h.draws,1);}
 #[test]fn stale_absolute_positions_and_guide_only_contact_rejected_before_upload(){
  let i=id();let m=FrameMailbox::new(i.hair);frame(&m,i,10);let mut h=host();let mut t=DrawTransaction::default();
  let mut next=i;next.pose_generation+=1;assert_eq!(t.execute(next,next,proof(),&m,11,9,&mut h),Decision::NativeOriginal(Reject::WrongFrameGeneration));
  next=i;next.topology_generation+=1;assert_eq!(t.execute(next,next,proof(),&m,11,9,&mut h),Decision::NativeOriginal(Reject::WrongFrameGeneration));
  next=i;next.collider_generation+=1;assert_eq!(t.execute(next,next,proof(),&m,11,9,&mut h),Decision::NativeOriginal(Reject::WrongFrameGeneration));
  let mut p=proof();p.full_mesh_contact=None;assert_eq!(t.execute(i,i,p,&m,10,1,&mut h),Decision::NativeOriginal(Reject::UncertifiedFullMeshContact));
  let mut p=proof();p.full_mesh_contact.as_mut().unwrap().frame_tick=9;assert_eq!(t.execute(i,i,p,&m,10,1,&mut h),Decision::NativeOriginal(Reject::UncertifiedFullMeshContact));
  let mut p=proof();p.full_mesh_contact.as_mut().unwrap().every_displaced_vertex_and_face_verified=false;assert_eq!(t.execute(i,i,p,&m,10,1,&mut h),Decision::NativeOriginal(Reject::UncertifiedFullMeshContact));
  assert_eq!((h.uploads,h.draws),(0,0));
 }
}
