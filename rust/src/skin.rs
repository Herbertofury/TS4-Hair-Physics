//! Standalone CPU evaluation of qualified packed DX11 vertex contracts.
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
pub const VS658: [u8; 32] = [
    0x3b, 0xbd, 0xc6, 0xf3, 0x79, 0x7e, 0x62, 0x14, 0x4f, 0xea, 0xf4, 0xc6, 0x3a, 0x70, 0x14, 0xa1,
    0x21, 0xf6, 0x02, 0x16, 0xff, 0x05, 0x43, 0x90, 0xfe, 0x97, 0x82, 0x78, 0x47, 0x1e, 0x33, 0x72,
];
pub const VS900: [u8; 32] = [
    0x0a, 0x7c, 0x2e, 0x45, 0xfe, 0xf7, 0x61, 0x53, 0xb1, 0x03, 0x9d, 0x72, 0x19, 0xc2, 0x34, 0x34,
    0x7f, 0x4e, 0x56, 0x9c, 0x6e, 0xa0, 0xb1, 0x4d, 0x1a, 0x68, 0x94, 0x74, 0x05, 0xbc, 0x79, 0x58,
];
pub const VS902: [u8; 32] = [
    0x54, 0x33, 0x68, 0x17, 0x2f, 0xb1, 0x15, 0x24, 0x5e, 0x7c, 0xa0, 0x52, 0xab, 0xfc, 0xd5, 0x80,
    0xdf, 0x3e, 0x9d, 0xbf, 0x82, 0x6b, 0x0f, 0x35, 0x6f, 0x63, 0xae, 0x2b, 0x6f, 0x03, 0xb8, 0x59,
];
pub const VS931: [u8; 32] = [
    0x73, 0x0a, 0xa2, 0xd7, 0xb0, 0xae, 0x6c, 0xe5, 0xe3, 0xf3, 0x5c, 0x41, 0x2f, 0x79, 0xb2, 0x16,
    0x60, 0x6f, 0xd0, 0x02, 0x41, 0x12, 0xa3, 0xbb, 0xf5, 0x21, 0x58, 0x4f, 0xe0, 0x80, 0x25, 0xd4,
];
pub const VS933: [u8; 32] = [
    0x7e, 0xf6, 0xc6, 0x7e, 0xa4, 0x90, 0xd5, 0x79, 0x3c, 0xe9, 0x5d, 0x66, 0x1c, 0xd3, 0x3c, 0x59,
    0xdd, 0xf8, 0x67, 0x15, 0xda, 0x9c, 0x35, 0x0f, 0x2e, 0x34, 0xdf, 0x93, 0x79, 0x6f, 0x7a, 0xfe,
];
pub const VS967: [u8; 32] = [
    0x64, 0x53, 0xfa, 0x3d, 0x3c, 0xa1, 0xe7, 0x38, 0xef, 0xa6, 0xb0, 0x90, 0x52, 0xe1, 0x10, 0xea,
    0x6b, 0xf4, 0x6d, 0xba, 0xb5, 0xda, 0x5c, 0x2e, 0xb2, 0xb7, 0xb4, 0x12, 0x61, 0x60, 0x74, 0x64,
];
pub const VS992: [u8; 32] = [
    0x06, 0xa5, 0x08, 0x31, 0x41, 0x74, 0xad, 0x60, 0x51, 0x88, 0x9e, 0x31, 0x50, 0x17, 0x2d, 0xf2,
    0x50, 0xc2, 0xb8, 0x74, 0xd2, 0x57, 0xbb, 0xa0, 0xfe, 0x07, 0x37, 0xd7, 0x99, 0x2e, 0x85, 0xe0,
];
pub const VS5634: [u8; 32] = [
    0xbf, 0xaa, 0x09, 0x2d, 0x8a, 0x38, 0x32, 0x0e, 0xb6, 0xd2, 0x33, 0x76, 0x52, 0x41, 0xdb, 0xa6,
    0xc9, 0x8e, 0xac, 0x9f, 0x7a, 0x9a, 0x2b, 0x97, 0xa6, 0x6a, 0x60, 0xf9, 0x77, 0x4e, 0xe8, 0x75,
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

/// Actual 36+16-byte IA declaration on the installed CAS draw. IA semantic
/// binding order differs from the shader register order and earlier fixtures.
pub const CAS_LAYOUT: [Element<'static>; 11] = [
    LAYOUT[0],
    LAYOUT[1],
    LAYOUT[2],
    LAYOUT[3],
    element("BLENDINDICES", 0, 30, 20),
    element("BLENDWEIGHT", 0, 28, 24),
    element("TANGENT", 0, 28, 28),
    element("COLOR", 1, 28, 32),
    MORPH_POSITION,
    MORPH_NORMAL,
    Element {
        slot: 1,
        ..element("COLOR", 0, 28, 12)
    },
];

const MORPH_POSITION: Element<'static> = Element {
    slot: 1,
    ..element("POSITION", 1, 13, 0)
};
const MORPH_NORMAL: Element<'static> = Element {
    slot: 1,
    ..element("NORMAL", 1, 28, 8)
};
pub const MORPH_LAYOUT: [Element<'static>; 9] = [
    LAYOUT[0],
    LAYOUT[1],
    LAYOUT[2],
    LAYOUT[3],
    LAYOUT[4],
    LAYOUT[5],
    LAYOUT[6],
    MORPH_POSITION,
    MORPH_NORMAL,
];
pub const MORPH_TANGENT_LAYOUT: [Element<'static>; 10] = [
    LAYOUT[0],
    LAYOUT[1],
    LAYOUT[2],
    LAYOUT[3],
    LAYOUT[4],
    LAYOUT[5],
    LAYOUT[6],
    LAYOUT[7],
    MORPH_POSITION,
    MORPH_NORMAL,
];

