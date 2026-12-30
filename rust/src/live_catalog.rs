//! Borrowed, versioned EA or separately qualified custom metadata. Build once from configured providers using
//! tools/pack_live_catalog.py. Loading verifies the caller-pinned inventory
//! revision and game, plus the complete record payload. The caller invalidates
//! the cache on provider changes. No package scans, filesystem I/O or actor
//! authorization occur here. Identity, active rig and scalp remain independent.
use crate::profile::{DecodedGeometry, ResourceKey};
const HEADER: usize = 120;
const ROW: usize = 460;
pub type Digest = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Stale,
    Digest,
    Ambiguous,
    Palette,
    Weights,
    Extent,
    Source,
}

#[cfg(windows)]
pub(crate) fn sha256(data: &[u8]) -> Result<Digest, Error> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptHash(
            handle: usize,
            secret: *const u8,
            secret_len: u32,
            data: *const u8,
            len: u32,
            out: *mut u8,
            bytes: u32,
        ) -> i32;
    }
    let mut result = [0u8; 32];
    let n = u32::try_from(data.len()).map_err(|_| Error::Extent)?;
    // SAFETY: SDK BCRYPT_SHA256_ALG_HANDLE, no secret. Both buffers outlive this call.
    let code = unsafe {
        BCryptHash(
            0x41,
            std::ptr::null(),
            0,
            data.as_ptr(),
            n,
            result.as_mut_ptr(),
            32,
        )
    };
    if code < 0 {
        Err(Error::Digest)
    } else {
        Ok(result)
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn sha256(data: &[u8]) -> Result<Digest, Error> {
    #[link(name = "crypto")]
    extern "C" {
        fn SHA256(p: *const u8, len: usize, output: *mut u8) -> *mut u8;
    }
    let mut result = [0; 32];
    // SAFETY: the buffers remain valid until the OpenSSL one-shot routine returns.
    let ptr = unsafe { SHA256(data.as_ptr(), data.len(), result.as_mut_ptr()) };
    if ptr.is_null() {
        Err(Error::Digest)
    } else {
        Ok(result)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn sha256(_: &[u8]) -> Result<Digest, Error> {
    Err(Error::Digest)
}

fn u32_at(row: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(row[i..i + 4].try_into().unwrap())
}
fn fixed<const N: usize>(row: &[u8], i: usize) -> [u8; N] {
    row[i..i + N].try_into().unwrap()
}

#[derive(Debug)]
pub struct Catalog<'a> {
    packed: bool,
    rows: &'a [u8],
}
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    pub mesh: ResourceKey,
    pub geometry_sha256: Digest,
    pub pattern_sha256: Digest,
    pub semantic_sha256: Digest,
    pub vertices: u32,
    pub index_count: u32,
    pub lod_mask: u32,
    pub palette_count: u16,
    slots: &'a [u8],
    bones: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct Binding {
    /// Original GEOM palette index to submitted CB0 matrix slot. 255 = unused.
    pub palette: [u8; 256],
    pub used_palette: u64,
    /// GEOM bone hash by submitted slot. Only masked entries are meaningful.
    pub bone_hashes: [u32; 60],
    vertices: u32,
    palette_count: u16,
    index_count: u32,
}

fn stream_key(index: Digest, vb: &[u8]) -> Result<Digest, Error> {
    if vb.is_empty() || vb.len() % 36 != 0 || vb.len() / 36 > 250_000 {
        return Err(Error::Extent);
    }
    let mut packed = Vec::with_capacity(vb.len() / 36 * 8);
    for v in vb.chunks_exact(36) {
        packed.extend_from_slice(&v[..6]);
    }
    let mut key = [0u8; 96];
    key[..32].copy_from_slice(&index);
    key[32..64].copy_from_slice(&sha256(&packed)?);
    packed.clear();
    let mut labels = [0u8; 60];
    let mut next = 1;
    for v in vb.chunks_exact(36) {
        let mut total = 0u16;
        for i in 0..4 {
            let joint = v[20 + i] as usize;
            if joint >= 60 {
                return Err(Error::Palette);
            }
            let w = v[24 + i];
            if w != 0 && labels[joint] == 0 {
                labels[joint] = next;
                next += 1;
            }
            packed.push(if w == 0 { 0 } else { labels[joint] });
            packed.push(w);
            total += u16::from(w);
        }
        if !(250..=260).contains(&total) {
            return Err(Error::Weights);
        }
    }
    key[64..].copy_from_slice(&sha256(&packed)?);
    sha256(&key)
}

impl<'a> Catalog<'a> {
    pub fn open(
        bytes: &'a [u8],
        game_sha256: Digest,
        content_sha256: Digest,
    ) -> Result<Self, Error> {
        let packed = bytes.starts_with(b"THPCC002");
        if bytes.len() < HEADER
            || (!packed && !matches!(&bytes[..8], b"THPEA001" | b"THPCC001"))
            || u32_at(bytes, 8) != if packed { 2 } else { 1 }
            || u32_at(bytes, 12) != ROW as u32
            || u32_at(bytes, 20) != 2
        {
            return Err(Error::Format);
        }
        let count = u32_at(bytes, 16) as usize;
        let rows = &bytes[HEADER..];
        if count == 0 || count.checked_mul(ROW) != Some(rows.len()) {
            return Err(Error::Extent);
        }
        if game_sha256 == [0; 32]
            || content_sha256 == [0; 32]
            || bytes[24..56] != game_sha256
            || bytes[56..88] != content_sha256
        {
            return Err(Error::Stale);
        }
        if sha256(rows)? != bytes[88..120] {
            return Err(Error::Digest);
        }
        let mut previous = [0; 32];
        for row in rows.chunks_exact(ROW) {
            let key = fixed::<32>(row, 0);
            if key <= previous {
                return Err(Error::Ambiguous);
            }
            previous = key;
            Entry::decode(row)?;
        }
        Ok(Self { rows, packed })
    }

    pub fn len(&self) -> usize {
        self.rows.len() / ROW
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Use the exact accepted whole u16 index range only. The adapter verifies
    /// offset, base vertex, declaration, draw generation and current execution.
    pub fn lookup(
        &self,
        index_sha256: Digest,
        index_count: u32,
        vertices: u32,
    ) -> Option<Entry<'a>> {
        if self.packed {
            return None;
        }
        self.find(index_sha256, index_count, vertices)
    }

    /// Worker-only. V2 custom catalogs require the exact packed bind positions
    /// and ordered weights. A miss never retries the weaker index-only lookup.
    pub fn lookup_stream(
        &self,
        index_sha256: Digest,
        index_count: u32,
        vertices: u32,
        vb0: &[u8],
    ) -> Option<Entry<'a>> {
        if !(1..=250_000).contains(&vertices) || vb0.len() != vertices as usize * 36 {
            return None;
        }
        let key = if self.packed {
            stream_key(index_sha256, vb0).ok()?
        } else {
            index_sha256
        };
        self.find(key, index_count, vertices)
    }

    fn find(&self, index_sha256: Digest, index_count: u32, vertices: u32) -> Option<Entry<'a>> {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let row = &self.rows[mid * ROW..(mid + 1) * ROW];
            match row[..32].cmp(&index_sha256) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    if u32_at(row, 144) != index_count || u32_at(row, 148) != vertices {
                        return None;
                    }
                    return Entry::decode(row).ok();
                }
            }
        }
        None
    }
}

