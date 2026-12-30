//! Historical, worker-only submission diagnostics. No render tokens or output
//! stream. The source-authenticated renderer follows skin::Scratch separately.
use crate::skin::{summarize_submission, Error, Historical, STRIDE};
use std::{mem::size_of, panic::catch_unwind, slice};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Capture {
    pub stage: u32,
    pub vertex_count: u32,
    pub vb0: *const u8,
    pub vb1: *const u8,
    pub cb0: *const u8,
    pub cb1: *const u8,
    pub cb4: *const u8,
    pub vb0_bytes: usize,
    pub vb1_bytes: usize,
    pub cb0_bytes: usize,
    pub cb1_bytes: usize,
    pub cb4_bytes: usize,
    pub shader_sha256: *const u8,
    pub shader_bytes: usize,
    pub layout_verified: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub stage: u32,
    pub vertex_count: u32,
    pub used_palette: u64,
    pub digest: u64,
    pub minimum: [f32; 3],
    pub maximum: [f32; 3],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Capture>() == 112 && size_of::<Stats>() == 48);

fn address<T>(p: *const T, bytes: usize) -> Result<(usize, usize), u32> {
    if p.is_null() || !p.is_aligned() || bytes == 0 || bytes > isize::MAX as usize {
        return Err(1);
    }
    Ok((p as usize, (p as usize).checked_add(bytes).ok_or(1u32)?))
}

fn code(e: Error) -> u32 {
    match e {
        Error::Layout => 2,
        Error::Stage => 3,
        Error::Extent => 4,
        Error::Constants => 5,
        Error::Palette => 6,
        Error::Weights => 7,
        Error::Basis => 8,
        Error::Position => 9,
    }
}

fn decode_hex(src: &[u8]) -> Result<[u8; 32], u32> {
    fn digit(x: u8) -> Result<u8, u32> {
        match x {
            b'0'..=b'9' => Ok(x - b'0'),
            b'a'..=b'f' => Ok(x - b'a' + 10),
            _ => Err(3),
        }
    }
    let mut data = [0; 32];
    for (byte, pair) in data.iter_mut().zip(src.chunks_exact(2)) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Ok(data)
}

unsafe fn inspect(input: *const Capture, out: *mut Stats) -> Result<Stats, u32> {
    let output = address(out, size_of::<Stats>())?;
    let distinct = |(start, end): (usize, usize)| {
        if start < output.1 && end > output.0 {
            Err(1u32)
        } else {
            Ok(())
        }
    };
    distinct(address(input, size_of::<Capture>())?)?;
    // SAFETY: the required stable input and extents are documented below.
    let c = unsafe { input.read() };
    let count = c.vertex_count as usize;
    if c.layout_verified != 1 {
        return Err(2);
    }
    if !(1..=250_000).contains(&count)
        || c.vb0_bytes != count * STRIDE
        || c.vb1_bytes != count * 16
        || c.cb0_bytes != 3072
        || c.cb1_bytes != 16
        || c.cb4_bytes != 208
    {
        return Err(4);
    }
    let checked = |p: *const u8, n: usize| -> Result<&[u8], u32> {
        distinct(address(p, n)?)?;
        // SAFETY: the caller keeps these ranges valid throughout this function.
        Ok(unsafe { slice::from_raw_parts(p, n) })
    };
    summarize_submission(Historical {
        stage: c.stage,
        shader_bytes: c.shader_bytes,
        digest: decode_hex(checked(c.shader_sha256, 64)?)?,
        vb0: checked(c.vb0, c.vb0_bytes)?,
        vb1: checked(c.vb1, c.vb1_bytes)?,
        cb0: checked(c.cb0, c.cb0_bytes)?,
        cb1: checked(c.cb1, c.cb1_bytes)?,
        cb4: checked(c.cb4, c.cb4_bytes)?,
    })
    .map_err(code)
}

