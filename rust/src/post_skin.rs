//! Post-skin changes for the verified 924/978 shader output contract.
use crate::{
    instance::PosedInstance,
    native_draw::*,
    runtime::{CompletedFrame, FrameMailbox},
    solver::Vec3,
};
use std::{ffi::c_void, sync::Arc};

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Delta {
    pub position: [f32; 4],
    pub normal: [f32; 4],
    pub tangent: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<Delta>() == 48);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Uncertified,
    Stale,
    Layout,
    Degenerate,
    Invalid,
}
#[derive(Clone, Copy, Default)]
struct Accum {
    before: Vec3,
    after: Vec3,
    first_edge: [u32; 2],
    count: u32,
    opposite_pair: bool,
}
impl Accum {
    fn include(&mut self, edge: [u32; 2], before: Vec3, after: Vec3) {
        if self.count == 0 {
            self.first_edge = edge;
        }
        self.opposite_pair = self.count == 1 && self.first_edge == [edge[1], edge[0]];
        self.count += 1;
        self.before += before;
        self.after += after;
    }

    // Exactly two opposite windings of the same indexed face describe
    // one unoriented plane. Their signed sum is zero (or roundoff). Use
    // the same canonical winding in both poses. Reversing BOTH normals
    // leaves their dot and cross products, hence the rotation, unchanged.
    fn planes(self, i: usize, native: &[Vec3], solved: &[Vec3]) -> (Vec3, Vec3) {
        if !self.opposite_pair {
            return (self.before, self.after);
        }
        let [a, b] = self.first_edge.map(|v| v as usize);
        let area = |x: &[Vec3]| (x[a.min(b)] - x[i]).cross(x[a.max(b)] - x[i]);
        (area(native), area(solved))
    }
}
pub struct Scratch {
    sums: Vec<Accum>,
    changes: Vec<Delta>,
}
pub struct Packet<'a> {
    identity: DrawIdentity,
    certificate: FullMeshContactCertificate,
    frame: Arc<CompletedFrame>,
    changes: &'a [Delta],
}
fn vector(v: Vec3) -> [f32; 4] {
    [v.x, v.y, v.z, 0.]
}
fn unit(v: Vec3) -> Result<Vec3, Error> {
    let l = v.length();
    if !l.is_finite() || l <= 1e-12 {
        return Err(Error::Degenerate);
    }
    Ok(v / l)
}
// Shortest rotation between area sums preserves authored directions.
fn rotate(v: Vec3, axis: Vec3, den: f32) -> Result<[f32; 4], Error> {
    let w = axis.cross(v);
    let d = w + axis.cross(w) / den;
    if !d.finite() {
        return Err(Error::Invalid);
    }
    Ok(vector(d))
}
impl Scratch {
    pub fn new(n: usize) -> Result<Self, Error> {
        if !(1..=250000).contains(&n) {
            return Err(Error::Layout);
        }
        Ok(Self {
            sums: vec![Accum::default(); n],
            changes: vec![Delta::default(); n],
        })
    }
    /// Native basis must be in the same verified world frame as the solver.
    /// The returned borrow prevents scratch reuse until the packet retires.
    pub fn prepare(
        &mut self,
        instance: &PosedInstance,
        draw: DrawIdentity,
        tick: u64,
        normals: &[Vec3],
        tangents: &[Vec3],
    ) -> Result<Packet<'_>, Error> {
        let certificate = instance.certificate().ok_or(Error::Uncertified)?;
        let (owner, frame, native, indices, bindings) = instance.stream_data();
        if owner != draw || frame.tick != tick {
            return Err(Error::Stale);
        }
        let out = &frame.positions;
        let n = out.len();
        if [
            self.sums.len(),
            native.len(),
            normals.len(),
            tangents.len(),
            bindings.len(),
        ]
        .iter()
        .any(|&len| len != n)
        {
            return Err(Error::Layout);
        }
        self.sums.fill(Accum::default());
        for &tri in indices {
            let [a, b, c] = tri.map(|v| v as usize);
            let old = (native[b] - native[a]).cross(native[c] - native[a]);
            let new = (out[b] - out[a]).cross(out[c] - out[a]);
            if old != new && (old.dot(new) <= 0. || !new.finite()) {
                return Err(Error::Degenerate);
            }
            self.sums[a].include([tri[1], tri[2]], old, new);
            self.sums[b].include([tri[2], tri[0]], old, new);
            self.sums[c].include([tri[0], tri[1]], old, new);
        }
        for (i, row) in self.changes.iter_mut().enumerate() {
            let normal = normals[i];
            let tangent = tangents[i];
            if !normal.finite() || !tangent.finite() {
                return Err(Error::Invalid);
            }
            let delta = out[i] - native[i];
            *row = Delta {
                position: vector(delta),
                ..Delta::default()
            };
            if bindings[i].rigid || bindings[i].mobility == 0. {
                if delta != Vec3::ZERO {
                    return Err(Error::Invalid);
                }
                continue;
            }
            let (before, after) = self.sums[i].planes(i, native, out);
            if before == after {
                continue;
            }
            let a = unit(before)?;
            let b = unit(after)?;
            let axis = a.cross(b);
            let den = 1. + a.dot(b);
            if den <= 1e-5 {
                return Err(Error::Degenerate);
            }
            row.normal = rotate(normal, axis, den)?;
            row.tangent = rotate(tangent, axis, den)?;
        }
        Ok(Packet {
            identity: draw,
            certificate,
            frame: Arc::clone(frame),
            changes: &self.changes,
        })
    }
}
/// A complete per-pose list of qualified submissions supplied by the host.
/// Each draw needs its own live pipeline, recording lane and stream ticket.
/// Different cameras may use distinct projection constants. Neither the
/// world-space positions nor the shading basis may change between passes.
#[derive(Clone, Copy)]
pub struct Pass {
    pub draw: DrawIdentity,
    pub proof: NativeBindingProof,
}