impl<'a> Entry<'a> {
    fn decode(row: &'a [u8]) -> Result<Self, Error> {
        let mesh = ResourceKey {
            kind: u32_at(row, 128),
            group: u32_at(row, 132),
            instance: u64::from_le_bytes(fixed(row, 136)),
        };
        let index_count = u32_at(row, 144);
        let vertices = u32_at(row, 148);
        let lod_mask = u32_at(row, 152);
        let used = u16::from_le_bytes(fixed(row, 156)) as usize;
        let palette_count = u16::from_le_bytes(fixed(row, 158));
        if mesh.kind != 0x015A1849
            || mesh.instance == 0
            || index_count == 0
            || index_count % 3 != 0
            || index_count > 1_500_000
            || !(1..=250_000).contains(&vertices)
            || lod_mask == 0
            || row[32..128]
                .chunks_exact(32)
                .any(|digest| digest == [0; 32])
        {
            return Err(Error::Format);
        }
        if !(1..=60).contains(&used)
            || !(1..=256).contains(&palette_count)
            || used > palette_count as usize
        {
            return Err(Error::Palette);
        }
        let slots = &row[160..160 + used];
        let bones = &row[220..220 + used * 4];
        for (i, &slot) in slots.iter().enumerate() {
            if slot as u16 >= palette_count
                || slots[..i].contains(&slot)
                || bones[..4 * i]
                    .chunks_exact(4)
                    .any(|v| v == &bones[4 * i..4 * i + 4])
            {
                return Err(Error::Palette);
            }
        }
        Ok(Self {
            mesh,
            geometry_sha256: fixed(row, 32),
            pattern_sha256: fixed(row, 64),
            semantic_sha256: fixed(row, 96),
            vertices,
            index_count,
            lod_mask,
            palette_count,
            slots,
            bones,
        })
    }