/// Summarize a historical snapshot. No inputs or world positions are retained.
/// A successful diagnostic is not permission to deform or publish a frame.
///
/// # Safety
/// Caller must supply initialized, aligned input, exact immutable readable
/// byte spans (including 64 ASCII SHA256 characters), and a distinct writable
/// aligned Stats object for the entire synchronous call.
#[no_mangle]
pub unsafe extern "C" fn thp_captured_pose_v1(input: *const Capture, out: *mut Stats) -> u32 {
    // SAFETY: callers of this C ABI guarantee the pointer validity above.
    match catch_unwind(|| unsafe { inspect(input, out) }) {
        Ok(Ok(stats)) => {
            // SAFETY: alignment, span overflow and overlap have been checked.
            unsafe { out.write(stats) };
            0
        }
        Ok(Err(status)) => status,
        Err(_) => 10,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::SkinWeights;
    use crate::skin::{self, Input, Morph, CAS_LAYOUT};
    use std::ptr;

    struct Fixture {
        a: [u8; 72],
        b: [u8; 32],
        obj: [u8; 3072],
        scale: [u8; 16],
        light: [u8; 208],
        digest: String,
        stage: u32,
        shader_bytes: usize,
    }
    fn put(bytes: &mut [u8], index: usize, value: f32) {
        bytes[4 * index..4 * index + 4].copy_from_slice(&value.to_le_bytes());
    }
    impl Fixture {
        fn new(stage: u32, hash: [u8; 32], shader_bytes: usize) -> Self {
            let mut f = Self {
                a: [0; 72],
                b: [0; 32],
                obj: [0; 3072],
                scale: [0; 16],
                light: [0; 208],
                digest: hash.iter().map(|x| format!("{x:02x}")).collect(),
                stage,
                shader_bytes,
            };
            for (index, v) in f.a.chunks_exact_mut(36).enumerate() {
                let x = if index == 0 { -4096i16 } else { 4096 };
                v[..2].copy_from_slice(&x.to_le_bytes());
                v[8..12].copy_from_slice(&[128, 128, 255, 0]);
                v[20..32].copy_from_slice(&[0, 1, 0, 0, 170, 85, 0, 0, 255, 128, 128, 128]);
            }
            for v in f.b.chunks_exact_mut(16) {
                v[2..4].copy_from_slice(&(-2048i16).to_le_bytes());
                v[8..12].copy_from_slice(&[155, 100, 128, 0]);
            }
            for i in 0..4 {
                put(&mut f.obj, i * 5, 1.);
                put(&mut f.light, 32 + i * 5, 1.);
                put(&mut f.scale, i, [32767., 1., 1., 32767.][i]);
            }
            let base = if matches!(stage, 900 | 931) { 16 } else { 32 };
            for i in 0..3 {
                put(&mut f.obj, base + i * 5, 1.);
                put(&mut f.obj, base + 12 + i * 5, 1.);
            }
            put(&mut f.obj, base + 15, 0.375);
            f
        }
        fn args(&self) -> Capture {
            Capture {
                stage: self.stage,
                vertex_count: 2,
                vb0: self.a.as_ptr(),
                vb1: self.b.as_ptr(),
                cb0: self.obj.as_ptr(),
                cb1: self.scale.as_ptr(),
                cb4: self.light.as_ptr(),
                vb0_bytes: 72,
                vb1_bytes: 32,
                cb0_bytes: 3072,
                cb1_bytes: 16,
                cb4_bytes: 208,
                shader_sha256: self.digest.as_ptr(),
                shader_bytes: self.shader_bytes,
                layout_verified: 1,
            }
        }
    }
    #[test]
    fn six_stages_agree_on_world_bounds_and_position_digest() {
        let mut reference = None;
        for (id, hash, bytes) in [
            (900, skin::VS900, 1724),
            (931, skin::VS931, 1756),
            (902, skin::VS902, 3140),
            (933, skin::VS933, 3648),
            (967, skin::VS967, 3624),
            (992, skin::VS992, 4024),
        ] {
            let mut f = Fixture::new(id, hash, bytes);
            let mut out = Stats::default();
            assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 0);
            assert_eq!(out.stage, id);
            assert_eq!(out.vertex_count, 2);
            assert_eq!(out.used_palette, 3);
            assert_eq!(out.minimum, [-0.375, -0.25, 0.]);
            assert_eq!(out.maximum, [0.625, -0.25, 0.]);
            assert_eq!(out.digest, *reference.get_or_insert(out.digest));
            f.b[3] = 0;
            assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 0);
            assert_ne!(out.digest, reference.unwrap());
            assert_eq!(out.maximum[1], 0.);
        }
    }
    #[test]
    fn rejects_wrong_stage_layout_extent_overlap_and_late_error_without_writes() {
        let mut f = Fixture::new(992, skin::VS992, 4024);
        let sentinel = Stats {
            stage: 123,
            ..Stats::default()
        };
        let mut out = sentinel;
        let c = f.args();
        for (input, code) in [
            (
                Capture {
                    vb1: ptr::null(),
                    ..c
                },
                1,
            ),
            (
                Capture {
                    cb1: ptr::addr_of!(out).cast(),
                    ..c
                },
                1,
            ),
            (
                Capture {
                    layout_verified: 0,
                    ..c
                },
                2,
            ),
            (Capture { stage: 5634, ..c }, 3),
            (
                Capture {
                    shader_bytes: 3648,
                    ..c
                },
                3,
            ),
            (
                Capture {
                    vertex_count: u32::MAX,
                    ..c
                },
                4,
            ),
            (Capture { vb1_bytes: 31, ..c }, 4),
            (
                Capture {
                    cb0_bytes: 3024,
                    ..c
                },
                4,
            ),
            (
                Capture {
                    cb4_bytes: 256,
                    ..c
                },
                4,
            ),
        ] {
            assert_eq!(unsafe { thp_captured_pose_v1(&input, &mut out) }, code);
            assert_eq!(out, sentinel);
        }
        assert_eq!(unsafe { thp_captured_pose_v1(ptr::null(), &mut out) }, 1);
        f.a[56] = 60;
        assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 6);
        f.a[56] = 0;
        f.a[60] = 0;
        assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 7);
        put(&mut f.obj, 32, f32::NAN);
        assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 5);
        assert_eq!(out, sentinel);
    }
    #[test]
    fn valid_history_is_not_source_verification() {
        let f = Fixture::new(992, skin::VS992, 4024);
        let mut out = Stats::default();
        assert_eq!(unsafe { thp_captured_pose_v1(&f.args(), &mut out) }, 0);
        let mut worker = skin::Scratch::new(2).unwrap();
        let morph = Morph {
            stride: 16,
            vertices: &f.b,
            cb4: &f.light,
        };
        let weights = [SkinWeights {
            palette_indices: [0, 1, 0, 0],
            weights: [170. / 255., 85. / 255., 0., 0.],
        }; 2];
        let input = Input {
            shader_sha256: skin::VS992,
            shader_bytes: 4024,
            stride: 36,
            layout: &CAS_LAYOUT,
            vertex_count: 2,
            vertices: &f.a,
            cb0: &f.obj,
            cb1: &f.scale,
            source_skin: &weights,
            palette: &[0, 1],
        };
        let pose = worker.decode_morph(input, morph).unwrap();
        assert_eq!(pose.positions[0].x, out.minimum[0]);
        assert_eq!(pose.positions[1].x, out.maximum[0]);
        assert_eq!(
            worker
                .decode_morph(
                    Input {
                        source_skin: &[],
                        ..input
                    },
                    morph
                )
                .unwrap_err(),
            Error::Extent
        );
        assert_eq!(
            worker
                .decode_morph(
                    Input {
                        palette: &[1, 0],
                        ..input
                    },
                    morph
                )
                .unwrap_err(),
            Error::Palette
        );
        let mut wrong = weights;
        wrong[1].weights[0] = 1.;
        assert_eq!(
            worker
                .decode_morph(
                    Input {
                        source_skin: &wrong,
                        ..input
                    },
                    morph
                )
                .unwrap_err(),
            Error::Weights
        );
    }
}
