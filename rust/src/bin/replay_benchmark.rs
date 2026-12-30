//! Replay actual independent-guide solver and collision work, not Sims FPS.
//! Sequential and persistent-worker paths take identical prebuilt input clips.
use std::{sync::Arc,time::Instant,process::ExitCode,path::PathBuf};
use ts4_hair_physics::{capsule::{Capsule,ProjectionConfig},runtime::HairIdentity,
    replay::{ColliderSet,GuideInput,GuideSpec,GuideState,ParallelReplay,ReplayClip,ReplayFrame,ReplaySource,SequentialReplay,StepReport},solver::{Config,Sphere,Vec3}};

fn identity(sim:usize)->HairIdentity {HairIdentity{sim:sim as u64,mesh:1,rig:2,material:3,outfit:4,occult_form:5,lot_generation:6,device_generation:7,instance_generation:8,lod:0}}
fn clip(sims:usize,with_capsules:bool)->ReplayClip {
    let guides=16; let nodes=8;
    let specs=(0..sims).flat_map(|sim|(0..guides).map(move|g|GuideSpec{identity:identity(sim),guide_ordinal:g as u32,
        rest:(0..nodes).map(|n|Vec3::new(sim as f32*2.+g as f32*0.025,0.,-0.06*n as f32)).collect()})).collect::<Vec<_>>();
    let frames=(0..140).map(|tick|{
        let offset=0.04*(tick as f32*0.03).sin();let old_offset=0.04*((tick as f32-1.)*0.03).sin();
        let colliders=(0..sims).map(|sim|{let origin=sim as f32*2.;ColliderSet{
            spheres:vec![Sphere{center:Vec3::new(origin+0.13+offset,0.02,-0.27),radius:0.02}].into_boxed_slice(),
            capsules:if with_capsules{vec![Capsule{previous_a:Vec3::new(origin+0.20+old_offset,0.4,-0.2),previous_b:Vec3::new(origin+0.20+old_offset,0.4,-0.4),current_a:Vec3::new(origin+0.20+offset,0.4,-0.2),current_b:Vec3::new(origin+0.20+offset,0.4,-0.4),radius:0.025}].into_boxed_slice()}else{Box::new([])},
        }}).collect::<Vec<_>>();
        Arc::new(ReplayFrame{tick,inputs:(0..sims*guides).map(|i|GuideInput{root:specs[i].rest[0]+Vec3::new(offset,0.,0.),inertial_accel:Vec3::new(2.,0.,0.),collider_set:i/guides}).collect(),
            collider_sets:colliders.into_boxed_slice(),config:Config{dt:1./120.,..Config::default()},projection:ProjectionConfig::default()})
    }).collect::<Vec<_>>();
    ReplayClip{source:ReplaySource::Synthetic,specs:specs.into_boxed_slice(),frames:frames.into_boxed_slice()}
}
struct Sample { timed:Vec<f64>, reports:Vec<StepReport>, states:Vec<GuideState>, workers:usize }
#[derive(Clone,Copy)]
enum Schedule { Serial, Pool, Adaptive }
impl Schedule {
    fn engine(self,clip:&ReplayClip,workers:usize)->Result<ParallelReplay,String>{
        match self {
            Self::Adaptive=>ParallelReplay::for_worker(&clip.specs,workers),
            Self::Pool=>ParallelReplay::new(&clip.specs,workers),
            Self::Serial=>return Err("serial uses SequentialReplay".into()),
        }.map_err(|e|format!("{e:?}"))
    }
}
fn sample(clip:&ReplayClip,workers:usize,schedule:Schedule)->Result<Sample,String>{
    let warmup=20_usize.min(clip.frames.len().saturating_sub(1)) as u64;
    let mut times=Vec::with_capacity(clip.frames.len()-warmup as usize);let mut reports=Vec::with_capacity(clip.frames.len());
    if !matches!(schedule,Schedule::Serial) {
        let mut engine=schedule.engine(clip,workers)?;
        for frame in &clip.frames {let now=Instant::now();engine.submit(frame).map_err(|e|format!("{e:?}"))?;
            let report=engine.wait_complete().map_err(|e|format!("{e:?}"))?.ok_or("missing completed replay frame")?;
            let elapsed=now.elapsed();if frame.tick>=warmup{times.push(elapsed.as_secs_f64()*1000.);}reports.push(report);}
        Ok(Sample{timed:times,reports,states:engine.states_worker().map_err(|e|format!("{e:?}"))?,workers:engine.workers()})
    }else{
        let mut engine=SequentialReplay::new(&clip.specs).map_err(|e|format!("{e:?}"))?;
        for frame in &clip.frames {let now=Instant::now();let report=engine.step(frame).map_err(|e|format!("{e:?}"))?;
            let elapsed=now.elapsed();if frame.tick>=warmup{times.push(elapsed.as_secs_f64()*1000.);}reports.push(report);}
        Ok(Sample{timed:times,reports,states:engine.states(),workers:1})
    }
}
fn percentile(mut values:Vec<f64>,q:f64)->f64 {values.sort_by(f64::total_cmp);values[(q*values.len() as f64).ceil() as usize-1]}
fn verify_trajectory(clip:&ReplayClip,workers:usize,schedule:Schedule)->Result<(),String>{
    let mut serial=SequentialReplay::new(&clip.specs).map_err(|e|format!("{e:?}"))?;
    let mut parallel=schedule.engine(clip,workers)?;
    for frame in &clip.frames {
        let expected=serial.step(frame).map_err(|e|format!("{e:?}"))?;
        parallel.submit(frame).map_err(|e|format!("{e:?}"))?;
        let got=parallel.wait_complete().map_err(|e|format!("{e:?}"))?.ok_or("missing verification frame")?;
        if got!=expected || parallel.states_worker().map_err(|e|format!("{e:?}"))?!=serial.states(){return Err(format!("exact trajectory differs at tick {}",frame.tick));}
    }
    Ok(())
}
fn compare(clip:&ReplayClip,workers:usize,pairs:usize,label:&str,schedule:Schedule)->Result<(),String>{
    clip.validate().map_err(|e|format!("{e:?}"))?;
    // Exact complete per-frame state proof outside timed samples; the paired
    // timings additionally join every report and exact terminal positions.
    verify_trajectory(clip,workers,schedule)?;
    let policy=if matches!(schedule,Schedule::Adaptive){"adaptive"}else{"pool"};
    let mut sr=Vec::with_capacity(pairs);let mut pr=Vec::with_capacity(pairs);let mut sa=Vec::new();let mut pa=Vec::new();
    let mut worker_count=0;let mut rejected=0;let mut projection_calls=0;let mut projection_samples=0;
    for i in 0..pairs {
        let (a,b)=if i%2==0{(sample(clip,workers,Schedule::Serial)?,sample(clip,workers,schedule)?)}else{let b=sample(clip,workers,schedule)?;let a=sample(clip,workers,Schedule::Serial)?;(a,b)};
        if a.reports!=b.reports||a.states!=b.states{return Err(format!("equal-work replay parity failed for {label} pair {i}"));}
        worker_count=b.workers;sr.push(percentile(a.timed.clone(),0.5));pr.push(percentile(b.timed.clone(),0.5));
        sa.extend(a.timed);pa.extend(b.timed);rejected+=a.reports.iter().map(|r|r.attempted-r.accepted).sum::<usize>();
        projection_calls+=a.reports.iter().map(|r|r.projection_calls).sum::<u64>();projection_samples+=a.reports.iter().map(|r|r.projection_samples).sum::<u64>();
    }
    let serial=percentile(sr,0.5);let parallel=percentile(pr,0.5);
    println!("scene={label} policy={policy} guides={} total_fixed_steps={} pairs={pairs} workers={worker_count} serial_median_ms={serial:.6} parallel_median_ms={parallel:.6} ratio={:.6} serial_max_ms={:.6} parallel_max_ms={:.6} serial_p95_ms={:.6} parallel_p95_ms={:.6} serial_p99_ms={:.6} parallel_p99_ms={:.6} rejected_steps={rejected} projection_calls={projection_calls} projection_samples={projection_samples} exact_reports_and_final_state=true exact_untimed_every_frame_trajectory=true",clip.specs.len(),clip.frames.len(),parallel/serial,percentile(sa.clone(),1.),percentile(pa.clone(),1.),percentile(sa.clone(),0.95),percentile(pa.clone(),0.95),percentile(sa,0.99),percentile(pa,0.99));
    Ok(())
}
fn run(workers:usize,pairs:usize,capsules:bool,source:Option<PathBuf>,schedule:Schedule,single:bool)->Result<(),String>{
    println!("Fixed-input portable CPU replay, identical guide work and collision queries. Not Sims FPS or proof of live capture authority.");
    println!("Alternating sequential/parallel order; timing includes dispatch, completion and collision. Up to20 warmup; every fixed update executed.");
    if let Some(path)=source {
        if capsules || single{return Err("--capsule and --single require synthetic fixtures".into());}
        let file=std::fs::File::open(&path).map_err(|e|e.to_string())?;
        let clip=ts4_hair_physics::replay::io::read_clip(std::io::BufReader::new(file),ts4_hair_physics::replay::io::Limits::default()).map_err(|e|format!("capture rejected: {e:?}"))?;
        println!("Replay capture caller provenance={:?}; external capture validity must be independently verified.",clip.source);
        compare(&clip,workers,pairs,"external_file",schedule)?;
    }else{
        println!("SYNTHETIC fixture; no live pose data.");
        for sims in [1,8,20,40] {
            let clip=clip(sims,capsules);
            compare(&clip,workers,pairs,&format!("{sims}_virtual_sims"),schedule)?;
            if single {break;}
        }
    }
    Ok(())
}
fn main()->ExitCode{
    let mut schedule=Schedule::Adaptive;let mut single=false;
    let mut workers=4;let mut pairs=5;let mut capsules=false;let mut source=None;let mut a=std::env::args().skip(1);
    while let Some(arg)=a.next(){match arg.as_str(){"--pool"=>schedule=Schedule::Pool,"--single"=>single=true,"--workers"=>match a.next().and_then(|x|x.parse::<usize>().ok()).filter(|x|*x>0){Some(x)=>workers=x,None=>{eprintln!("invalid worker count");return ExitCode::FAILURE;}},"--pairs"=>match a.next().and_then(|x|x.parse::<usize>().ok()).filter(|x|*x>0){Some(x)=>pairs=x,None=>{eprintln!("invalid pair count");return ExitCode::FAILURE;}},"--capsule"=>capsules=true,"--capture"=>match a.next(){Some(x)=>source=Some(PathBuf::from(x)),None=>{eprintln!("missing capture path");return ExitCode::FAILURE;}},_=>{eprintln!("usage: replay_benchmark [--pool] [--single] [--workers N] [--pairs N] [--capsule | --capture PATH]");return ExitCode::FAILURE;}}}
    match run(workers,pairs,capsules,source,schedule,single){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}
}
