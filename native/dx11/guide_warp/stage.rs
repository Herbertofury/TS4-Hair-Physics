//! Local QA pipe. No game program data is written to the project.
use external_cas_shader::{Limits, ShaderLibrary, Stage};
use std::{
    io::{self, Write},
    path::Path,
    sync::atomic::AtomicBool,
};
fn main() -> Result<(), String> {
    let source = std::env::args_os()
        .nth(1)
        .ok_or("Expected installed PRECOMP")?;
    let stop = AtomicBool::new(false);
    let lib = ShaderLibrary::open(Path::new(&source), Limits::default(), &stop)?;
    let shader = lib.shader(Stage::Vertex, 992, &stop)?;
    if shader.source_file_sha256
        != "62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101"
        || shader.sha256 != "06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0"
        || shader.dxbc.len() != 4024
    {
        return Err("Unqualified stage".into());
    }
    let mut output = io::stdout().lock();
    output.write_all(&shader.dxbc).map_err(|e| e.to_string())?;
    if let Some(arg) = std::env::args_os().nth(2) {
        if arg != "--shadow-first" {
            return Err("Unknown test mode".into());
        }
        let shadow = lib.shader(Stage::Vertex, 931, &stop)?;
        if shadow.source_file_sha256 != shader.source_file_sha256
            || shadow.sha256 != "730aa2d7b0ae6ce5e3f35c412f79b216606fd0024112a3bbf521584fe08025d4"
            || shadow.dxbc.len() != 1756
        {
            return Err("Unqualified shadow pass".into());
        }
        output.write_all(&shadow.dxbc).map_err(|e| e.to_string())?;
    }
    Ok(())
}
