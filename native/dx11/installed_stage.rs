//! Detached test only. The stage remains in memory and is never written to disk.
use external_cas_shader::{Limits, ShaderLibrary, Stage};
use std::{path::Path, sync::atomic::AtomicBool};
#[link(name="direct_stage_test")]
extern "C" {
    fn thp_test_stage_v1(bytes:*const u8, length:usize)->i32;
}
fn main()->Result<(),String>{
    let cancel=AtomicBool::new(false);
    let mut args=std::env::args().skip(1);
    let file=args.next().ok_or("PRECOMP required")?;
    let id=args.next().ok_or("stage required")?.parse().map_err(|_|"bad id")?;
    if !matches!(id,924|978) {return Err("unverified stage".into());}
    let lib=ShaderLibrary::open(Path::new(&file),Limits::default(),&cancel)?;
    let code=lib.shader(Stage::Vertex,id,&cancel)?;
    println!("PRECOMP {} VS{id} {}",code.source_file_sha256,code.sha256);
    if unsafe{thp_test_stage_v1(code.dxbc.as_ptr(),code.dxbc.len())} !=0 {
        return Err("direct observer fixture failed".into());
    }
    Ok(())
}
