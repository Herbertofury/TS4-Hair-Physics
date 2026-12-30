//! Read-only diagnostic built against an existing External CAS shader reader.
//! Emits input/output signatures and hashes only. Never exports shader bodies.
use external_cas_shader::{Limits, ShaderLibrary, Stage};
use std::{path::Path, sync::atomic::AtomicBool};
#[cfg(warp_test)]
#[link(name="warp_fixture")]
extern "C" {
    fn verify_warp(code:*const u8, bytes:usize)->i32;
}

fn word(data: &[u8], i: usize) -> Result<usize, String> {
    Ok(u32::from_le_bytes(data.get(i..i+4).ok_or("truncated")?.try_into().unwrap()) as usize)
}
fn signature(dx: &[u8], target: &[u8;4]) -> Result<(),String> {
    let n=word(dx,28)?;
    for i in 0..n {
        let off=word(dx,32+i*4)?;
        if dx.get(off..off+4)!=Some(target) {continue;}
        let data=dx.get(off+8..off+8+word(dx,off+4)?).ok_or("sig length")?;
        for j in 0..word(data,0)? {
            let b=8+24*j;
            let raw=data.get(word(data,b)?..).ok_or("sig name")?;
            let len=raw.iter().position(|&v|v==0).ok_or("name")?;
            if len>64 {return Err("name too long".into());}
            let name=std::str::from_utf8(&raw[..len]).map_err(|_|"name")?;
            println!("r{} {}{} type={} system={} mask={:x} rw={:x}",word(data,b+16)?,name,word(data,b+4)?,word(data,b+12)?,word(data,b+8)?,word(data,b+20)?&15,(word(data,b+20)?>>8)&15);
        }
        return Ok(());
    }
    Err("unsupported signature".into())
}
fn main()->Result<(),String>{
    let cancel=AtomicBool::new(false);
    let mut args=std::env::args().skip(1);
    let file=args.next().ok_or("PRECOMP")?;
    let lib=ShaderLibrary::open(Path::new(&file),Limits::default(),&cancel)?;
    for id in args {
        let (stage,target)=match id.get(..2){ Some("vs")=>(Stage::Vertex,b"OSGN"),Some("ps")=>(Stage::Pixel,b"ISGN"),_=>return Err("stage id".into())};
        let code=lib.shader(stage,id[2..].parse().map_err(|_|"stage index")?,&cancel)?;
        println!("{id} {} {} {:02x?}",code.source_file_sha256,code.sha256,&code.dxbc[4..20]);
        signature(&code.dxbc,target)?;
        #[cfg(warp_test)]
        if id=="vs924" || id=="vs978" {
            let rc=unsafe {verify_warp(code.dxbc.as_ptr(),code.dxbc.len())};
            if rc!=0 {return Err(format!("WARP failed at line {rc}"));}
        }
    }
    Ok(())
}
