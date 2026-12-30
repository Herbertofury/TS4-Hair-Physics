//! Offline, fixed-input replay and bounded persistent workers for independent guides.
//! This is not a game hook or a claim of captured TS4 poses. Coupled hair/hair
//! constraints must use a different qualified scheduler, not partition this lane.
use crate::{capsule::{self,Capsule,CapsuleScratch,ProjectionConfig,ProjectionStatus},
    runtime::HairIdentity,solver::{self,Config,Guide,Sphere,Vec3}};
use std::{sync::{Arc,mpsc::{self,Receiver,SyncSender,TryRecvError}},thread::{self,JoinHandle}};

pub mod posed;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReplaySource { Synthetic, ExternalCapture([u8;32]) }
#[derive(Debug,Clone)]
pub struct GuideSpec { pub identity:HairIdentity, pub guide_ordinal:u32, pub rest:Vec<Vec3> }
#[derive(Debug,Clone,Copy,PartialEq)]
pub struct GuideInput { pub root:Vec3, pub inertial_accel:Vec3, pub collider_set:usize }
#[derive(Debug,Clone,Default)]
pub struct ColliderSet { pub spheres:Box<[Sphere]>, pub capsules:Box<[Capsule]> }
/// Inputs are actual fixed-step poses in a caller-qualified common coordinate
/// space, not animation names. Retain every admitted step without resampling.
#[derive(Debug,Clone)]
pub struct ReplayFrame {
    pub tick:u64, pub inputs:Box<[GuideInput]>, pub collider_sets:Box<[ColliderSet]>,
    pub config:Config, pub projection:ProjectionConfig,
}
#[derive(Debug,Clone)]
pub struct ReplayClip {
    pub source:ReplaySource, pub specs:Box<[GuideSpec]>, pub frames:Box<[Arc<ReplayFrame>]>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReplayError { EmptyScene, DuplicateIdentity, InvalidRest, InvalidFrame, WrongTick, Busy, WorkerUnavailable, WorkerPanicked }
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct StepReport {
    pub attempted:usize, pub accepted:usize, pub first_rejected:Option<usize>,
    pub projection_calls:u64, pub projection_samples:u64, pub projected:u64,
    pub projection_fallback:u64,
}
impl StepReport {
    fn merge(&mut self,other:Self) {
        self.attempted+=other.attempted; self.accepted+=other.accepted;
        self.first_rejected=match (self.first_rejected,other.first_rejected) {
            (Some(a),Some(b))=>Some(a.min(b)),(a,None)=>a,(None,b)=>b,
        };
        self.projection_calls+=other.projection_calls;self.projection_samples+=other.projection_samples;
        self.projected+=other.projected;self.projection_fallback+=other.projection_fallback;
    }
    pub fn all_accepted(self)->bool {self.attempted!=0 && self.attempted==self.accepted}
}
#[derive(Debug,Clone)]
pub struct GuideState { pub identity:HairIdentity, pub guide_ordinal:u32, pub positions:Vec<Vec3>, pub previous:Vec<Vec3> }
// Replay equality is byte-exact for floats, including signed zero. Comparing
// Vec3 normally would silently accept sign changes in the output trajectory.
impl PartialEq for GuideState {
    fn eq(&self, other: &Self) -> bool {
        fn same(a: &[Vec3], b: &[Vec3]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| {
                x.x.to_bits() == y.x.to_bits() &&
                x.y.to_bits() == y.y.to_bits() &&
                x.z.to_bits() == y.z.to_bits()
            })
        }
        self.identity == other.identity && self.guide_ordinal == other.guide_ordinal &&
            same(&self.positions, &other.positions) && same(&self.previous, &other.previous)
    }
}
impl Eq for GuideState {}
struct GuideWork { identity:HairIdentity, ordinal:u32, guide:Guide, scratch:CapsuleScratch }
fn make_guides(specs:&[GuideSpec])->Result<Vec<GuideWork>,ReplayError>{
    if specs.is_empty(){return Err(ReplayError::EmptyScene);}
    let mut identities=std::collections::HashSet::with_capacity(specs.len());
    let mut out=Vec::with_capacity(specs.len());
    for s in specs {
        if !identities.insert((s.identity,s.guide_ordinal)){return Err(ReplayError::DuplicateIdentity);}
        let mut guide=Guide::default();
        if !solver::initialize(&mut guide,s.rest.clone()){return Err(ReplayError::InvalidRest);}
        out.push(GuideWork{identity:s.identity,ordinal:s.guide_ordinal,guide,scratch:CapsuleScratch::new(s.rest.len())});
    }
    Ok(out)
}
fn frame_valid(frame:&ReplayFrame,count:usize,expected_tick:u64)->Result<(),ReplayError>{
    if frame.tick!=expected_tick || expected_tick==u64::MAX{return Err(ReplayError::WrongTick);}
    // No hidden work truncation. Invalid individual physics values still reach
    // the incumbent transactional solver and are reported as exact rejections.
    if frame.inputs.len()!=count || frame.inputs.iter().any(|i|i.collider_set>=frame.collider_sets.len()){
        return Err(ReplayError::InvalidFrame);
    }
    Ok(())
}
impl ReplayClip {
    pub fn validate(&self)->Result<(),ReplayError>{
        if self.specs.is_empty(){return Err(ReplayError::EmptyScene);}
        let mut identities=std::collections::HashSet::with_capacity(self.specs.len());
        // Validate one guide at a time rather than retain a second complete
        // solver scene just to inspect a recorded clip.
        for spec in &self.specs {
            if !identities.insert((spec.identity,spec.guide_ordinal)){return Err(ReplayError::DuplicateIdentity);}
            if !solver::initialize(&mut Guide::default(),spec.rest.clone()){return Err(ReplayError::InvalidRest);}
        }
        let dt=self.frames.first().ok_or(ReplayError::InvalidFrame)?.config.dt.to_bits();
        for (i,frame) in self.frames.iter().enumerate(){
            frame_valid(frame,self.specs.len(),i as u64)?;
            if frame.config.dt.to_bits()!=dt{return Err(ReplayError::InvalidFrame);}
        }
        Ok(())
    }
}
fn step_range(guides:&mut[GuideWork],start:usize,frame:&ReplayFrame)->StepReport{
    let mut report=StepReport::default();
    for (offset,work) in guides.iter_mut().enumerate(){
        let index=start+offset;let input=frame.inputs[index];let colliders=&frame.collider_sets[input.collider_set];
        let accepted=if colliders.capsules.is_empty(){
            solver::step(&mut work.guide,input.root,input.inertial_accel,&colliders.spheres,&frame.config)
        }else{
            let scratch=&mut work.scratch;
            solver::step_with_projection(&mut work.guide,input.root,input.inertial_accel,&colliders.spheres,&frame.config,|previous,candidate|{
                let p=capsule::project_guide(previous,candidate,&colliders.capsules,&frame.projection,scratch);
                report.projection_calls+=1;report.projection_samples+=u64::from(p.samples);
                report.projected+=(p.status==ProjectionStatus::Projected) as u64;
                report.projection_fallback+=(!p.accepted()) as u64;p.accepted()
            })
        };
        report.attempted+=1;
        if accepted {report.accepted+=1;} else if report.first_rejected.is_none(){report.first_rejected=Some(index);}
    }
    report
}
fn snapshot(guides:&[GuideWork])->Vec<GuideState>{guides.iter().map(|w|GuideState{
    identity:w.identity,guide_ordinal:w.ordinal,positions:w.guide.position.clone(),previous:w.guide.previous.clone()}).collect()}
