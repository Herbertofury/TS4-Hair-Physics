//! Conservative full realized mesh vs complete sampled capsule geometry.
//! Certifies linearly interpolated samples only, with no inferred live pose,
//! no mutation of original vertices, and no certificate on uncertainty.
use crate::{capsule::Capsule,native_draw::{DrawIdentity,FullMeshContactCertificate},runtime::CompletedFrame,solver::Vec3};
#[derive(Clone,Copy,Debug)]
pub struct MeshContactEvidence {
    pub exact_previous_and_current_realized_mesh:bool,
    pub exact_indexed_triangle_list:bool,
    pub same_verified_coordinate_space:bool,
    pub complete_relevant_collider_set:bool,
    pub linear_motion_samples_verified:bool,
    pub previous_collider_generation:u64,
    pub current_collider_generation:u64,
    pub collider_count:usize,
}
#[derive(Clone,Copy,Debug)]
pub struct MeshContactLimits {pub clearance:f32,pub max_checks:u32,pub max_time_depth:u8,pub max_face_depth:u8}
impl Default for MeshContactLimits {fn default()->Self{Self{clearance:0.,max_checks:1_000_000,max_time_depth:12,max_face_depth:10}}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum MeshContactError {Evidence,Invalid,Penetration,Unresolved,Budget}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct MeshContactReport {pub checks:u32,pub certificate:FullMeshContactCertificate}
#[derive(Clone,Copy)]struct D([f64;3]);
impl D {
 fn v(p:Vec3)->Self{Self([p.x as f64,p.y as f64,p.z as f64])}
 fn add(self,b:Self)->Self{Self(std::array::from_fn(|i|self.0[i]+b.0[i]))}
 fn sub(self,b:Self)->Self{Self(std::array::from_fn(|i|self.0[i]-b.0[i]))}
 fn mul(self,s:f64)->Self{Self(self.0.map(|x|x*s))}
 fn dot(self,b:Self)->f64{(0..3).map(|i|self.0[i]*b.0[i]).sum()}
 fn len(self)->f64{self.dot(self).sqrt()}
 fn lerp(self,b:Self,t:f64)->Self{self.add(b.sub(self).mul(t))}
}
#[derive(Clone,Copy)]struct Motion{a:D,b:D}
impl Motion{fn v(a:Vec3,b:Vec3)->Self{Self{a:D::v(a),b:D::v(b)}}fn at(self,t:f64)->D{self.a.lerp(self.b,t)}fn speed(self)->f64{self.b.sub(self.a).len()}fn mid(self,b:Self)->Self{Self{a:self.a.lerp(b.a,0.5),b:self.b.lerp(b.b,0.5)}}}
fn valid(v:Vec3)->bool{v.finite()&&v.x.abs()<=1e6&&v.y.abs()<=1e6&&v.z.abs()<=1e6}
fn distance(p:D,a:D,b:D)->f64{let ab=b.sub(a);let d=ab.dot(ab);let t=if d>0.{(p.sub(a).dot(ab)/d).clamp(0.,1.)}else{0.};p.sub(a.add(ab.mul(t))).len()}
struct Check{a:Motion,b:Motion,clearance:f64,motion:f64,limits:MeshContactLimits}
impl Check {
 fn face(&self,tr:[Motion;3],lo:f64,hi:f64,td:u8,fd:u8,checks:&mut u32)->Result<(),MeshContactError>{
  if *checks>=self.limits.max_checks{return Err(MeshContactError::Budget)}*checks+=1;
  // Swept AABB exact necessary overlap. Include pad for f64 arithmetic.
  const PAD:f64=1e-8;
  let x=tr.map(|v|[v.at(lo),v.at(hi)]);let y=[self.a.at(lo),self.a.at(hi),self.b.at(lo),self.b.at(hi)];
  for axis in 0..3{
   let amin=x.iter().flatten().map(|v|v.0[axis]).fold(f64::INFINITY,f64::min);
   let amax=x.iter().flatten().map(|v|v.0[axis]).fold(f64::NEG_INFINITY,f64::max);
   let bmin=y.iter().map(|v|v.0[axis]).fold(f64::INFINITY,f64::min);
   let bmax=y.iter().map(|v|v.0[axis]).fold(f64::NEG_INFINITY,f64::max);
   if amin>bmax+self.clearance+PAD||bmin>amax+self.clearance+PAD{return Ok(())}
  }
  let mid=(lo+hi)*0.5;let p=tr.map(|v|v.at(mid));let a=self.a.at(mid);let b=self.b.at(mid);
  let center=p[0].add(p[1]).add(p[2]).mul(1./3.);
  // Convex triangle enclosed by this sphere. Temporal Hausdorff bound
  // includes fastest vertex AND fastest capsule endpoint displacement.
  let radius=p.iter().map(|v|v.sub(center).len()).fold(0.,f64::max);
  let movement=(tr.iter().map(|v|v.speed()).fold(0.,f64::max)+self.motion)*(hi-lo)*0.5;
  let dc=distance(center,a,b);
  if dc-radius-movement>=self.clearance+PAD{return Ok(())}
  if dc<self.clearance-PAD||p.iter().any(|&v|distance(v,a,b)<self.clearance-PAD){return Err(MeshContactError::Penetration)}
  // Split uncertainty along strongest contribution; each child triangle
  // lies in the original face at every t. No sample-only acceptance.
  if td<self.limits.max_time_depth&&(movement>=radius||fd>=self.limits.max_face_depth){
   self.face(tr,lo,mid,td+1,fd,checks)?;return self.face(tr,mid,hi,td+1,fd,checks)
  }
  if fd<self.limits.max_face_depth&&radius>PAD{
   let [u,v,w]=tr;let uv=u.mid(v);let vw=v.mid(w);let wu=w.mid(u);
   for child in [[u,uv,wu],[uv,v,vw],[wu,vw,w],[uv,vw,wu]]{self.face(child,lo,hi,td,fd+1,checks)?}return Ok(())
  }
  if td<self.limits.max_time_depth&&movement>PAD{
   self.face(tr,lo,mid,td+1,fd,checks)?;return self.face(tr,mid,hi,td+1,fd,checks)
  }
  Err(MeshContactError::Unresolved)
 }
}
/// Inputs must be exact adapter-owned previous/current realized vertex buffers,
/// not guide points. Indices are the resolved zero-based current draw triangle
/// list; the prior topology must be identical. No implied scalp exemptions.
pub fn certify_mesh_contact(draw:DrawIdentity,previous:&CompletedFrame,current:&CompletedFrame,triangles:&[[u32;3]],capsules:&[Capsule],evidence:MeshContactEvidence,limits:MeshContactLimits)->Result<MeshContactReport,MeshContactError>{
 if !evidence.exact_previous_and_current_realized_mesh||!evidence.exact_indexed_triangle_list||!evidence.same_verified_coordinate_space||!evidence.complete_relevant_collider_set||!evidence.linear_motion_samples_verified||evidence.collider_count!=capsules.len()||evidence.previous_collider_generation!=previous.collider_generation||evidence.current_collider_generation!=current.collider_generation{return Err(MeshContactError::Evidence)}
 let n=current.positions.len();let count=triangles.len().checked_mul(3).ok_or(MeshContactError::Invalid)?;
 if !draw.valid()||previous.key!=current.key||current.key!=draw.hair||previous.topology_generation!=current.topology_generation||current.topology_generation!=draw.topology_generation||previous.pose_generation==0||current.pose_generation!=draw.pose_generation||previous.collider_generation==0||current.collider_generation!=draw.collider_generation||previous.tick>=current.tick||previous.positions.len()!=n||n!=draw.vertex_count as usize||n==0||n>250_000||triangles.is_empty()||triangles.len()>500_000||count!=draw.args.index_count as usize||!limits.clearance.is_finite()||limits.clearance<0.||limits.max_checks==0||limits.max_time_depth>20||limits.max_face_depth>16||!previous.positions.iter().chain(current.positions.iter()).copied().all(valid)||triangles.iter().flatten().any(|&i|i as usize>=n)||capsules.iter().any(|c|!c.radius.is_finite()||c.radius<0.||![c.previous_a,c.previous_b,c.current_a,c.current_b].into_iter().all(valid)){return Err(MeshContactError::Invalid)}
 let motion=|i:usize|Motion::v(previous.positions[i],current.positions[i]);let mut checks=0;
 for c in capsules{
  let a=Motion::v(c.previous_a,c.current_a);let b=Motion::v(c.previous_b,c.current_b);
  let check=Check{a,b,clearance:c.radius as f64+limits.clearance as f64,motion:a.speed().max(b.speed()),limits};
  // Include every vertex, even vertices unreferenced by the draw index list.
  for i in 0..n{check.face([motion(i);3],0.,1.,0,0,&mut checks)?}
  for t in triangles{check.face(t.map(|i|motion(i as usize)),0.,1.,0,0,&mut checks)?}
 }
 Ok(MeshContactReport{checks,certificate:FullMeshContactCertificate{hair:draw.hair,pose_generation:draw.pose_generation,topology_generation:draw.topology_generation,collider_generation:draw.collider_generation,frame_tick:current.tick,vertex_count:draw.vertex_count,index_count:draw.args.index_count,every_displaced_vertex_and_face_verified:true,every_relevant_current_collider_verified:true,no_disallowed_penetration:true}})
}
#[cfg(test)]mod tests{
 use super::*;use crate::{native_draw::{DrawArguments,ResourceIdentity},runtime::HairIdentity};
 fn v(x:f32,y:f32,z:f32)->Vec3{Vec3::new(x,y,z)}
 fn data(old:[Vec3;3],new:[Vec3;3])->(DrawIdentity,CompletedFrame,CompletedFrame,MeshContactEvidence){
  let hair=HairIdentity{sim:1,mesh:2,rig:3,material:4,outfit:5,occult_form:0,lot_generation:1,device_generation:1,instance_generation:1,lod:0};let r=ResourceIdentity{handle:1,generation:1,device_generation:1};
  let d=DrawIdentity{hair,context_generation:1,original_vertex:r,original_index:r,pipeline:r,pass_generation:1,pose_generation:2,topology_generation:1,collider_generation:2,vertex_count:3,position_slot:0,stride:12,position_offset:0,args:DrawArguments{index_count:3,instance_count:1,first_index:0,vertex_offset:0,first_instance:0}};
  let a=CompletedFrame{key:hair,tick:1,pose_generation:1,topology_generation:1,collider_generation:1,positions:Box::new(old)};
  let b=CompletedFrame{key:hair,tick:2,pose_generation:2,topology_generation:1,collider_generation:2,positions:Box::new(new)};
  let e=MeshContactEvidence{exact_previous_and_current_realized_mesh:true,exact_indexed_triangle_list:true,same_verified_coordinate_space:true,complete_relevant_collider_set:true,linear_motion_samples_verified:true,previous_collider_generation:1,current_collider_generation:2,collider_count:1};(d,a,b,e)
 }
 fn cap()->Capsule{Capsule{previous_a:v(0.,0.,-0.1),previous_b:v(0.,0.,0.1),current_a:v(0.,0.,-0.1),current_b:v(0.,0.,0.1),radius:0.1}}
 #[test]fn realized_card_counterexample_rejects_even_when_guide_clear(){
  let old=[v(0.11,0.,0.),v(0.2,0.01,0.),v(0.2,-0.01,0.)];let new=[v(0.03,0.,0.),old[1],old[2]];
  let(d,a,b,e)=data(old,new);assert_eq!(certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],e,MeshContactLimits::default()),Err(MeshContactError::Penetration));
 }
 #[test]fn interior_and_midtime_crossings_are_not_endpoint_only(){
  let p=[v(-0.2,-0.2,0.),v(0.2,-0.2,0.),v(0.,0.4,0.)];let(d,a,b,e)=data(p,p);
  assert_eq!(certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],e,MeshContactLimits::default()),Err(MeshContactError::Penetration));
  let p=[v(-0.2,0.,0.),v(-0.2,0.01,0.),v(-0.2,0.,0.01)];let q=p.map(|x|v(0.2,x.y,x.z));let(d,a,b,e)=data(p,q);
  assert_eq!(certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],e,MeshContactLimits::default()),Err(MeshContactError::Penetration));
 }
 #[test]fn clear_complete_certificate_and_budget_or_missing_evidence_fail_closed(){
  let p=[v(0.2,0.,0.),v(0.2,0.01,0.),v(0.2,0.,0.01)];let(d,a,b,e)=data(p,p);
  let r=certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],e,MeshContactLimits::default()).unwrap();assert_eq!(r.certificate.frame_tick,2);assert_eq!(r.certificate.vertex_count,3);
  assert_eq!(certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],MeshContactEvidence{complete_relevant_collider_set:false,..e},MeshContactLimits::default()),Err(MeshContactError::Evidence));
  assert_eq!(certify_mesh_contact(d,&a,&b,&[[0,1,2]],&[cap()],e,MeshContactLimits{max_checks:1,..MeshContactLimits::default()}),Err(MeshContactError::Budget));
 }
}
