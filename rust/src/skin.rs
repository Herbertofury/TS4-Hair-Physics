//! Standalone CPU evaluation of the packed VS924 / VS978 vertex contract.
//! The adapter owns the captured stage digest, resolved assets, exact range,
//! vertex correspondence and pose lifetime. No asset or D3D state is written.
//! See External CAS ORIGINAL_VERTEX_CONTRACTS_20261112 and the WARP fixture.
use crate::{profile::SkinWeights, solver::Vec3};

pub const VS924: [u8; 32] = [
    0x0c, 0x09, 0xf0, 0x80, 0x16, 0xb8, 0xb2, 0xfd, 0x00, 0x86, 0x24, 0x10, 0x8d, 0x6c, 0x7b, 0x98,
    0x6e, 0x9e, 0xd7, 0x98, 0x54, 0x2b, 0x6a, 0xb8, 0x9d, 0x08, 0x24, 0x7d, 0x22, 0x0a, 0x7b, 0x1e,
];
pub const VS978: [u8; 32] = [
    0xb7, 0x1b, 0x3f, 0xb7, 0x6a, 0xdc, 0xae, 0x37, 0x06, 0x67, 0xf7, 0x3c, 0x68, 0x86, 0xcc, 0x5d,
    0xc4, 0x3b, 0x4a, 0x0b, 0x90, 0x22, 0xe8, 0x7d, 0x5d, 0xd3, 0xbf, 0x09, 0xc5, 0x18, 0xc8, 0xc4,
];
pub const STRIDE: usize = 36;
pub const JOINTS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Element<'a> {
    pub semantic: &'a str,
    pub semantic_index: u32,
    pub format: u32,
    pub offset: u32,
    pub slot: u32,
    pub per_instance: bool,
    pub step_rate: u32,
}

const fn element(
    semantic: &'static str,
    semantic_index: u32,
    format: u32,
    offset: u32,
) -> Element<'static> {
    Element {
        semantic,
        semantic_index,
        format,
        offset,
        slot: 0,
        per_instance: false,
        step_rate: 0,
    }
}

/// Array order is the stage register order. Offsets are resolved byte offsets,
/// format values are DXGI_FORMAT numbers, not engine-private declaration IDs.
pub const LAYOUT: [Element<'static>; 8] = [
    element("POSITION", 0, 13, 0),
    element("NORMAL", 0, 28, 8),
    element("TEXCOORD", 0, 37, 12),
    element("TEXCOORD", 1, 37, 16),
    element("COLOR", 1, 28, 20),
    element("BLENDINDICES", 0, 30, 24),
    element("BLENDWEIGHT", 0, 28, 28),
    element("TANGENT", 0, 28, 32),
];

#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub shader_sha256: [u8; 32],
    pub shader_bytes: usize,
    pub stride: u32,
    pub layout: &'a [Element<'a>],
    pub vertex_count: usize,
    /// Exactly the selected packed vertices, no prefix or padding.
    pub vertices: &'a [u8],
    pub cb0: &'a [u8],
    pub cb1: &'a [u8],
    /// Source skin in independently established submitted vertex order.
    pub source_skin: &'a [SkinWeights],
    /// Active GEOM palette index -> CB0 matrix slot, not skeleton ordinal.
    /// Unused GEOM indices can remain unmapped (255).
    pub palette: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Stage,
    Layout,
    Extent,
    Constants,
    Palette,
    Weights,
    Basis,
    Position,
}

#[derive(Debug)]
pub struct Pose<'a> {
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub tangents: &'a [Vec3],
    pub used_palette: u64,
    pub shader: u16,
}

pub struct Scratch {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    tangents: Vec<Vec3>,
}

fn row(bytes: &[u8], offset: usize) -> [f32; 4] {
    std::array::from_fn(|i| {
        let start = offset + 4 * i;
        f32::from_le_bytes(bytes[start..start + 4].try_into().unwrap())
    })
}

type Transform = [[f32; 4]; 3];

fn transform(raw: &[u8], base: usize) -> Transform {
    std::array::from_fn(|i| row(raw, base + 16 * i))
}

fn xyz(v: [f32; 4]) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