/// Equal-work incumbent: exact same per-guide routine and input order as parallel.
pub struct SequentialReplay { guides:Vec<GuideWork>,tick:u64 }
impl SequentialReplay {
    pub fn new(specs:&[GuideSpec])->Result<Self,ReplayError>{Ok(Self{guides:make_guides(specs)?,tick:0})}
    pub fn step(&mut self,frame:&ReplayFrame)->Result<StepReport,ReplayError>{
        frame_valid(frame,self.guides.len(),self.tick)?;
        let report=step_range(&mut self.guides,0,frame);self.tick+=1;Ok(report)
    }
    pub fn states(&self)->Vec<GuideState>{snapshot(&self.guides)}
}

enum Command { Step(Arc<ReplayFrame>), Snapshot, Stop }
enum Reply { Step(StepReport), Snapshot(Vec<GuideState>) }
struct Lane { sender:SyncSender<Command>,receiver:Receiver<Reply>,thread:Option<JoinHandle<()>> }
impl Drop for Lane {
    fn drop(&mut self){let _=self.sender.send(Command::Stop);if let Some(thread)=self.thread.take(){let _=thread.join();}}
}
/// Persistent, event-driven workers; one admitted frame at a time. No worker is
/// created per update. Every guide owns its solver and scratch, and shared posed
/// collider sets are immutable for the whole tick. Never use this batch for
/// coupled guide-guide/contact constraints until their partition is qualified.
/// The render thread must never construct/drop/wait/snapshot this object.
pub struct ParallelReplay {
    local:Vec<GuideWork>,
    lanes:Vec<Lane>,count:usize,tick:u64,pending:Vec<Option<StepReport>>,active:bool,broken:bool,
}
impl ParallelReplay {
    pub fn new(specs:&[GuideSpec],workers:usize)->Result<Self,ReplayError>{
        Self::with_policy(specs,workers,false)
    }
    /// Simulation worker only. Overlap worker wakeup with useful local work.
    /// Never call submit on this instance from a game or render thread.
    /// Use new for a fully asynchronous submit.
    pub fn for_worker(specs:&[GuideSpec],workers:usize)->Result<Self,ReplayError>{
        Self::with_policy(specs,workers,true)
    }
    fn with_policy(specs:&[GuideSpec],workers:usize,adaptive:bool)->Result<Self,ReplayError>{
        let count=specs.len();
        let mut guides=make_guides(specs)?.into_iter();
        // Explicit bounded allocation; this is not a guide or actor work cap.
        let available=thread::available_parallelism().map(|n|n.get()).unwrap_or(1);
        let capacity=workers.max(1).min(count).min(available);
        // Only the partition changes for a small single-actor roster.
        // Give the helper one fewer guide to cover its wakeup latency.
        let small=adaptive && count<=16 &&
            specs.iter().all(|s|s.identity.sim==specs[0].identity.sim && s.rest.len()<=8);
        let worker_count=if small {usize::from(capacity>1 && count>=4)} else {capacity};
        let remote=if small {(count-1)/2} else {count};
        let mut lanes=Vec::with_capacity(worker_count);let mut start=0;
        for lane in 0..worker_count {
            let n=remote/worker_count+(lane<remote%worker_count) as usize;
            let mut owned=guides.by_ref().take(n).collect::<Vec<_>>();let begin=start;start+=n;
            let (tx,rx)=mpsc::sync_channel(1);let (out,reply)=mpsc::sync_channel(1);
            let worker=thread::Builder::new().name(format!("hair-replay-{lane}")).spawn(move||{
                while let Ok(command)=rx.recv(){match command {
                    Command::Step(frame)=>{if out.send(Reply::Step(step_range(&mut owned,begin,&frame))).is_err(){break;}},
                    Command::Snapshot=>{if out.send(Reply::Snapshot(snapshot(&owned))).is_err(){break;}},
                    Command::Stop=>break,
                }}
            }).map_err(|_|ReplayError::WorkerUnavailable)?;
            lanes.push(Lane{sender:tx,receiver:reply,thread:Some(worker)});
        }
        let local=guides.collect::<Vec<_>>();
        let slots=worker_count+usize::from(!local.is_empty());
        Ok(Self{local,lanes,count,tick:0,pending:vec![None;slots],active:false,broken:false})
    }
    pub fn workers(&self)->usize{self.pending.len()}
    /// Backpressure is returned explicitly; caller retains the Arc and must not
    /// discard a fixed step. No drop/replacement of an in-flight input.
    pub fn submit(&mut self,frame:&Arc<ReplayFrame>)->Result<(),ReplayError>{
        if self.broken{return Err(ReplayError::WorkerUnavailable);}
        if self.active{return Err(ReplayError::Busy);}
        frame_valid(frame,self.count,self.tick)?;
        self.pending.fill(None);self.active=true;
        for lane in &self.lanes {
            if lane.sender.try_send(Command::Step(Arc::clone(frame))).is_err(){self.broken=true;return Err(ReplayError::WorkerUnavailable);}
        }
        if !self.local.is_empty() {
            let start=self.count-self.local.len();
            self.pending[self.lanes.len()]=Some(step_range(&mut self.local,start,frame));
        }
        Ok(())
    }
    fn collect(&mut self,wait:bool)->Result<Option<StepReport>,ReplayError>{
        if self.broken{return Err(ReplayError::WorkerUnavailable);}
        if !self.active{return Ok(None);}
        for (i,lane) in self.lanes.iter().enumerate(){
            if self.pending[i].is_some(){continue;}
            let reply=if wait {lane.receiver.recv().map_err(|_|TryRecvError::Disconnected)} else {lane.receiver.try_recv()};
            match reply {
                Ok(Reply::Step(report))=>self.pending[i]=Some(report),
                Err(TryRecvError::Empty)=>continue,
                _=>{self.broken=true;return Err(ReplayError::WorkerPanicked);}
            }
        }
        if self.pending.iter().any(Option::is_none){return Ok(None);}
        let mut report=StepReport::default();for row in &self.pending{report.merge(row.unwrap());}
        self.active=false;self.tick+=1;Ok(Some(report))
    }
    /// Nonblocking completion query; the scheduler decides when to retry.
    pub fn try_complete(&mut self)->Result<Option<StepReport>,ReplayError>{self.collect(false)}
    /// Worker/offline owner only. Never wait on the render thread.
    pub fn wait_complete(&mut self)->Result<Option<StepReport>,ReplayError>{self.collect(true)}
    pub fn states_worker(&mut self)->Result<Vec<GuideState>,ReplayError>{
        if self.broken{return Err(ReplayError::WorkerUnavailable);}
        if self.active{return Err(ReplayError::Busy);}
        for lane in &self.lanes {if lane.sender.send(Command::Snapshot).is_err(){self.broken=true;return Err(ReplayError::WorkerUnavailable);}}
        let mut all=Vec::with_capacity(self.count);
        for lane in &self.lanes {match lane.receiver.recv(){Ok(Reply::Snapshot(mut states))=>all.append(&mut states),_=>{self.broken=true;return Err(ReplayError::WorkerPanicked);}}}
        if !self.local.is_empty(){all.extend(snapshot(&self.local));}
        Ok(all)
    }
}


