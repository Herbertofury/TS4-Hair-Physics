//! Detached WARP fixture. Read installed VS objects using the owner's existing
//! External CAS library. No original shader or user asset is written.
use external_cas_shader::{Limits, ShaderLibrary, Stage};
use std::{ffi::CString, path::Path, sync::atomic::AtomicBool};
#[link(name = "cas_warp")]
extern "C" {
    fn verify(vs: u32, code: *const u8, len: usize, hash: *const std::ffi::c_char) -> i32;
}
fn main() -> Result<(), String> {
    let cancel = AtomicBool::new(false);
    let path = std::env::args().nth(1).ok_or("Missing PRECOMP path")?;
    let lib = ShaderLibrary::open(Path::new(&path), Limits::default(), &cancel)?;
    for id in [658, 900, 902, 931, 933, 967, 992] {
        let code = lib.shader(Stage::Vertex, id, &cancel)?;
        if code.source_file_sha256
            != "62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101"
        {
            return Err("Unverified PRECOMP identity".to_owned());
        }
        let digest = CString::new(code.sha256.as_bytes()).unwrap();
        let rc = unsafe { verify(id, code.dxbc.as_ptr(), code.dxbc.len(), digest.as_ptr()) };
        if rc != 0 {
            return Err(format!("VS{id} WARP failure at line {rc}"));
        }
        println!("VS{id} {} {} PASS", code.dxbc.len(), code.sha256);
    }
    Ok(())
}