    /// Convenience helper for one-time worker setup. For recurring checks
    /// supply a preallocated pattern buffer to bind_with_scratch instead.
    pub fn bind(&self, vb0: &[u8], weight_pattern: Digest) -> Result<Binding, Error> {
        if vb0.len() != self.vertices as usize * 36 {
            return Err(Error::Extent);
        }
        self.bind_with_scratch(
            vb0,
            weight_pattern,
            &mut vec![0; self.vertices as usize * 8],
        )
    }

    /// Requires independently verified skin::CAS_LAYOUT. Check every lane
    /// against the ordered, palette-independent SHA-256, then recover the
    /// GEOM -> CB0 permutation from the validated order of first use.
    pub fn bind_with_scratch(
        &self,
        vb0: &[u8],
        weight_pattern: Digest,
        scratch: &mut [u8],
    ) -> Result<Binding, Error> {
        let n = self.vertices as usize;
        if vb0.len() != n * 36 || scratch.len() < n * 8 {
            return Err(Error::Extent);
        }
        if weight_pattern != self.pattern_sha256 {
            return Err(Error::Weights);
        }
        let mut result = Binding {
            palette: [255; 256],
            used_palette: 0,
            bone_hashes: [0; 60],
            vertices: self.vertices,
            palette_count: self.palette_count,
            index_count: self.index_count,
        };
        let mut labels = [0u8; 60];
        let mut next = 0usize;
        for (v, dest) in vb0
            .chunks_exact(36)
            .zip(scratch[..n * 8].chunks_exact_mut(8))
        {
            let mut total = 0u16;
            for i in 0..4 {
                let joint = v[20 + i] as usize;
                let w = v[24 + i];
                total += w as u16;
                dest[i * 2 + 1] = w;
                if w == 0 {
                    dest[i * 2] = 0;
                    continue;
                }
                if joint >= 60 {
                    return Err(Error::Palette);
                }
                if labels[joint] == 0 {
                    let slot = *self.slots.get(next).ok_or(Error::Palette)?;
                    result.palette[slot as usize] = joint as u8;
                    result.used_palette |= 1u64 << joint;
                    result.bone_hashes[joint] = u32_at(self.bones, next * 4);
                    next += 1;
                    labels[joint] = next as u8;
                }
                dest[i * 2] = labels[joint];
            }
            if !(250..=260).contains(&total) {
                return Err(Error::Weights);
            }
        }
        if next != self.slots.len() {
            return Err(Error::Palette);
        }
        if sha256(&scratch[..n * 8])? != weight_pattern {
            return Err(Error::Weights);
        }
        Ok(result)
    }

