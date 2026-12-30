//! C ABI for a registered renderer-owned transient deformation plan.
//! All state is worker-thread local; the game adapter must supply valid borrowed
//! buffers, actual current identity and genuine contact/ownership proof.
//! No allocation occurs during apply; no original asset is ever written.
use crate::{deform::{deform_transient_with_pins, DeformResult, NativePose, PoseKey, SolvedPose, VertexBinding},
    runtime::{ActivationProof, HairIdentity}, solver::Vec3};
use std::{cell::RefCell, collections::HashMap, mem::{align_of,size_of},
    panic::{catch_unwind,AssertUnwindSafe}, slice, sync::atomic::{AtomicU64,Ordering}};

#[repr(C)]
#[derive(Clone,Copy)]
pub struct BindingV1 { pub guide_a:u32,pub guide_b:u32,pub blend:f32,pub mobility:f32,pub rigid:u32 }
#[repr(C)]
#[derive(Clone,Copy)]
pub struct PoseKeyV1 {
    pub sim:u64,pub mesh:u64,pub rig:u64,pub material:u64,pub outfit:u64,pub occult_form:u64,
    pub lot_generation:u64,pub device_generation:u64,pub instance_generation:u64,
    pub pose_generation:u64,pub topology_generation:u64,pub lod:u32,
}
impl PoseKeyV1 {
    fn key(self)->Option<PoseKey>{
        if self.lod>u8::MAX as u32 {return None;}
        let key=PoseKey{hair:HairIdentity{sim:self.sim,mesh:self.mesh,rig:self.rig,material:self.material,
            outfit:self.outfit,occult_form:self.occult_form,lot_generation:self.lot_generation,
            device_generation:self.device_generation,instance_generation:self.instance_generation,lod:self.lod as u8},
            pose_generation:self.pose_generation,topology_generation:self.topology_generation};
        key.valid().then_some(key)
    }
}
const MAX_VERTICES:usize=250_000;
const MAX_GUIDES:usize=4096;
struct Plan{
    bindings:Vec<VertexBinding>,pinned:Vec<usize>,max_displacement:f32,
    owner:Option<(HairIdentity,u64,usize)>,
}
thread_local! {static PLANS:RefCell<HashMap<u64,Plan>>=RefCell::new(HashMap::new());}
static NEXT:AtomicU64=AtomicU64::new(1);