/// Portable little-endian replay fixture. Bit-exact f32 fields, complete fixed
/// step sequence, guide/Sim/mesh generations and both collider endpoint poses.
/// No engine resource is modified. A capture's external digest is provenance,
/// not proof that the game provider supplied valid world-space poses.
pub mod io {
    use super::*;
    use std::io::{self,Read,Write};
    const MAGIC:[u8;8]=*b"HPREPL01";
    #[derive(Debug)]
    pub enum ReadError { Io(io::Error), Unsupported, Budget, Invalid(ReplayError), Malformed }
    impl From<io::Error> for ReadError {fn from(e:io::Error)->Self{Self::Io(e)}}
    impl From<ReplayError> for ReadError {fn from(e:ReplayError)->Self{Self::Invalid(e)}}
    /// Caller-provided ingestion limits protect untrusted captures. A limit
    /// violation rejects the whole capture; it never truncates accepted work.
    #[derive(Debug,Clone,Copy)]
    pub struct Limits { pub max_bytes:u64,pub max_guides:usize,pub max_nodes_per_guide:usize,pub max_frames:usize,
        pub max_collider_sets:usize,pub max_colliders_per_set:usize }
    impl Default for Limits {fn default()->Self{Self{max_bytes:512*1024*1024,max_guides:100_000,max_nodes_per_guide:4096,max_frames:1_000_000,max_collider_sets:100_000,max_colliders_per_set:4096}}}
    fn u32w(w:&mut impl Write,v:u32)->Result<(),ReadError>{w.write_all(&v.to_le_bytes())?;Ok(())}
    fn u64w(w:&mut impl Write,v:u64)->Result<(),ReadError>{w.write_all(&v.to_le_bytes())?;Ok(())}
    fn countw(w:&mut impl Write,n:usize)->Result<(),ReadError>{u32w(w,u32::try_from(n).map_err(|_|ReadError::Budget)?)}
    fn f32w(w:&mut impl Write,v:f32)->Result<(),ReadError>{u32w(w,v.to_bits())}
    fn vecw(w:&mut impl Write,v:Vec3)->Result<(),ReadError>{f32w(w,v.x)?;f32w(w,v.y)?;f32w(w,v.z)}
    pub fn write_clip(w:&mut impl Write,clip:&ReplayClip)->Result<(),ReadError>{
        clip.validate()?;
        if clip.source==ReplaySource::ExternalCapture([0;32]){return Err(ReadError::Malformed);}
        w.write_all(&MAGIC)?;
        match clip.source {ReplaySource::Synthetic=>w.write_all(&[0])?,ReplaySource::ExternalCapture(id)=>{w.write_all(&[1])?;w.write_all(&id)?;}}
        countw(w,clip.specs.len())?;countw(w,clip.frames.len())?;
        for spec in &clip.specs {let k=spec.identity;
            for v in [k.sim,k.mesh,k.rig,k.material,k.outfit,k.occult_form,k.lot_generation,k.device_generation,k.instance_generation]{u64w(w,v)?;}
            w.write_all(&[k.lod])?;u32w(w,spec.guide_ordinal)?;countw(w,spec.rest.len())?;
            for &v in &spec.rest{vecw(w,v)?;}
        }
        for frame in &clip.frames {
            u64w(w,frame.tick)?;let c=frame.config;for v in [c.dt,c.damping,c.gravity,c.stretch_compliance,c.bend_compliance]{f32w(w,v)?;}u32w(w,c.iterations)?;
            let p=frame.projection;for v in [p.margin,p.tolerance,p.max_correction]{f32w(w,v)?;}for v in [p.iterations,p.max_subdivision,p.max_samples]{u32w(w,v)?;}
            countw(w,frame.collider_sets.len())?;
            for set in &frame.collider_sets {
                countw(w,set.spheres.len())?;countw(w,set.capsules.len())?;
                for s in &set.spheres{vecw(w,s.center)?;f32w(w,s.radius)?;}
                for c in &set.capsules{for v in [c.previous_a,c.previous_b,c.current_a,c.current_b]{vecw(w,v)?;}f32w(w,c.radius)?;}
            }
            // Input count is fixed by guide roster and serialized in exact order.
            for v in &frame.inputs{vecw(w,v.root)?;vecw(w,v.inertial_accel)?;countw(w,v.collider_set)?;}
        }
        Ok(())
    }
    struct Reader<R>{inner:R,left:u64}
    impl<R:Read> Reader<R>{
        fn exact<const N:usize>(&mut self)->Result<[u8;N],ReadError>{if self.left<N as u64{return Err(ReadError::Budget);}let mut out=[0;N];self.inner.read_exact(&mut out)?;self.left-=N as u64;Ok(out)}
        fn u32(&mut self)->Result<u32,ReadError>{Ok(u32::from_le_bytes(self.exact()?))}
        fn u64(&mut self)->Result<u64,ReadError>{Ok(u64::from_le_bytes(self.exact()?))}
        fn count(&mut self,max:usize)->Result<usize,ReadError>{let n=self.u32()? as usize;if n>max{return Err(ReadError::Budget);}Ok(n)}
        fn f32(&mut self)->Result<f32,ReadError>{Ok(f32::from_bits(self.u32()?))}
        fn vec(&mut self)->Result<Vec3,ReadError>{Ok(Vec3::new(self.f32()?,self.f32()?,self.f32()?))}
        fn require_bytes(&self,n:usize,each:u64)->Result<(),ReadError>{if (n as u64).checked_mul(each).filter(|b|*b<=self.left).is_none(){Err(ReadError::Budget)}else{Ok(())}}
    }
    pub fn read_clip(r:impl Read,limits:Limits)->Result<ReplayClip,ReadError>{
        let mut r=Reader{inner:r,left:limits.max_bytes};if r.exact::<8>()?!=MAGIC{return Err(ReadError::Unsupported);}
        let source=match r.exact::<1>()?[0]{0=>ReplaySource::Synthetic,1=>{let id=r.exact::<32>()?;if id==[0;32]{return Err(ReadError::Malformed);}ReplaySource::ExternalCapture(id)},_=>return Err(ReadError::Unsupported)};
        let guides=r.count(limits.max_guides)?;let frames=r.count(limits.max_frames)?;
        if guides==0||frames==0{return Err(ReadError::Malformed);}
        // Lower bound per guide/step record before any allocation; all nested
        // arrays additionally check their own count and remaining byte budget.
        r.require_bytes(guides,81)?;let mut specs=Vec::new();specs.try_reserve_exact(guides).map_err(|_|ReadError::Budget)?;
        for _ in 0..guides{
            let identity=HairIdentity{sim:r.u64()?,mesh:r.u64()?,rig:r.u64()?,material:r.u64()?,outfit:r.u64()?,occult_form:r.u64()?,lot_generation:r.u64()?,device_generation:r.u64()?,instance_generation:r.u64()?,lod:r.exact::<1>()?[0]};
            let guide_ordinal=r.u32()?;let n=r.count(limits.max_nodes_per_guide)?;r.require_bytes(n,12)?;
            let mut rest=Vec::new();rest.try_reserve_exact(n).map_err(|_|ReadError::Budget)?;for _ in 0..n{rest.push(r.vec()?);}
            specs.push(GuideSpec{identity,guide_ordinal,rest});
        }
        r.require_bytes(frames,60u64.checked_add((guides as u64).checked_mul(28).ok_or(ReadError::Budget)?).ok_or(ReadError::Budget)?)?;
        let mut recorded=Vec::new();recorded.try_reserve_exact(frames).map_err(|_|ReadError::Budget)?;
        for _ in 0..frames {
            let tick=r.u64()?;
            let config=Config{dt:r.f32()?,damping:r.f32()?,gravity:r.f32()?,stretch_compliance:r.f32()?,bend_compliance:r.f32()?,iterations:r.u32()?};
            let projection=ProjectionConfig{margin:r.f32()?,tolerance:r.f32()?,max_correction:r.f32()?,iterations:r.u32()?,max_subdivision:r.u32()?,max_samples:r.u32()?};
            let sets=r.count(limits.max_collider_sets)?;r.require_bytes(sets,8)?;let mut collider_sets=Vec::new();collider_sets.try_reserve_exact(sets).map_err(|_|ReadError::Budget)?;
            for _ in 0..sets {
                let ns=r.count(limits.max_colliders_per_set)?;let nc=r.count(limits.max_colliders_per_set)?;
                r.require_bytes(ns,16)?;let mut spheres=Vec::new();spheres.try_reserve_exact(ns).map_err(|_|ReadError::Budget)?;
                for _ in 0..ns{spheres.push(Sphere{center:r.vec()?,radius:r.f32()?});}
                r.require_bytes(nc,52)?;let mut capsules=Vec::new();capsules.try_reserve_exact(nc).map_err(|_|ReadError::Budget)?;
                for _ in 0..nc{capsules.push(Capsule{previous_a:r.vec()?,previous_b:r.vec()?,current_a:r.vec()?,current_b:r.vec()?,radius:r.f32()?});}
                collider_sets.push(ColliderSet{spheres:spheres.into_boxed_slice(),capsules:capsules.into_boxed_slice()});
            }
            r.require_bytes(guides,28)?;let mut inputs=Vec::new();inputs.try_reserve_exact(guides).map_err(|_|ReadError::Budget)?;
            for _ in 0..guides{inputs.push(GuideInput{root:r.vec()?,inertial_accel:r.vec()?,collider_set:r.count(limits.max_collider_sets)?});}
            recorded.push(Arc::new(ReplayFrame{tick,inputs:inputs.into_boxed_slice(),collider_sets:collider_sets.into_boxed_slice(),config,projection}));
        }
        // Trailing data means schema/record extent differs. Reading one extra
        // byte here is a refusal check, not an out-of-budget accepted payload.
        if r.inner.read(&mut [0;1])?!=0{return Err(ReadError::Malformed);}
        let clip=ReplayClip{source,specs:specs.into_boxed_slice(),frames:recorded.into_boxed_slice()};clip.validate()?;Ok(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(sim:u64)->HairIdentity{HairIdentity{sim,mesh:1,rig:2,material:3,outfit:4,occult_form:5,lot_generation:6,device_generation:7,instance_generation:8,lod:0}}
    fn specs()->Vec<GuideSpec>{(0..7).map(|i|GuideSpec{identity:key(i as u64),guide_ordinal:0,
        rest:vec![Vec3::new(i as f32,0.,0.),Vec3::new(i as f32,0.,-0.1),Vec3::new(i as f32,0.,-0.2)]}).collect()}
    fn frame(i:u64,n:usize,collider_x:f32)->Arc<ReplayFrame>{Arc::new(ReplayFrame{tick:i,
        inputs:(0..n).map(|k|GuideInput{root:Vec3::new(k as f32,0.,0.),inertial_accel:Vec3::new((i as f32*0.07).sin(),0.,0.),collider_set:0}).collect(),
        collider_sets:vec![ColliderSet{spheres:vec![Sphere{center:Vec3::new(collider_x,0.,-0.20),radius:0.025}].into_boxed_slice(),capsules:Box::new([])}].into_boxed_slice(),
        config:Config::default(),projection:ProjectionConfig::default()})}
    #[test]
    fn signed_zero_changes_in_trajectory_are_detected() {
        let state=SequentialReplay::new(&specs()).unwrap().states();
        let mut altered=state.clone();
        altered[0].previous[0].y=-0.0;
        assert_ne!(state,altered);
        altered[0].previous[0].y=0.0;
        altered[0].positions[0].y=-0.0;
        assert_ne!(state,altered);
    }
    #[test]
    fn single_actor_owner_participation_preserves_work_and_order() {
        for (count, nodes, workers) in [(1,3,4),(5,4,4),(16,8,1),(16,8,4),(17,8,4),(16,9,4)] {
            let specs=(0..count).map(|i|GuideSpec{
                identity:key(5), guide_ordinal:i as u32,
                rest:(0..nodes).map(|n|Vec3::new(i as f32,0.,-0.1*n as f32)).collect()
            }).collect::<Vec<_>>();
            let mut scheduled=ParallelReplay::for_worker(&specs,workers).unwrap();
            let mut reference=SequentialReplay::new(&specs).unwrap();
            assert_eq!(!scheduled.local.is_empty(),count<=16 && nodes<=8);
            assert_eq!(scheduled.states_worker().unwrap(),reference.states());
            assert_eq!(scheduled.submit(&frame(0,count-1,9.)),Err(ReplayError::InvalidFrame));
            for tick in 0..20 {
                let mut input=frame(tick,count,0.04);
                if tick==5 { Arc::make_mut(&mut input).inputs[count-1].root.x=f32::NAN; }
                let expected=reference.step(&input).unwrap();
                scheduled.submit(&input).unwrap();
                assert_eq!(scheduled.submit(&input),Err(ReplayError::Busy));
                assert_eq!(scheduled.states_worker(),Err(ReplayError::Busy));
                let report=scheduled.try_complete().unwrap().or_else(||scheduled.wait_complete().unwrap());
                assert_eq!(report,Some(expected));
                assert_eq!(scheduled.try_complete().unwrap(),None);
                assert_eq!(scheduled.states_worker().unwrap(),reference.states());
            }
        }
        assert!(matches!(ParallelReplay::for_worker(&[],4),Err(ReplayError::EmptyScene)));
        assert!(ParallelReplay::for_worker(&specs(),4).unwrap().local.is_empty());
    }
    #[test]
    fn portable_capture_roundtrip_preserves_actual_inputs_and_replay_state(){
        let specs=specs();let mut frames=(0..6).map(|i|frame(i,specs.len(),20.)).collect::<Vec<_>>();
        let mut f=(*frames[2]).clone();f.inputs[0].root.y=-0.0;f.collider_sets[0].capsules=vec![Capsule{previous_a:Vec3::new(20.,0.,0.),previous_b:Vec3::new(20.,0.,-1.),current_a:Vec3::new(19.9,0.,0.),current_b:Vec3::new(19.9,0.,-1.),radius:0.02}].into_boxed_slice();frames[2]=Arc::new(f);
        let original=ReplayClip{source:ReplaySource::ExternalCapture([7;32]),specs:specs.into_boxed_slice(),frames:frames.into_boxed_slice()};
        let mut data=Vec::new();io::write_clip(&mut data,&original).unwrap();
        let decoded=io::read_clip(data.as_slice(),io::Limits::default()).unwrap();assert_eq!(decoded.source,original.source);
        assert_eq!(decoded.frames[2].inputs[0].root.y.to_bits(),(-0.0_f32).to_bits());
        let mut encoded=Vec::new();io::write_clip(&mut encoded,&decoded).unwrap();assert_eq!(encoded,data);
        let mut a=SequentialReplay::new(&original.specs).unwrap();let mut b=ParallelReplay::new(&decoded.specs,3).unwrap();
        for (x,y) in original.frames.iter().zip(decoded.frames.iter()){let expected=a.step(x).unwrap();b.submit(y).unwrap();assert_eq!(b.wait_complete().unwrap().unwrap(),expected);assert_eq!(b.states_worker().unwrap(),a.states());}
        let mut trailing=data.clone();trailing.push(0);assert!(matches!(io::read_clip(trailing.as_slice(),io::Limits::default()),Err(io::ReadError::Malformed)));
        assert!(io::read_clip(&data[..data.len()-1],io::Limits::default()).is_err());
        assert!(matches!(io::read_clip(data.as_slice(),io::Limits{max_guides:1,..io::Limits::default()}),Err(io::ReadError::Budget)));
        assert!(matches!(io::read_clip(data.as_slice(),io::Limits{max_bytes:20,..io::Limits::default()}),Err(io::ReadError::Budget)));
    }
    #[test]
    fn equal_ordered_state_and_reports_every_frame_with_backpressure_and_context(){
        let specs=specs();let mut serial=SequentialReplay::new(&specs).unwrap();let mut parallel=ParallelReplay::new(&specs,3).unwrap();
        for tick in 0..40 {
            let f=frame(tick,specs.len(),0.04);let expected=serial.step(&f).unwrap();
            parallel.submit(&f).unwrap();assert_eq!(parallel.submit(&f),Err(ReplayError::Busy));
            let actual=parallel.wait_complete().unwrap().unwrap();assert_eq!(actual,expected);
            assert_eq!(parallel.states_worker().unwrap(),serial.states());
        }
        assert_eq!(parallel.submit(&frame(41,specs.len(),0.04)),Err(ReplayError::WrongTick));
        assert_eq!(parallel.submit(&frame(40,specs.len()-1,0.04)),Err(ReplayError::InvalidFrame));
        let valid=frame(40,specs.len(),0.04);parallel.submit(&valid).unwrap();assert_eq!(parallel.wait_complete().unwrap().unwrap(),serial.step(&valid).unwrap());
    }
    #[test]
    fn actual_solver_uses_arbitrary_contact_position_not_animation_name(){
        let specs=specs();let mut a=SequentialReplay::new(&specs).unwrap();let mut b=ParallelReplay::new(&specs,2).unwrap();
        for tick in 0..40 {let f=frame(tick,specs.len(),0.0);let g=frame(tick,specs.len(),20.0);a.step(&f).unwrap();b.submit(&g).unwrap();b.wait_complete().unwrap();}
        assert_ne!(a.states(),b.states_worker().unwrap());
    }
    #[test]
    fn invalid_guide_rejection_is_reported_without_dropping_other_guide_work(){
        let specs=specs();let mut a=SequentialReplay::new(&specs).unwrap();let mut b=ParallelReplay::new(&specs,3).unwrap();
        let mut f=(*frame(0,specs.len(),20.0)).clone();f.inputs[3].root.x=f32::NAN;let f=Arc::new(f);
        let report=a.step(&f).unwrap();b.submit(&f).unwrap();let other=b.wait_complete().unwrap().unwrap();
        assert_eq!(other,report);assert_eq!(report.first_rejected,Some(3));assert_eq!(report.attempted,specs.len());assert_eq!(report.accepted,specs.len()-1);assert_eq!(a.states(),b.states_worker().unwrap());
    }
}