    pub fn verify_geometry(&self, raw: &[u8]) -> Result<(), Error> {
        if sha256(raw)? != self.geometry_sha256 {
            return Err(Error::Source);
        }
        Ok(())
    }
}

impl Binding {
    /// Independently check decoded source weights, joint hashes and permutation.
    /// The caller pins raw source via Entry::verify_geometry before decoding.
    pub fn verify_source(&self, g: &DecodedGeometry, vb0: &[u8]) -> Result<(), Error> {
        if g.positions.len() != self.vertices as usize
            || g.skin.len() != self.vertices as usize
            || vb0.len() != g.skin.len() * 36
            || g.triangles.len() * 3 != self.index_count as usize
            || g.palette_hashes.len() != self.palette_count as usize
        {
            return Err(Error::Source);
        }
        let mut seen = 0;
        for (v, s) in vb0.chunks_exact(36).zip(&g.skin) {
            for lane in 0..4 {
                let w = v[24 + lane];
                if s.weights[lane] != w as f32 / 255. {
                    return Err(Error::Weights);
                }
                if w == 0 {
                    continue;
                }
                let src = s.palette_indices[lane] as usize;
                let joint = v[20 + lane] as usize;
                if joint >= 60
                    || src >= g.palette_hashes.len()
                    || self.palette[src] as usize != joint
                    || self.bone_hashes[joint] != g.palette_hashes[src]
                {
                    return Err(Error::Palette);
                }
                seen |= 1u64 << joint;
            }
        }
        if seen != self.used_palette {
            return Err(Error::Palette);
        }
        Ok(())
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use crate::profile::{SkinWeights, WeightEncoding};
    fn fixture() -> (Vec<u8>, Vec<u8>, Digest) {
        let pattern = sha256(&[
            1, 200, 2, 55, 0, 0, 0, 0, 2, 255, 0, 0, 0, 0, 0, 0, 1, 255, 0, 0, 0, 0, 0, 0,
        ])
        .unwrap();
        let mut row = vec![0u8; ROW];
        row[0..32].fill(7);
        row[32..64].fill(8);
        row[64..96].copy_from_slice(&pattern);
        row[96..128].fill(9);
        row[128..132].copy_from_slice(&0x015a1849u32.to_le_bytes());
        row[136] = 8;
        row[144] = 3;
        row[148] = 3;
        row[152] = 1;
        row[156] = 2;
        row[158] = 2;
        row[160] = 1;
        row[220] = 19;
        row[224] = 11;
        let mut bytes = vec![0; HEADER];
        bytes[..8].copy_from_slice(b"THPEA001");
        bytes[8] = 1;
        bytes[12..16].copy_from_slice(&(ROW as u32).to_le_bytes());
        bytes[16] = 1;
        bytes[20] = 2;
        bytes[24..56].fill(1);
        bytes[56..88].fill(2);
        bytes[88..120].copy_from_slice(&sha256(&row).unwrap());
        bytes.extend(row);
        let mut v = vec![0u8; 108];
        v[20..28].copy_from_slice(&[17, 9, 20, 22, 200, 55, 0, 0]);
        v[56] = 9;
        v[60] = 255;
        v[92] = 17;
        v[96] = 255;
        (bytes, v, pattern)
    }

    #[test]
    fn exact_slot_permutation_and_ordered_weights() {
        let (data, mut v, pattern) = fixture();
        let catalog = Catalog::open(&data, [1; 32], [2; 32]).unwrap();
        assert_eq!(catalog.len(), 1);
        assert!(catalog.lookup([7; 32], 6, 3).is_none());
        assert!(catalog.lookup([7; 32], 3, 4).is_none());
        assert!(catalog.lookup([8; 32], 3, 3).is_none());
        let entry = catalog.lookup([7; 32], 3, 3).unwrap();
        let binding = entry.bind(&v, pattern).unwrap();
        assert_eq!(&binding.palette[..2], &[9, 17]);
        assert_eq!(binding.used_palette, (1 << 9) | (1 << 17));
        assert_eq!(binding.bone_hashes[17], 19);
        let mut g = DecodedGeometry {
            version: 15,
            shader_hash: 0,
            merge_group: 0,
            sort_order: 0,
            positions: vec![[0.; 3]; 3],
            triangles: vec![[0, 1, 2]],
            palette_hashes: vec![11, 19],
            weight_encoding: Some(WeightEncoding::NormalizedU8),
            skin: vec![
                SkinWeights {
                    palette_indices: [1, 0, 0, 0],
                    weights: [200. / 255., 55. / 255., 0., 0.],
                },
                SkinWeights {
                    palette_indices: [0; 4],
                    weights: [1., 0., 0., 0.],
                },
                SkinWeights {
                    palette_indices: [1; 4],
                    weights: [1., 0., 0., 0.],
                },
            ],
        };
        binding.verify_source(&g, &v).unwrap();
        g.palette_hashes[0] = 20;
        assert_eq!(binding.verify_source(&g, &v), Err(Error::Palette));
        assert_eq!(entry.bind(&v, [0; 32]).unwrap_err(), Error::Weights);
        v[56] = 17; // stale signature cannot hide changed repeated bone
        assert_eq!(entry.bind(&v, pattern).unwrap_err(), Error::Weights);
        v[56] = 9;
        v[24] = 199;
        assert_eq!(entry.bind(&v, pattern).unwrap_err(), Error::Weights);
        v[20] = 60;
        assert_eq!(entry.bind(&v, pattern).unwrap_err(), Error::Palette);
    }
    #[test]
    fn packed_keys_resolve_equal_topology_and_reject_mismatched_streams() {
        let (mut bytes, v, _) = fixture();
        let mut other = v.clone();
        other[36] = 1;
        let index = [7; 32];
        let build = |data: &[u8], id: u64| {
            let mut row = bytes[HEADER..].to_vec();
            row[..32].copy_from_slice(&stream_key(index, data).unwrap());
            row[136..144].copy_from_slice(&id.to_le_bytes());
            row
        };
        let mut rows = [build(&v, 22), build(&other, 23)];
        rows.sort();
        bytes.truncate(HEADER);
        bytes.extend(rows.concat());
        bytes[..8].copy_from_slice(b"THPCC002");
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&2u32.to_le_bytes());
        let digest = sha256(&bytes[HEADER..]).unwrap();
        bytes[88..120].copy_from_slice(&digest);
        let catalog = Catalog::open(&bytes, [1; 32], [2; 32]).unwrap();
        assert!(catalog.lookup(index, 3, 3).is_none());
        for (stream, id) in [(&v, 22), (&other, 23)] {
            assert_eq!(
                catalog
                    .lookup_stream(index, 3, 3, stream)
                    .unwrap()
                    .mesh
                    .instance,
                id
            );
        }
        let mut remapped = v.clone();
        remapped[20] = 8;
        remapped[92] = 8;
        assert_eq!(
            catalog
                .lookup_stream(index, 3, 3, &remapped)
                .unwrap()
                .mesh
                .instance,
            22
        );
        for i in [0, 24, 56, 72] {
            let mut changed = v.clone();
            changed[i] ^= 1;
            assert!(catalog.lookup_stream(index, 3, 3, &changed).is_none());
        }
        assert!(catalog.lookup_stream(index, 3, 3, &v[1..]).is_none());
        assert!(catalog.lookup_stream([9; 32], 3, 3, &v).is_none());
    }