fn apply(matrix: &Transform, v: Vec3, point: bool) -> Vec3 {
    let axis = |i: usize| xyz(matrix[i]).dot(v) + if point { matrix[i][3] } else { 0. };
    Vec3::new(axis(0), axis(1), axis(2))
}

fn consistent_basis(n: Vec3, t: Vec3) -> bool {
    let n2 = n.dot(n);
    let t2 = t.dot(t);
    let cross = n.cross(t);
    let area = cross.dot(cross);
    n2.is_finite()
        && t2.is_finite()
        && area.is_finite()
        && n2 > 1e-12
        && t2 > 1e-12
        && area > n2 * t2 * 1e-12
}

fn valid_rows(matrix: &Transform) -> bool {
    matrix.iter().all(|&v| {
        let norm2 = xyz(v).dot(xyz(v));
        norm2.is_finite() && norm2 > 1e-12 && v[3].is_finite()
    })
}

fn position(bytes: &[u8]) -> Vec3 {
    // SNORM clamps both -32768 and -32767 to -1 before CB1 scaling.
    let axis = |i: usize| {
        let word = i16::from_le_bytes([bytes[i], bytes[i + 1]]);
        (f32::from(word) / 32767.).max(-1.) * 32767. / 8192.
    };
    Vec3::new(axis(0), axis(2), axis(4))
}

fn unpack(bytes: &[u8], offset: usize) -> Vec3 {
    Vec3::new(
        bytes[offset] as f32,
        bytes[offset + 1] as f32,
        bytes[offset + 2] as f32,
    ) / 255.
}

fn validate(input: &Input<'_>, count: usize) -> Result<u16, Error> {
    let shader = match (input.shader_sha256, input.shader_bytes) {
        (VS924, 3268) => 924,
        (VS978, 3256) => 978,
        _ => return Err(Error::Stage),
    };
    if input.stride != STRIDE as u32
        || input.layout.len() != LAYOUT.len()
        || !input.layout.iter().zip(LAYOUT).all(|(&actual, expected)| {
            actual.semantic.eq_ignore_ascii_case(expected.semantic)
                && Element {
                    semantic: expected.semantic,
                    ..actual
                } == expected
        })
    {
        return Err(Error::Layout);
    }
    if input.vertex_count != count
        || input.vertices.len() != count * STRIDE
        || input.source_skin.len() != count
        || input.cb0.len() != 3024
        || input.cb1.len() != 16
    {
        return Err(Error::Extent);
    }
    if input.palette.is_empty() || input.palette.len() > 256 {
        return Err(Error::Palette);
    }
    if row(input.cb1, 0) != [32767., 1., 1., 32767.]
        || row(input.cb0, 48) != [0., 0., 0., 1.]
        || !(0..8)
            .chain([188])
            .all(|i| row(input.cb0, 16 * i).into_iter().all(f32::is_finite))
    {
        return Err(Error::Constants);
    }
    Ok(shader)
}

impl Scratch {
    /// Worker setup only. Borrowed pose output is available only on complete
    /// success. A rejected draw cannot publish partially decoded geometry.
    pub fn new(vertices: usize) -> Result<Self, Error> {
        if !(1..=250_000).contains(&vertices) {
            return Err(Error::Extent);
        }
        Ok(Self {
            positions: vec![Vec3::ZERO; vertices],
            normals: vec![Vec3::ZERO; vertices],
            tangents: vec![Vec3::ZERO; vertices],
        })
    }