#[derive(Clone, Copy)]
pub struct Morph<'a> {
    /// Exact bound slot 1 range in submitted order, after the IA byte offset.
    pub vertices: &'a [u8],
    pub stride: u32,
    /// Shadow constants (preparation 7). Slice starts at the bound range.
    pub cb4: &'a [u8],
}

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
    /// Empty for shadow-only passes. Never reuse basis data from a prior draw.
    pub normals: &'a [Vec3],
    /// Empty for stages that do not emit TEXCOORD7.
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

fn validate(input: &Input<'_>, morph: Option<Morph<'_>>, count: usize) -> Result<u16, Error> {
    let (shader, cb0_len) = match (input.shader_sha256, input.shader_bytes, morph.is_some()) {
        (VS924, 3268, false) => (924, 3024),
        (VS978, 3256, false) => (978, 3024),
        (VS900, 1724, true) => (900, 2944),
        (VS931, 1756, true) => (931, 2944),
        (VS902, 3140, true) => (902, 3008),
        (VS933, 3648, true) => (933, 3024),
        (VS967, 3624, true) => (967, 3024),
        (VS992, 4024, true) => (992, 3040),
        // VS658 has a scaled clip transform and no world transform. VS5634
        // is the CAS story silhouette. Neither authorizes visible posed hair.
        _ => return Err(Error::Stage),
    };
    let layout: &[Element<'_>] = if let Some(extra) = morph {
        if !matches!(extra.stride, 12 | 16)
            || extra.vertices.len() != count * extra.stride as usize
            || !matches!(extra.cb4.len(), 208 | 256)
        {
            return Err(Error::Extent);
        }
        let consumed = if matches!(shader, 900 | 931) { 12 } else { 11 };
        if !(8..consumed).all(|i| row(extra.cb4, 16 * i).into_iter().all(f32::is_finite)) {
            return Err(Error::Constants);
        }
        if input.layout.len() == CAS_LAYOUT.len() {
            if extra.stride != 16 {
                return Err(Error::Layout);
            }
            &CAS_LAYOUT
        } else if matches!(shader, 931 | 933 | 992) || input.layout.len() == 10 {
            &MORPH_TANGENT_LAYOUT
        } else {
            &MORPH_LAYOUT
        }
    } else {
        &LAYOUT
    };
    if input.stride != STRIDE as u32
        || input.layout.len() != layout.len()
        || !input.layout.iter().zip(layout).all(|(&actual, &expected)| {
            actual.semantic.eq_ignore_ascii_case(expected.semantic)
                && Element {
                    semantic: expected.semantic,
                    ..actual
                } == expected
        })
    {
        return Err(Error::Layout);
    }
    // D3D11.1 ranges can be padded to 256 bytes. Never inspect padding or
    // silently use the start of an unsliced ring buffer.
    if input.vertex_count != count
        || input.vertices.len() != count * STRIDE
        || input.source_skin.len() != count
        || !(input.cb0.len() == cb0_len || (morph.is_some() && input.cb0.len() == 3072))
        || !(input.cb1.len() == 16 || (morph.is_some() && input.cb1.len() == 256))
    {
        return Err(Error::Extent);
    }
    if input.palette.is_empty() || input.palette.len() > 256 {
        return Err(Error::Palette);
    }
    let head_rows = if matches!(shader, 900 | 931) { 4 } else { 8 };
    if row(input.cb1, 0) != [32767., 1., 1., 32767.]
        || row(input.cb0, 48) != [0., 0., 0., 1.]
        || !(0..head_rows)
            .chain(head_rows + 180..cb0_len / 16)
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
        self.evaluate(input, None)
    }

    /// Evaluate only the exact two-stream ABI. An observed stage by itself
    /// supplies no evidence of resource ownership or current pose lifetime.
    pub fn decode_morph(&mut self, input: Input<'_>, morph: Morph<'_>) -> Result<Pose<'_>, Error> {
        self.evaluate(input, Some(morph))
    }

    fn evaluate(&mut self, input: Input<'_>, morph: Option<Morph<'_>>) -> Result<Pose<'_>, Error> {
        let shader = validate(&input, morph, self.positions.len())?;
        let joints_offset = if input.layout.len() == CAS_LAYOUT.len() {
            20
        } else {
            24
        };
        let has_normal = !matches!(shader, 900 | 931);
        let has_tangent = matches!(shader, 924 | 933 | 978 | 992);
        let palette_offset = if has_normal { 128 } else { 64 };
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
                let joint = packed[joints_offset + lane] as usize;
                if joint >= JOINTS {
                    return Err(Error::Palette);
                }
                let bit = 1u64 << joint;
                let byte = packed[joints_offset + 4 + lane];
                let weight = byte as f32 / 255.;
                if weight != source.weights[lane] {
                    return Err(Error::Weights);
                }
                // Both stages load all four rows before weighting. A NaN in a
                // zero-weight slot would still contaminate the shader result.
                if referenced & bit == 0 {
                    let m = transform(input.cb0, palette_offset + 48 * joint);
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
            let secondary = morph.map(|stream| {
                &stream.vertices[v * stream.stride as usize..][..stream.stride as usize]
            });
            let bind_point = position(packed) + secondary.map_or(Vec3::ZERO, position);
            let local = apply(&blended, bind_point, true);
            let point = apply(&world, local, true);
            if !point.finite() {
                return Err(Error::Position);
            }
            self.positions[v] = point;
            if !has_normal {
                continue;
            }
            let normal = if let Some(extra) = secondary {
                unpack(packed, 8) + unpack(extra, 8) - Vec3::new(1., 1., 1.)
            } else {
                unpack(packed, 8) - Vec3::new(0.5, 0.5, 0.5)
            };
            if normal.dot(normal) <= 1e-12 {
                return Err(Error::Basis);
            }
            let tangent = unpack(packed, joints_offset + 8) * (255. / 127.)
                - Vec3::new(128. / 127., 128. / 127., 128. / 127.);
            if has_tangent && !consistent_basis(normal, tangent) {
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
            if !n.finite() || n.dot(n) <= 1e-12 {
                return Err(Error::Basis);
            }
            self.normals[v] = n;
            if !has_tangent {
                continue;
            }
            let t = apply(&world, apply(&blended, tangent, false), false);
            if !consistent_basis(n, t) {
                return Err(Error::Basis);
            }
            self.tangents[v] = t;
        }
        Ok(Pose {
            positions: &self.positions,
            normals: if has_normal { &self.normals } else { &[] },
            tangents: if has_tangent { &self.tangents } else { &[] },
            used_palette,
            shader,
        })
    }
}