    #[test]
    fn wrong_build_stale_inventory_duplicates_and_corruption_fail_closed() {
        let (mut data, _, _) = fixture();
        assert_eq!(
            Catalog::open(&data, [3; 32], [2; 32]).unwrap_err(),
            Error::Stale
        );
        assert_eq!(
            Catalog::open(&data, [1; 32], [4; 32]).unwrap_err(),
            Error::Stale
        );
        data[HEADER + 130] ^= 1;
        assert_eq!(
            Catalog::open(&data, [1; 32], [2; 32]).unwrap_err(),
            Error::Digest
        );
        data[HEADER + 130] ^= 1;
        data.extend_from_within(HEADER..);
        data[16] = 2;
        let digest = sha256(&data[HEADER..]).unwrap();
        data[88..120].copy_from_slice(&digest);
        assert_eq!(
            Catalog::open(&data, [1; 32], [2; 32]).unwrap_err(),
            Error::Ambiguous
        );
        for len in [0, 8, HEADER - 1, HEADER, HEADER + ROW - 1] {
            assert!(Catalog::open(&data[..len], [1; 32], [2; 32]).is_err());
        }
    }
    #[test]
    #[ignore = "Requires a locally generated private EA catalog"]
    fn private_catalog_full_lookup_readback() {
        let bytes = std::fs::read(std::env::var_os("THP_EA_CATALOG").unwrap()).unwrap();
        let c = Catalog::open(&bytes, fixed(&bytes, 24), fixed(&bytes, 56)).unwrap();
        for row in c.rows.chunks_exact(ROW) {
            let e = c
                .lookup(fixed(row, 0), u32_at(row, 144), u32_at(row, 148))
                .unwrap();
            assert_eq!(e.pattern_sha256, &row[64..96]);
        }
        println!("verified {} unique indexed candidates", c.len());
        // Optional private validation: length-prefixed GEOM bodies arrive
        // from the read-only provider. Nothing is copied to disk. The draw
        // bytes below are a test of arbitrary palette renumbering only.
        if let Ok(expected) = std::env::var("THP_EA_SOURCE_COUNT") {
            use std::io::Read;
            let mut input = std::io::stdin().lock();
            let mut verified = 0;
            for _ in 0..expected.parse::<usize>().unwrap() {
                let mut frame = [0; 4];
                input.read_exact(&mut frame).unwrap();
                let size = u32::from_le_bytes(frame) as usize;
                assert!((1..=128 * 1024 * 1024).contains(&size));
                let mut raw = vec![0; size];
                input.read_exact(&mut raw).unwrap();
                let g = crate::profile::decode_geom_resource(&raw, &Default::default()).unwrap();
                let ids: Vec<u8> = g
                    .triangles
                    .iter()
                    .flatten()
                    .flat_map(|&i| u16::try_from(i).unwrap().to_le_bytes())
                    .collect();
                let entry = c
                    .lookup(
                        sha256(&ids).unwrap(),
                        ids.len() as u32 / 2,
                        g.positions.len() as u32,
                    )
                    .unwrap();
                entry.verify_geometry(&raw).unwrap();
                let mut vb = vec![0; g.skin.len() * 36];
                let mut next = 0;
                let mut permutation = [255u8; 256];
                for (row, source) in vb.chunks_exact_mut(36).zip(&g.skin) {
                    for i in 0..4 {
                        if source.weights[i] > 0. {
                            let k = source.palette_indices[i] as usize;
                            if permutation[k] == 255 {
                                permutation[k] = 59 - next;
                                next += 1;
                            }
                            row[20 + i] = permutation[k];
                            row[24 + i] = (source.weights[i] * 255.).round() as u8;
                        }
                    }
                }
                let b = entry.bind(&vb, entry.pattern_sha256).unwrap();
                assert_eq!(b.palette, permutation);
                b.verify_source(&g, &vb).unwrap();
                verified += g.skin.len();
            }
            println!("source skin records verified with permuted CB0 slots: {verified}");
        }
    }
}