    pub fn decode(&mut self, input: Input<'_>) -> Result<Pose<'_>, Error> {
        let shader = validate(&input, self.positions.len())?;
        let world = transform(input.cb0, 0);
        if !valid_rows(&world) {
            return Err(Error::Constants);
        }
        let mut matrices = [[[0.; 4]; 3]; JOINTS];
        let mut owners = [None; JOINTS];
        let mut referenced = 0u64;
        let mut used_palette = 0u64;
        for (v, (packed, source)) in input
            .vertices
            .chunks_exact(STRIDE)
            .zip(input.source_skin)
            .enumerate()
        {
            let mut weights = [0.; 4];
            let mut joints = [0usize; 4];
            let mut total = 0u16;
            for lane in 0..4 {
                let joint = packed[24 + lane] as usize;
                if joint >= JOINTS {
                    return Err(Error::Palette);
                }
                let bit = 1u64 << joint;
                let byte = packed[28 + lane];
                let weight = byte as f32 / 255.;
                if weight != source.weights[lane] {
                    return Err(Error::Weights);
                }
                // Both stages load all four rows before weighting. A NaN in a
                // zero-weight slot would still contaminate the shader result.
                if referenced & bit == 0 {
                    let m = transform(input.cb0, 128 + 48 * joint);
                    if !m.iter().flatten().all(|x| x.is_finite()) {
                        return Err(Error::Constants);
                    }
                    matrices[joint] = m;
                    referenced |= bit;
                }
                if byte != 0 {
                    let original = source.palette_indices[lane];
                    if input.palette.get(original as usize) != Some(&(joint as u8))
                        || owners[joint].is_some_and(|owner| owner != original)
                    {
                        return Err(Error::Palette);
                    }
                    owners[joint] = Some(original);
                    if used_palette & bit == 0 && !valid_rows(&matrices[joint]) {
                        return Err(Error::Constants);
                    }
                    used_palette |= bit;
                }
                weights[lane] = weight;
                joints[lane] = joint;
                total += byte as u16;
            }
            // Same normalization tolerance as the GEOM reader. No weight repair.
            if !(250..=260).contains(&total) {
                return Err(Error::Weights);
            }
            let blended: Transform = std::array::from_fn(|i| {
                std::array::from_fn(|k| {
                    let contribution = |l: usize| matrices[joints[l]][i][k] * weights[l];
                    contribution(1) + contribution(0) + contribution(2) + contribution(3)
                })
            });
            if !valid_rows(&blended) {
                return Err(Error::Basis);
            }
            let local = apply(&blended, position(packed), true);
            let point = apply(&world, local, true);
            if !point.finite() {
                return Err(Error::Position);
            }
            let normal = unpack(packed, 8) - Vec3::new(0.5, 0.5, 0.5);
            let tangent = unpack(packed, 32) * (255. / 127.)
                - Vec3::new(128. / 127., 128. / 127., 128. / 127.);
            if !consistent_basis(normal, tangent) {
                return Err(Error::Basis);
            }
            let unit = normal / normal.dot(normal).sqrt();
            // VS row-length correction belongs to the normal only. Preserve
            // world-space magnitudes and the shader's original handedness.
            let axis = |i: usize| {
                let vector = xyz(blended[i]);
                vector.dot(unit) / vector.dot(vector).sqrt()
            };
            let n = apply(&world, Vec3::new(axis(0), axis(1), axis(2)), false);
            let t = apply(&world, apply(&blended, tangent, false), false);
            if !consistent_basis(n, t) {
                return Err(Error::Basis);
            }
            self.positions[v] = point;
            self.normals[v] = n;
            self.tangents[v] = t;
        }
        Ok(Pose {
            positions: &self.positions,
            normals: &self.normals,
            tangents: &self.tangents,
            used_palette,
            shader,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture {
        vertices: [u8; STRIDE * 4],
        skin: [SkinWeights; 4],
        cb0: [u8; 3024],
        cb1: [u8; 16],
    }
    fn put(bytes: &mut [u8], index: usize, value: f32) {
        bytes[4 * index..4 * index + 4].copy_from_slice(&value.to_le_bytes());
    }
    impl Fixture {
        fn new() -> Self {
            let mut f = Self {
                vertices: [0; STRIDE * 4],
                skin: [SkinWeights {
                    palette_indices: [0, 1, 0, 0],
                    weights: [170. / 255., 85. / 255., 0., 0.],
                }; 4],
                cb0: [0; 3024],
                cb1: [0; 16],
            };
            for (i, v) in f.vertices.chunks_exact_mut(STRIDE).enumerate() {
                for axis in 0..2 {
                    let pos: i16 = if i & (1 << axis) == 0 { -4096 } else { 4096 };
                    v[axis * 2..axis * 2 + 2].copy_from_slice(&pos.to_le_bytes());
                }
                v[8..12].copy_from_slice(&[128, 128, 255, 0]);
                v[12..14].copy_from_slice(&((i as i16) * 4096).to_le_bytes());
                v[16..18].copy_from_slice(&(-8192i16).to_le_bytes());
                v[23] = 255;
                v[24..36].copy_from_slice(&[0, 1, 0, 0, 170, 85, 0, 0, 255, 128, 128, 128]);
            }
            for i in 0..4 {
                put(&mut f.cb0, 5 * i, 1.);
                put(&mut f.cb0, 16 + 5 * i, 1.);
                put(&mut f.cb1, i, [32767., 1., 1., 32767.][i]);
            }
            for i in 0..3 {
                put(&mut f.cb0, 32 + 5 * i, 1.);
                put(&mut f.cb0, 44 + 5 * i, 1.);
            }
            put(&mut f.cb0, 47, 0.375);
            put(&mut f.cb0, 754, 1.);
            put(&mut f.cb0, 755, 1.);
            f
        }
        fn scaled(&mut self) {
            for (i, x) in [0., -1., 0., 2., 1., 0., 0., 3., 0., 0., 1., 4.]
                .into_iter()
                .enumerate()
            {
                put(&mut self.cb0, i, x);
            }
            for (i, x) in [2., 3., 4.].into_iter().enumerate() {
                put(&mut self.cb0, 32 + i * 5, x);
                put(&mut self.cb0, 44 + i * 5, x);
            }
        }
        fn input(&self) -> Input<'_> {
            Input {
                shader_sha256: VS924,
                shader_bytes: 3268,
                stride: 36,
                layout: &LAYOUT,
                vertex_count: 4,
                vertices: &self.vertices,
                cb0: &self.cb0,
                cb1: &self.cb1,
                source_skin: &self.skin,
                palette: &[0, 1],
            }
        }
    }

    fn close(actual: Vec3, expected: Vec3) {
        assert!(
            (actual - expected).length() < 1e-6,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn installed_stages_match_warp_stream_output() {
        // Detached WARP, native/post_skin/warp_fixture.cpp packed values.
        // The second capture sets both joint diagonals to (2,3,4), rotates
        // around Z, translates by (2,3,4), and retains eye=(0,0,5).
        // Recover the world point from eye - TEXCOORD3, the basis directly
        // from TEXCOORD0 / TEXCOORD7. The stage emits tangent.w = -1.
        let mut scratch = Scratch::new(4).unwrap();
        for (shader_sha256, shader_bytes, id) in [(VS924, 3268, 924), (VS978, 3256, 978)] {
            let mut f = Fixture::new();
            for scaled in [false, true] {
                if scaled {
                    f.scaled();
                }
                let pose = scratch
                    .decode(Input {
                        shader_sha256,
                        shader_bytes,
                        ..f.input()
                    })
                    .unwrap();
                assert_eq!(pose.shader, id);
                assert_eq!(pose.used_palette, 3);
                let eye = Vec3::new(0., 0., 5.);
                if scaled {
                    close(pose.positions[0], eye - Vec3::new(-3.5, -2.125, 1.));
                    close(
                        pose.normals[0],
                        Vec3::new(-0.0039215675, 0.0039215675, 0.9999846),
                    );
                    close(pose.tangents[0], Vec3::new(-3.5762787e-7, 2., 4.7683716e-7));
                } else {
                    close(pose.positions[0], eye - Vec3::new(0.375, 0.5, 5.));
                    close(pose.positions[3], Vec3::new(0.625, 0.5, 0.));
                    close(
                        pose.normals[0],
                        Vec3::new(0.0039215675, 0.0039215675, 0.9999846),
                    );
                    close(pose.tangents[0], Vec3::new(1., 1.1920929e-7, 1.1920929e-7));
                }
            }
        }
    }

    #[test]
    fn warp_four_joints_with_shear_and_unnormalized_weights() {
        // Four nonzero channels summing to 256/255. As in the original
        // captures, these vectors come from the installed VS stream output.
        let mut f = Fixture::new();
        f.scaled();
        for (i, x) in [
            1., 0.25, 0., -0.25, 0., 1., 0., 0.125, 0., 0., 1., 0., 0., -1., 0., 0., 1., 0., 0.,
            0., 0., 0., 1., 0.25,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut f.cb0, 56 + i, x);
        }
        f.vertices[8..12].copy_from_slice(&[204, 128, 230, 0]);
        f.vertices[24..36].copy_from_slice(&[0, 1, 2, 3, 64, 64, 64, 64, 128, 206, 255, 128]);
        f.skin[0] = SkinWeights {
            palette_indices: [0, 1, 2, 3],
            weights: [64. / 255.; 4],
        };
        let mut s = Scratch::new(4).unwrap();
        for (shader_sha256, shader_bytes) in [(VS924, 3268), (VS978, 3256)] {
            let pose = s
                .decode(Input {
                    shader_sha256,
                    shader_bytes,
                    palette: &[0, 1, 2, 3],
                    ..f.input()
                })
                .unwrap();
            assert_eq!(pose.used_palette, 15);
            close(pose.positions[0], Vec3::new(2.972549, 2.4980392, 4.062745));
            close(
                pose.normals[0],
                Vec3::new(-0.08845661, 0.5909201, 0.8013991),
            );
            close(
                pose.tangents[0],
                Vec3::new(-1.0790182, -0.11560895, 2.509804),
            );
        }
    }

    #[test]
    fn unknown_stage_wrong_layout_and_truncated_ranges_rejected() {
        let mut s = Scratch::new(4).unwrap();
        let f = Fixture::new();
        let input = f.input();
        let mut layout = LAYOUT;
        layout[7].per_instance = true;
        for (bad, reason) in [
            (
                Input {
                    shader_sha256: [0; 32],
                    ..input
                },
                Error::Stage,
            ),
            (
                Input {
                    shader_bytes: 3256,
                    ..input
                },
                Error::Stage,
            ),
            (
                Input {
                    stride: 32,
                    ..input
                },
                Error::Layout,
            ),
            (
                Input {
                    layout: &layout,
                    ..input
                },
                Error::Layout,
            ),
            (
                Input {
                    layout: &LAYOUT[..7],
                    ..input
                },
                Error::Layout,
            ),
            (
                Input {
                    vertex_count: usize::MAX,
                    ..input
                },
                Error::Extent,
            ),
            (
                Input {
                    vertices: &f.vertices[1..],
                    ..input
                },
                Error::Extent,
            ),
            (
                Input {
                    source_skin: &f.skin[1..],
                    ..input
                },
                Error::Extent,
            ),
            (
                Input {
                    cb0: &f.cb0[..3023],
                    ..input
                },
                Error::Extent,
            ),
            (
                Input {
                    cb1: &f.cb1[..15],
                    ..input
                },
                Error::Extent,
            ),
            (
                Input {
                    palette: &[1, 0],
                    ..input
                },
                Error::Palette,
            ),
        ] {
            assert_eq!(s.decode(bad).unwrap_err(), reason);
        }
        assert!(Scratch::new(usize::MAX).is_err());
    }

    #[test]
    fn rejects_poisoned_rows_degenerate_basis_and_mismatched_weights_then_recovers() {
        let mut s = Scratch::new(4).unwrap();
        let mut f = Fixture::new();
        put(&mut f.cb1, 0, 1.);
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Constants);
        put(&mut f.cb1, 0, 32767.);
        put(&mut f.cb0, 56, f32::NAN); // unread joint 2
        s.decode(f.input()).unwrap();
        f.vertices[27] = 2; // zero weight still reads that joint
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Constants);
        f.vertices[27] = 60;
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Palette);
        f.vertices[27] = 0;
        f.vertices[3 * STRIDE + 28] = 169;
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Weights);
        f.vertices[3 * STRIDE + 28] = 170;
        f.vertices[32] = 128;
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Basis);
        f.vertices[32] = 255;
        put(&mut f.cb0, 15, 0.);
        assert_eq!(s.decode(f.input()).unwrap_err(), Error::Constants);
        put(&mut f.cb0, 15, 1.);
        close(
            s.decode(f.input()).unwrap().positions[3],
            Vec3::new(0.625, 0.5, 0.),
        );
    }

    #[test]
    fn preserves_snorm_edge_and_authored_weight_sum() {
        let mut f = Fixture::new();
        f.vertices[..2].copy_from_slice(&i16::MIN.to_le_bytes());
        f.vertices[28] = 169;
        f.skin[0].weights[0] = 169. / 255.;
        let mut s = Scratch::new(4).unwrap();
        let pose = s.decode(f.input()).unwrap();
        close(
            pose.positions[0],
            Vec3::new(
                (-32767. / 8192.) * (254. / 255.) + 0.125,
                -0.5 * (254. / 255.),
                0.,
            ),
        );
    }
}