fn range<T>(p:*const T,n:usize)->Option<(usize,usize)>{
    let a=p as usize; if a==0||a%align_of::<T>()!=0||n==0{return None}
    let bytes=n.checked_mul(size_of::<T>())?;
    if bytes>isize::MAX as usize{return None}
    Some((a,a.checked_add(bytes)?))
}
fn disjoint(a:(usize,usize),b:(usize,usize))->bool{a.1<=b.0||b.1<=a.0}
fn proof(bits:u32)->Option<ActivationProof>{
    if bits&!0x7f!=0{return None}
    Some(ActivationProof{installed_patch_verified:bits&1!=0,renderer_verified:bits&2!=0,
        exact_hair_draw_verified:bits&4!=0,actual_pose_and_morph_generation_verified:bits&8!=0,
        exclusive_deformation_ownership_verified:bits&16!=0,body_physics_present:bits&32!=0,
        body_physics_pose_interop_verified:bits&64!=0})
}
/// # Safety
/// Caller supplies a valid readable aligned array of n BindingV1, stable during this call.
/// Non-null and checked extents cannot establish arbitrary pointer readability.
#[no_mangle]
pub unsafe extern "C" fn thp_deform_plan_create_v1(bindings:*const BindingV1,n:usize,max_displacement:f32)->u64{
    let root=0u32;
    // SAFETY: local root extent is valid, bindings rely on caller contract.
    unsafe{thp_deform_plan_create_v2(bindings,n,&root,1,max_displacement)}
}
/// # Safety
/// Caller guarantees both readable arrays' extents. Pins are stored at plan creation.
#[no_mangle]
pub unsafe extern "C" fn thp_deform_plan_create_v2(bindings:*const BindingV1,n:usize,pins:*const u32,pins_count:usize,max_displacement:f32)->u64{
    catch_unwind(AssertUnwindSafe(||{
        if n>MAX_VERTICES||range(bindings,n).is_none()||pins_count>MAX_GUIDES||range(pins,pins_count).is_none()
            ||!max_displacement.is_finite()||!(0.0..=1.0e3).contains(&max_displacement){return 0}
        // SAFETY: caller owns and guarantees valid read-only extent; shape checked above.
        let src=unsafe{slice::from_raw_parts(bindings,n)};
        let pinned=unsafe{slice::from_raw_parts(pins,pins_count)};
        if pinned[0]!=0||pinned.windows(2).any(|w|w[0]>=w[1])||pinned.iter().any(|&i|i as usize>=MAX_GUIDES){return 0}

        if src.iter().any(|b| b.rigid>1||b.guide_a as usize>=MAX_GUIDES||b.guide_b as usize>=MAX_GUIDES||
                !b.blend.is_finite()||!(0.0..=1.0).contains(&b.blend)||!b.mobility.is_finite()||
                !(0.0..=1.0).contains(&b.mobility)){return 0}
        PLANS.with(|plans|{
            let Ok(mut plans)=plans.try_borrow_mut()else{return 0};
            if plans.len()>=1024{return 0}
            let id=loop{let value=NEXT.load(Ordering::Relaxed);let Some(next)=value.checked_add(1)else{return 0};if NEXT.compare_exchange_weak(value,next,Ordering::Relaxed,Ordering::Relaxed).is_ok(){break value}};
            if id==0{return 0}
            plans.insert(id,Plan{owner:None,bindings:src.iter().map(|b|VertexBinding{
                guide_a:b.guide_a as usize,guide_b:b.guide_b as usize,blend:b.blend,mobility:b.mobility,rigid:b.rigid!=0
            }).collect(),pinned:pinned.iter().map(|&i|i as usize).collect(),max_displacement});id
        })
    })).unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn thp_deform_plan_release_v1(id:u64)->u32{
    catch_unwind(AssertUnwindSafe(||PLANS.with(|p|p.try_borrow_mut().ok().is_some_and(|mut h|h.remove(&id).is_some()) as u32))).unwrap_or(0)
}
/// # Safety
/// Caller must own readable stable arrays and a distinct writable output array.
/// Output must not overlap any input; checked ranges reject overlapping calls.
/// All proof bits originate from the supported, verified game adapter.
#[no_mangle]
pub unsafe extern "C" fn thp_deform_apply_v1(
    id:u64,native_key:PoseKeyV1,solved_key:PoseKeyV1,proof_bits:u32,contact_accepted:u32,
    vertices:*const Vec3,vertex_count:usize,native_guides:*const Vec3,solved_guides:*const Vec3,
    guide_count:usize,out:*mut Vec3,out_count:usize)->u32{
    catch_unwind(AssertUnwindSafe(||{
        if vertex_count>MAX_VERTICES||guide_count>MAX_GUIDES||guide_count<2||
            vertex_count!=out_count||contact_accepted>1{return 3}
        let Some((v,n,s,o))=range(vertices,vertex_count).zip(range(native_guides,guide_count))
            .zip(range(solved_guides,guide_count)).zip(range(out.cast_const(),out_count))
            .map(|(((v,n),s),o)|(v,n,s,o)) else{return 3};
        if !disjoint(o,v)||!disjoint(o,n)||!disjoint(o,s){return 3}
        let (Some(nk),Some(sk),Some(p))=(native_key.key(),solved_key.key(),proof(proof_bits)) else{return 3};
        PLANS.with(|plans|{
            let Ok(mut plans)=plans.try_borrow_mut()else{return 3};
            let Some(plan)=plans.get_mut(&id)else{return 3};
            if plan.bindings.len()!=vertex_count{return 3}
            // The native and solved keys can both refer to the same NEW
            // instance. Their equality alone cannot qualify old bindings.
            let owner=(nk.hair,nk.topology_generation,guide_count);
            if plan.owner.is_some_and(|bound|bound!=owner){return 2}
            // SAFETY: caller guarantees buffer validity, checked extents,
            // alignment and distinct output. All borrowing is scoped to this call.
            let orig=unsafe{slice::from_raw_parts(vertices,vertex_count)};
            let ng=unsafe{slice::from_raw_parts(native_guides,guide_count)};
            let sg=unsafe{slice::from_raw_parts(solved_guides,guide_count)};
            let dst=unsafe{slice::from_raw_parts_mut(out,out_count)};
            match deform_transient_with_pins(p,&NativePose{key:nk,vertices:orig,guides:ng},
                &SolvedPose{source:sk,guides:sg,accepted_contact:contact_accepted==1},
                &plan.bindings,&plan.pinned,plan.max_displacement,dst){
                DeformResult::Applied{..}=>{plan.owner=Some(owner);0},DeformResult::NativeUnverified=>1,
                DeformResult::NativeStale=>2,DeformResult::NativeInvalid=>3,
                DeformResult::NativeContactFallback=>4,DeformResult::NativeOutOfBounds=>5,
            }
        })
    })).unwrap_or(3)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn k()->PoseKeyV1{PoseKeyV1{sim:1,mesh:2,rig:3,material:4,outfit:5,occult_form:0,
        lot_generation:6,device_generation:7,instance_generation:8,pose_generation:9,topology_generation:10,lod:0}}
    #[test] fn native_abi_plan_reuse_rejects_alias_and_unverified_draw(){
        let b=[BindingV1{guide_a:0,guide_b:1,blend:1.,mobility:1.,rigid:0}];
        let id=unsafe{thp_deform_plan_create_v1(b.as_ptr(),1,1.)};assert_ne!(id,0);
        let mut v=[Vec3::new(1.,2.,3.)];let n=[Vec3::ZERO,Vec3::new(0.,0.,-1.)];
        let s=[Vec3::ZERO,Vec3::new(0.2,0.,-1.)];let mut out=[Vec3::ZERO];
        assert_eq!(unsafe{thp_deform_apply_v1(id,k(),k(),0,1,v.as_ptr(),1,n.as_ptr(),s.as_ptr(),2,out.as_mut_ptr(),1)},1);
        assert_eq!(out,[Vec3::ZERO]);
        let alias=v.as_mut_ptr();
        assert_eq!(unsafe{thp_deform_apply_v1(id,k(),k(),31,1,alias.cast_const(),1,n.as_ptr(),s.as_ptr(),2,alias,1)},3);
        assert_eq!(v,[Vec3::new(1.,2.,3.)]);
        for _ in 0..3{
            assert_eq!(unsafe{thp_deform_apply_v1(id,k(),k(),31,1,v.as_ptr(),1,n.as_ptr(),s.as_ptr(),2,out.as_mut_ptr(),1)},0);
            assert_eq!(out,[Vec3::new(1.2,2.,3.)]);
        }
        assert_eq!(thp_deform_plan_release_v1(id),1);assert_eq!(thp_deform_plan_release_v1(id),0);
    }
    #[test] fn first_success_binds_only_one_instance_topology_and_guide_layout(){
        let b=BindingV1{guide_a:0,guide_b:1,blend:1.,mobility:1.,rigid:0};
        let id=unsafe{thp_deform_plan_create_v1(&b,1,1.)};
        assert_ne!(id,0);
        let v=[Vec3::new(1.,2.,3.)];let n=[Vec3::ZERO;3];
        let s=[Vec3::ZERO,Vec3::new(0.2,0.,0.),Vec3::ZERO];
        let apply=|key,bits,count,out:&mut Vec3|unsafe{
            thp_deform_apply_v1(id,key,key,bits,1,v.as_ptr(),1,n.as_ptr(),s.as_ptr(),count,out,1)
        };
        let mut out=Vec3::ZERO;
        let other=PoseKeyV1{sim:2,..k()};
        assert_eq!(apply(other,0,2,&mut out),1);
        assert_eq!(apply(k(),31,2,&mut out),0);
        out=Vec3::ZERO;
        for stale in [other,PoseKeyV1{instance_generation:12,..k()},PoseKeyV1{lod:1,..k()},
                PoseKeyV1{topology_generation:15,..k()},PoseKeyV1{occult_form:3,..k()}]{
            assert_eq!(apply(stale,31,2,&mut out),2);
        }
        assert_eq!(apply(k(),31,3,&mut out),2);
        assert_eq!(out,Vec3::ZERO);
        assert_eq!(apply(PoseKeyV1{pose_generation:18,..k()},31,2,&mut out),0);
        assert_eq!(out,Vec3::new(1.2,2.,3.));
        assert_eq!(thp_deform_plan_release_v1(id),1);
    }
}