/// A past D3D11 submission with no established GEOM or actor. Only a
/// statistical summary may leave this lane. Never construct Input, Pose,
/// HairIdentity or a solver frame using this evidence.
pub(crate) struct Historical<'a> {
    pub stage: u32,
    pub digest: [u8; 32],
    pub shader_bytes: usize,
    pub vb0: &'a [u8],
    pub vb1: &'a [u8],
    pub cb0: &'a [u8],
    pub cb1: &'a [u8],
    pub cb4: &'a [u8],
}

pub(crate) fn summarize_submission(
    sample: Historical<'_>,
) -> Result<crate::captured_pose::Stats, Error> {
    // Match both the exact stage and the actual submitted DXBC. The
    // observer independently verifies all CAS_LAYOUT fields at capture.
    let (palette_offset, logical_size) = match (sample.stage, sample.digest, sample.shader_bytes) {
        (900, VS900, 1724) | (931, VS931, 1756) => (64, 2944),
        (902, VS902, 3140) => (128, 3008),
        (933, VS933, 3648) | (967, VS967, 3624) => (128, 3024),
        (992, VS992, 4024) => (128, 3040),
        _ => return Err(Error::Stage),
    };
    let count = sample.vb0.len() / STRIDE;
    if !(1..=250_000).contains(&count)
        || count * STRIDE != sample.vb0.len()
        || count * 16 != sample.vb1.len()
        || sample.cb0.len() != 3072
        || sample.cb1.len() != 16
        || sample.cb4.len() != 208
    {
        return Err(Error::Extent);
    }
    let shadow = palette_offset == 64;
    let shadow_end = if shadow { 12 } else { 11 };
    let world = transform(sample.cb0, 0);
    if row(sample.cb1, 0) != [32767., 1., 1., 32767.]
        || row(sample.cb0, 48) != [0., 0., 0., 1.]
        || !valid_rows(&world)
        || !(0..palette_offset / 16)
            .chain(palette_offset / 16 + 180..logical_size / 16)
            .all(|i| row(sample.cb0, 16 * i).into_iter().all(f32::is_finite))
        || !(8..shadow_end).all(|i| row(sample.cb4, 16 * i).into_iter().all(f32::is_finite))
    {
        return Err(Error::Constants);
    }
    let mut result = crate::captured_pose::Stats {
        stage: sample.stage,
        vertex_count: count as u32,
        used_palette: 0,
        digest: 0xcbf29ce484222325,
        minimum: [f32::INFINITY; 3],
        maximum: [f32::NEG_INFINITY; 3],
    };
    let mut matrices = [[[0.; 4]; 3]; JOINTS];
    let mut read = 0u64;
    for (packed, morph) in sample
        .vb0
        .chunks_exact(STRIDE)
        .zip(sample.vb1.chunks_exact(16))
    {
        let mut blended = [[0.; 4]; 3];
        let mut sum = 0u16;
        // Match the actual VS multiply and add order. Referenced padding rows
        // are still read by the shader, even when their weight is zero.
        for lane in [1, 0, 2, 3] {
            let slot = packed[20 + lane] as usize;
            if slot >= JOINTS {
                return Err(Error::Palette);
            }
            let bit = 1u64 << slot;
            if read & bit == 0 {
                let matrix = transform(sample.cb0, palette_offset + 48 * slot);
                if !matrix.iter().flatten().all(|x| x.is_finite()) {
                    return Err(Error::Constants);
                }
                matrices[slot] = matrix;
                read |= bit;
            }
            let raw = packed[24 + lane];
            if raw == 0 {
                continue;
            }
            if result.used_palette & bit == 0 && !valid_rows(&matrices[slot]) {
                return Err(Error::Constants);
            }
            result.used_palette |= bit;
            sum += u16::from(raw);
            let weight = f32::from(raw) / 255.;
            for (dst, src) in blended
                .iter_mut()
                .flatten()
                .zip(matrices[slot].iter().flatten())
            {
                *dst += *src * weight;
            }
        }
        if !(250..=260).contains(&sum) {
            return Err(Error::Weights);
        }
        if !valid_rows(&blended) {
            return Err(Error::Basis);
        }
        let local = apply(&blended, position(packed) + position(morph), true);
        let world_point = apply(&world, local, true);
        if !world_point.finite() {
            return Err(Error::Position);
        }
        for (axis, value) in [world_point.x, world_point.y, world_point.z]
            .into_iter()
            .enumerate()
        {
            result.minimum[axis] = result.minimum[axis].min(value);
            result.maximum[axis] = result.maximum[axis].max(value);
            for byte in value.to_le_bytes() {
                result.digest = (result.digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
    Ok(result)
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
    fn two_stream_warp_with_moving_morph_and_distinct_shadow_palette() {
        // Direct D3D11 WARP capture using installed stage bytecodes.
        // VB1 contributes (1/8,-1/4,1/16) and a non-neutral normal.
        // cb4's shadow projection translates world points by (2,-1,0).
        let mut scratch = Scratch::new(4).unwrap();
        let mut extra = [0u8; 48];
        for v in extra.chunks_exact_mut(12) {
            v.copy_from_slice(&[0, 4, 0, 248, 0, 2, 0, 0, 155, 100, 128, 0]);
        }
        let mut cb4 = [0; 208];
        for i in 0..4 {
            put(&mut cb4, 32 + 5 * i, 1.);
        }
        put(&mut cb4, 35, 2.);
        put(&mut cb4, 39, -1.);
        let morph = Morph {
            vertices: &extra,
            stride: 12,
            cb4: &cb4,
        };
        for (shader_sha256, shader_bytes, id, cb_size) in [
            (VS992, 4024, 992, 3040),
            (VS900, 1724, 900, 2944),
            (VS931, 1756, 931, 2944),
            (VS902, 3140, 902, 3008),
            (VS933, 3648, 933, 3024),
            (VS967, 3624, 967, 3024),
        ] {
            let shadow = matches!(id, 900 | 931);
            let layout: &[Element<'_>] = if matches!(id, 931 | 933 | 992) {
                &MORPH_TANGENT_LAYOUT
            } else {
                &MORPH_LAYOUT
            };
            let mut f = Fixture::new();
            for scaled in [false, true] {
                if scaled {
                    f.scaled();
                }
                let mut cb0 = [0u8; 3072];
                cb0[..3024].copy_from_slice(&f.cb0);
                if shadow {
                    cb0.copy_within(128..3008, 64);
                }
                let input = Input {
                    shader_sha256,
                    shader_bytes,
                    layout,
                    cb0: &cb0[..if scaled { 3072 } else { cb_size }],
                    ..f.input()
                };
                assert_eq!(scratch.decode(input).unwrap_err(), Error::Stage);
                let pose = scratch.decode_morph(input, morph).unwrap();
                assert_eq!(pose.shader, id);
                let world = if scaled {
                    Vec3::new(4.25, 2.375, 4.25)
                } else {
                    Vec3::new(-0.25, -0.75, 0.0625)
                };
                close(pose.positions[0], world);
                let projection = apply(&transform(&cb4, 128), pose.positions[0], true);
                close(
                    projection,
                    if scaled {
                        Vec3::new(6.25, 1.375, 4.25)
                    } else {
                        Vec3::new(1.75, -1.75, 0.0625)
                    },
                );
                if shadow {
                    assert!(pose.normals.is_empty());
                } else {
                    close(
                        pose.normals[0],
                        if scaled {
                            Vec3::new(0.2018243, 0.2092994, 0.9567971)
                        } else {
                            Vec3::new(0.2092994, -0.2018243, 0.9567971)
                        },
                    );
                }
                if matches!(id, 933 | 992) {
                    close(
                        pose.tangents[0],
                        if scaled {
                            Vec3::new(-0.0000004, 2., 0.0000005)
                        } else {
                            Vec3::new(1., 0.0000001, 0.0000001)
                        },
                    );
                } else {
                    assert!(pose.tangents.is_empty());
                }
            }
        }
    }

    #[test]
    fn actual_cas_vertex_binding_ignores_both_color_channels() {
        let mut f = Fixture::new();
        for row in f.vertices.chunks_exact_mut(STRIDE) {
            row.copy_within(24..36, 20);
            row[32..].copy_from_slice(&[7, 45, 60, 255]);
        }
        let mut extra = [0u8; 64];
        for row in extra.chunks_exact_mut(16) {
            row.copy_from_slice(&[0, 4, 0, 248, 0, 2, 0, 0, 155, 100, 128, 0, 255, 200, 1, 235]);
        }
        let mut cb0 = [0u8; 3072];
        cb0[..3024].copy_from_slice(&f.cb0);
        let mut cb4 = [0; 208];
        for i in 0..4 {
            put(&mut cb4, 32 + 5 * i, 1.);
        }
        let morph = Morph {
            vertices: &extra,
            stride: 16,
            cb4: &cb4,
        };
        let mut scratch = Scratch::new(4).unwrap();
        for (shader_sha256, shader_bytes) in [
            (VS992, 4024),
            (VS933, 3648),
            (VS967, 3624),
            (VS902, 3140),
            (VS900, 1724),
            (VS931, 1756),
        ] {
            if shader_bytes < 2000 {
                cb0[64..2944].copy_from_slice(&f.cb0[128..3008]);
            }
            let input = Input {
                shader_sha256,
                shader_bytes,
                layout: &CAS_LAYOUT,
                cb0: &cb0,
                ..f.input()
            };
            let pose = scratch.decode_morph(input, morph).unwrap();
            close(pose.positions[0], Vec3::new(-0.25, -0.75, 0.0625));
            if !pose.tangents.is_empty() {
                close(pose.tangents[0], Vec3::new(1., 0., 0.));
            }
            if !pose.normals.is_empty() {
                close(pose.normals[0], Vec3::new(0.2092994, -0.2018243, 0.9567971));
            }
            let mut invalid = CAS_LAYOUT;
            invalid[4].offset = 24;
            assert_eq!(
                scratch
                    .decode_morph(
                        Input {
                            layout: &invalid,
                            ..input
                        },
                        morph
                    )
                    .unwrap_err(),
                Error::Layout
            );
            assert_eq!(
                scratch
                    .decode_morph(
                        input,
                        Morph {
                            vertices: &extra[..48],
                            stride: 12,
                            ..morph
                        }
                    )
                    .unwrap_err(),
                Error::Layout
            );
        }
    }

    #[test]
    fn two_stream_controls_reject_silhouette_wrong_slot_and_incomplete_buffers() {
        let f = Fixture::new();
        let mut scratch = Scratch::new(4).unwrap();
        let extra = [0u8; 48];
        let morph = Morph {
            vertices: &extra,
            stride: 12,
            cb4: &[0; 208],
        };
        let input = Input {
            shader_sha256: VS967,
            shader_bytes: 3624,
            layout: &MORPH_LAYOUT,
            ..f.input()
        };
        for (shader_sha256, shader_bytes) in [(VS5634, 3096), (VS658, 2084), (VS924, 3268)] {
            assert_eq!(
                scratch
                    .decode_morph(
                        Input {
                            shader_sha256,
                            shader_bytes,
                            ..input
                        },
                        morph
                    )
                    .unwrap_err(),
                Error::Stage
            );
        }
        let mut wrong = MORPH_LAYOUT;
        wrong[7].slot = 0;
        assert_eq!(
            scratch
                .decode_morph(
                    Input {
                        layout: &wrong,
                        ..input
                    },
                    morph
                )
                .unwrap_err(),
            Error::Layout
        );
        for bad in [
            Morph {
                vertices: &extra[..47],
                ..morph
            },
            Morph {
                stride: 11,
                ..morph
            },
            Morph {
                cb4: &[0; 207],
                ..morph
            },
        ] {
            assert_eq!(scratch.decode_morph(input, bad).unwrap_err(), Error::Extent);
        }
        let mut bad = [0; 208];
        put(&mut bad, 32, f32::INFINITY);
        assert_eq!(
            scratch
                .decode_morph(input, Morph { cb4: &bad, ..morph })
                .unwrap_err(),
            Error::Constants
        );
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