impl<'a> Packet<'a> {
    /// Called before any submission. No simulation steps, geometry copies or
    /// heap work per pass. The adapter must also reserve every native stream.
    /// Missing or duplicated draws invalidate the entire list.
    pub fn passes<'p>(
        &'p self,
        required: &'p [DrawIdentity],
        observed: &'p [Pass],
    ) -> Result<impl Iterator<Item = Packet<'a>> + 'p, Error> {
        if required.is_empty()
            || required.len() != observed.len()
            || !required.contains(&self.identity)
        {
            return Err(Error::Uncertified);
        }
        for (i, &d) in required.iter().enumerate() {
            let expected = DrawIdentity {
                context_generation: d.context_generation,
                pipeline: d.pipeline,
                pass_generation: d.pass_generation,
                ..self.identity
            };
            if d != expected
                || !d.valid()
                || required[..i]
                    .iter()
                    .any(|p| p.pass_generation == d.pass_generation)
            {
                return Err(Error::Stale);
            }
            let actual = observed
                .iter()
                .find(|p| p.draw == d)
                .ok_or(Error::Uncertified)?;
            if !actual.proof.verified() {
                return Err(Error::Uncertified);
            }
        }
        Ok(observed.iter().map(move |p| Packet {
            identity: p.draw,
            certificate: self.certificate,
            frame: Arc::clone(&self.frame),
            changes: self.changes,
        }))
    }
}

