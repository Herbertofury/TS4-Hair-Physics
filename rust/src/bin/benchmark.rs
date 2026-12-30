//! Sequential portable-core workload; baseline mirrors tests/benchmark.cpp.
//! No collisions, no engine integration, no rendering. This is not Sims 4 FPS.
//! Run `cargo run --release --bin benchmark`; `-- --high-lod` adds a separate stress test.
use std::time::Instant;
use ts4_hair_physics::solver::{Config, Guide, Vec3, initialize, step};

fn run_scene(sims: usize, guides_per_sim: usize, nodes_per_guide: usize) -> Result<(), &'static str> {
    let mut guides = Vec::with_capacity(sims * guides_per_sim);
    for i in 0..sims * guides_per_sim {
        let mut points = Vec::with_capacity(nodes_per_guide);
        for k in 0..nodes_per_guide {
            // Keep baseline coordinate expressions exactly aligned with C++.
            points.push(Vec3 { x: (i % 16) as f32 * 0.025_f32, y: 0.0, z: -0.06_f32 * k as f32 });
        }
        let mut guide = Guide::default();
        if !initialize(&mut guide, points) { return Err("initialize failed"); }
        guides.push(guide);
    }
    let cfg = Config { dt: 1.0_f32 / 60.0, ..Config::default() };
    let mut ms = Vec::with_capacity(120);
    for n in 0..140 {
        let start = Instant::now();
        for guide in &mut guides {
            let root = guide.rest()[0] + Vec3 { x: 0.04_f32 * (n as f32 * 0.03_f32).sin(), y: 0.0, z: 0.0 };
            if !step(guide, root, Vec3 { x: 2.0, y: 0.0, z: 0.0 }, &[], &cfg) { return Err("step failed"); }
        }
        let elapsed = start.elapsed();
        if n >= 20 { ms.push(elapsed.as_secs_f64() * 1000.0); }
    }
    // Keep output observable, outside timed samples. Do not substitute for parity tests.
    std::hint::black_box(&guides);
    ms.sort_by(f64::total_cmp);
    let quantile = |q: f64| ms[(q * ms.len() as f64).ceil() as usize - 1];
    println!("{sims} virtual Sims, {} guides, median {:.4} ms p95 {:.4} ms p99 {:.4} ms",
        guides.len(), quantile(0.5), quantile(0.95), quantile(0.99));
    Ok(())
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() && (args.len() != 1 || args[0] != "--high-lod") {
        eprintln!("Usage: benchmark [--high-lod]");
        return std::process::ExitCode::FAILURE;
    }
    println!("Synthetic CPU solver only; milliseconds per sequential virtual scene update; not Sims 4 FPS.");
    for sims in [1, 8, 20, 40] {
        if let Err(e) = run_scene(sims, 16, 8) {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    }
    if !args.is_empty() {
        println!("OPTIONAL HIGH-LOD stress (64 guides per Sim, 24 nodes per guide); not comparable to baseline.");
        for sims in [1, 8, 20, 40] {
            if let Err(e) = run_scene(sims, 64, 24) {
                eprintln!("{e}");
                return std::process::ExitCode::FAILURE;
            }
        }
    }
    std::process::ExitCode::SUCCESS
}
