//! Detached solver-to-GPU test with controlled moving hand and installed VS.
#[path = "../../../rust/src/lib.rs"]
mod production;
pub use production::*;
use external_cas_shader::{Limits, ShaderLibrary, Stage};
use instance::fixture::Fixture;
use post_skin::{Delta, Pass, Scratch};
use solver::Vec3;
use std::{ffi::CString, path::Path, sync::atomic::AtomicBool};

#[repr(C)]
struct Program {
    id:u32, bytes:*const u8, len:usize, digest:*const std::ffi::c_char
}
#[link(name="cas_warp")]
extern "C" {
    fn verify_residual(programs:*const Program, vertices:*const [f32;4], corners:*const u32,
        changes:*const Delta, tick:u64, pose:u64, contact:u64, owner:u64, topology:u64,
        controls: unsafe extern "C" fn(u64,u64,f32,f32,*mut f32)->u32,toggle:extern "C" fn(u32)->u32) -> i32;
}
extern "C" fn toggle(enabled:u32)->u32{
    let mut setting=settings::ThpSettings::preset(1).unwrap();
    setting.enabled=enabled;
    unsafe {settings::thp_settings_set(0,0,&setting)}
}
#[test]
fn solver_to_seven_passes(){
    let stop=AtomicBool::new(false);
    let precomp=std::env::var("THP_TEST_SHADER_PATH").unwrap();
    let lib=ShaderLibrary::open(Path::new(&precomp),Limits::default(),&stop).unwrap();
    let ids=[658u32,900,902,931,933,967,992];
    let shaders=ids.map(|id|lib.shader(Stage::Vertex,id,&stop).unwrap());
    let hashes:Vec<_>=shaders.iter().map(|s|CString::new(s.sha256.as_bytes()).unwrap()).collect();
    let programs:Vec<_>=shaders.iter().enumerate().map(|(i,s)|{
        assert_eq!(s.source_file_sha256,"62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101");
        Program{id:ids[i],bytes:s.dxbc.as_ptr(),len:s.dxbc.len(),digest:hashes[i].as_ptr()}
    }).collect();

    let mut f=Fixture::new();
    // Use exactly representable CAS coordinates before running the real
    // solver and mesh certificate, so no unstated positional slack is needed.
    let snap=|v:f32|(v*8192.).round()/8192.;
    for p in &mut f.vertices {*p=Vec3::new(snap(p.x),snap(p.y),snap(p.z));}
    f.draw.stride=36;
    let mut actor=f.instance();
    let input=f.input();
    let (d,tick,proof)=(input.draw,input.tick,input.proof);
    actor.step(input).unwrap();
    let mut scratch=Scratch::new(4).unwrap();
    let packet=scratch.prepare(&actor,d,tick,&[Vec3::new(1.,0.,0.);4],&[Vec3::new(0.,0.,1.);4]).unwrap();
    let required=ids.map(|id|{
        let mut pass=d;
        if id!=902 {pass.pipeline.handle=id as u64;pass.pass_generation=id as u64;}
        pass
    });
    let observed=required.map(|draw|Pass{draw,proof});
    assert!(packet.passes(&required,&observed[..6]).is_err());
    let passes:Vec<_>=packet.passes(&required,&observed).unwrap().collect();
    assert_eq!(passes.len(),7);
    assert!(passes.iter().all(|p|p.changes()==packet.changes()));
    let changes=packet.changes();
    assert_eq!(changes[0],Delta::default());
    assert!(changes.iter().any(|v|v.position[0]>0.));
    assert!(changes.iter().any(|v|v.normal!=[0.;4]));
    let mut setting=settings::ThpSettings::preset(1).unwrap();
    setting.gravity=0.;
    let mut opts=[0f32;8];
    let read=|o:&mut [f32;8]|unsafe{settings::thp_settings_guide_v1(d.hair.sim,23,0.,0.1,o.as_mut_ptr())};
    assert_eq!(unsafe{settings::thp_settings_set(d.hair.sim,23,&setting)},1);
    assert_eq!(read(&mut opts),1);
    assert_eq!(opts,[1./120.,0.,1.,1.,1.,1.,0.,0.1]);
    setting.enabled=0;
    assert_eq!(unsafe{settings::thp_settings_set(0,0,&setting)},1);
    assert_eq!(read(&mut opts),0);
    setting.enabled=1;
    assert_eq!(unsafe{settings::thp_settings_set(0,0,&setting)},1);
    assert_eq!(read(&mut opts),1);
    let points=f.vertices.map(|p|[p.x,p.y,p.z,1.]);
    assert_eq!(unsafe{
        verify_residual(programs.as_ptr(),points.as_ptr(),f.triangles.as_ptr().cast(),changes.as_ptr(),
            tick,d.pose_generation,d.collider_generation,d.hair.sim,d.topology_generation,settings::thp_settings_guide_v1,toggle)
    },0);
}