pub type Upload = unsafe extern "C" fn(*mut c_void, u64, *const f32, usize) -> u64;
pub type Submit = unsafe extern "C" fn(*mut c_void, u64, u64, u32, u32, u32, i32, u32) -> u32;
struct Ticket<'a> {
    packet: &'a Packet<'a>,
    handle: *mut c_void,
    token: u64,
    upload: Upload,
    submit: Submit,
}
impl NativeDrawBackend for Ticket<'_> {
    fn upload_owned_positions(
        &mut self,
        d: DrawIdentity,
        positions: &[Vec3],
    ) -> Option<ResourceIdentity> {
        // Metadata alone must never pair unrelated equal-size streams.
        if d != self.packet.identity || !std::ptr::eq(positions, &*self.packet.frame.positions) {
            return None;
        }
        let stream = unsafe {
            (self.upload)(
                self.handle,
                self.token,
                self.packet.changes.as_ptr().cast(),
                positions.len(),
            )
        };
        (stream != 0).then_some(ResourceIdentity {
            handle: stream,
            generation: self.token,
            device_generation: d.hair.device_generation,
        })
    }
    fn issue_once_restore_original(&mut self, d: DrawIdentity, stream: ResourceIdentity) -> Issue {
        if stream.generation != self.token || d != self.packet.identity {
            return Issue::NotIssued;
        }
        let a = d.args;
        match unsafe {
            (self.submit)(
                self.handle,
                self.token,
                stream.handle,
                a.index_count,
                a.instance_count,
                a.first_index,
                a.vertex_offset,
                a.first_instance,
            )
        } {
            0 => Issue::NotIssued,
            1 => Issue::IssuedAndRestored,
            2 => Issue::IssuedRestoreFailed,
            _ => Issue::UnknownIssuance,
        }
    }
}
impl Packet<'_> {
    pub fn changes(&self) -> &[Delta] {
        self.changes
    }
    /// # Safety
    /// Host supplies its current one-shot ticket and matching v1 callbacks.
    /// Callbacks cannot retain borrowed pointers or unwind. Nonzero submission
    /// must mean that exactly one draw was issued.
    pub unsafe fn issue(
        &self,
        transaction: &mut DrawTransaction,
        observed: DrawIdentity,
        mut proof: NativeBindingProof,
        mailbox: &FrameMailbox,
        tick: u64,
        handle: *mut c_void,
        token: u64,
        upload: Upload,
        submit: Submit,
    ) -> Decision {
        if handle.is_null() || token == 0 || tick != self.frame.tick {
            return Decision::NativeOriginal(Reject::WrongFrameGeneration);
        }
        proof.full_mesh_contact = Some(self.certificate);
        let mut backend = Ticket {
            packet: self,
            handle,
            token,
            upload,
            submit,
        };
        transaction.execute(
            observed,
            self.identity,
            proof,
            mailbox,
            tick,
            0,
            &mut backend,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::fixture::Fixture;
    #[test]
    fn opposite_indexed_pair_transports_the_plane_without_normal_cancellation() {
        let native = [Vec3::ZERO, Vec3::new(1., 0., 0.), Vec3::new(0., 1., 0.)];
        let solved = [native[0], native[1], Vec3::new(0., 1., 1.)];
        let old = Vec3::new(0., 0., 1.);
        let new = Vec3::new(0., -1., 1.);
        let mut sum = Accum::default();
        sum.include([1, 2], old, new);
        sum.include([2, 1], old * (-1.), new * (-1.));
        assert_eq!(sum.before, Vec3::ZERO);
        let (a, b) = sum.planes(0, &native, &solved);
        assert_eq!(a, old);
        assert_eq!(b, new);
        let (u, v) = (unit(a).unwrap(), unit(b).unwrap());
        let d = rotate(u, u.cross(v), 1. + u.dot(v)).unwrap();
        assert!((u + Vec3::new(d[0], d[1], d[2]) - v).length() < 1e-6);
        // A third incident face must restore ordinary area-weighted behavior.
        sum.include([2, 3], new, old);
        assert_eq!(sum.planes(0, &native, &solved), (new, old));
        let mut unrelated = Accum::default();
        unrelated.include([1, 2], old, new);
        unrelated.include([4, 3], old * (-1.), new * (-1.));
        assert!(matches!(
            unit(unrelated.planes(0, &native, &solved).0),
            Err(Error::Degenerate)
        ));
    }
    #[derive(Default)]
    struct Calls {
        n: usize,
        issued: usize,
    }
    unsafe extern "C" fn upload(h: *mut c_void, token: u64, data: *const f32, n: usize) -> u64 {
        if token != 11 || n != 4 || data.is_null() {
            return 0;
        }
        let rows = unsafe { std::slice::from_raw_parts(data, 12 * n) };
        if rows.chunks_exact(4).any(|r| r[3] != 0.) || rows.iter().any(|x| !x.is_finite()) {
            return 0;
        }
        unsafe { (*h.cast::<Calls>()).n += 1 };
        777
    }
    unsafe extern "C" fn submit(
        h: *mut c_void,
        t: u64,
        s: u64,
        c: u32,
        i: u32,
        f: u32,
        b: i32,
        o: u32,
    ) -> u32 {
        if (t, s, c, i, f, b, o) != (11, 777, 6, 1, 0, 0, 0) {
            return 0;
        }
        unsafe { (*h.cast::<Calls>()).issued += 1 };
        1
    }
    #[test]
    fn actual_stream_identity_is_required_even_when_all_metadata_matches() {
        let fixture = Fixture::new();
        let mut a = fixture.instance();
        let mut b = fixture.instance();
        let mut scratch = Scratch::new(4).unwrap();
        let x = [Vec3::new(1., 0., 0.); 4];
        let y = [Vec3::new(0., 0., 1.); 4];
        let input = fixture.input();
        let d = input.draw;
        let proof = input.proof;
        assert!(matches!(
            scratch.prepare(&a, d, 2, &x, &y),
            Err(Error::Uncertified)
        ));
        a.step(input).unwrap();
        b.step(input).unwrap();
        let valid = FrameMailbox::new(d.hair);
        let wrong = FrameMailbox::new(d.hair);
        a.publish_worker(&valid);
        b.publish_worker(&wrong);
        let mut stale = d;
        stale.pass_generation += 1;
        assert!(matches!(
            scratch.prepare(&a, stale, 2, &x, &y),
            Err(Error::Stale)
        ));
        let mut bad = x;
        bad[3].x = f32::NAN;
        assert!(matches!(
            scratch.prepare(&a, d, 2, &bad, &y),
            Err(Error::Invalid)
        ));
        let packet = scratch.prepare(&a, d, 2, &x, &y).unwrap();
        assert_eq!(packet.changes()[0], Delta::default());
        assert!(packet.changes().iter().any(|v| v.position[0] > 0.));
        assert!(packet.changes().iter().any(|v| v.normal != [0.; 4]));
        for v in packet.changes() {
            let shifted = |p: Vec3, r: [f32; 4]| p + Vec3::new(r[0], r[1], r[2]);
            let normal = shifted(x[0], v.normal);
            let tangent = shifted(y[0], v.tangent);
            assert!((normal.length() - 1.).abs() < 1e-5 && (tangent.length() - 1.).abs() < 1e-5);
            assert!(normal.dot(tangent).abs() < 1e-5);
        }
        let depth = DrawIdentity {
            pass_generation: 42,
            context_generation: 12,
            pipeline: ResourceIdentity {
                handle: 333,
                ..d.pipeline
            },
            ..d
        };
        let required = [d, depth];
        let actual = [Pass { draw: depth, proof }, Pass { draw: d, proof }];
        assert!(packet.passes(&required, &actual[..1]).is_err());
        assert!(packet.passes(&[d, d], &actual).is_err());
        let mut bad = actual;
        bad[0].proof.all_required_passes = false;
        assert!(packet.passes(&required, &bad).is_err());
        bad = actual;
        bad[0].draw.hair.sim += 1;
        assert!(packet.passes(&[d, bad[0].draw], &bad).is_err());
        bad = actual;
        bad[0].draw.original_index.generation += 1;
        assert!(packet.passes(&[d, bad[0].draw], &bad).is_err());
        let passes: Vec<_> = packet.passes(&required, &actual).unwrap().collect();
        assert_eq!(passes.len(), 2);
        assert_eq!(passes[0].identity, depth);
        assert!(std::ptr::eq(passes[0].changes(), passes[1].changes()));
        assert!(Arc::ptr_eq(&passes[0].frame, &passes[1].frame));
        let mut tx = DrawTransaction::default();
        let mut calls = Calls::default();
        let h = std::ptr::from_mut(&mut calls).cast();
        let mut run = |m: &FrameMailbox, obs, tick| unsafe {
            packet.issue(&mut tx, obs, proof, m, tick, h, 11, upload, submit)
        };
        assert!(!run(&wrong, d, 2).suppress_original());
        assert!(!run(&valid, stale, 2).suppress_original());
        assert!(!run(&valid, d, 3).suppress_original());
        assert_eq!(run(&valid, d, 2), Decision::Handled);
        assert_eq!((calls.n, calls.issued), (1, 1));
    }
}
