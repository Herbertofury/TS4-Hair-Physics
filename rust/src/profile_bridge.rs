//! Worker-only preparation for the native guide solver. Retain the validated
//! topology, submitted skin words and derived guide data only. A static mesh
//! map is never a Sim, pose, pass, generation or draw authorization.
use crate::{
    classifier::Config,
    guide_builder::derived_limits,
    instance::follower_links,
    live_catalog::{sha256, Catalog, Digest},
    profile::{
        self, AuthorStyle, DecodedGeometry, ProfileEvidence, ProfileStatus, ProfileStyle, Region,
        RegionEvidence,
    },
    seams,
    solver::Vec3,
};
use std::{collections::BTreeMap, mem::size_of, panic::catch_unwind, slice, sync::Mutex};

const MAX_HANDLES: usize = 128;
const MAX_STORAGE: usize = 256 << 20;
const MAX_RESOURCE: usize = 128 << 20;
const REQUIRED: u32 = 63;
const DIRECT: u32 = 64;

#[derive(Clone, Copy, Debug)]
#[repr(u32)]
enum Error {
    Args = 1,
    Evidence,
    Pin,
    Decode,
    Asset,
    Topology,
    Skin,
    Coverage,
    Capacity,
    Stale,
    Internal,
}
type Result<T> = std::result::Result<T, Error>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    data: *const u8,
    bytes: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Asset {
    kind: u32,
    group: u32,
    instance: u64,
    payload: Span,
    sha256: Digest,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Input {
    abi_bytes: u32,
    evidence: u32,
    lod: u32,
    ib_width: u32,
    casp: Asset,
    geom: Asset,
    rig: Asset,
    scalp: Asset,
    vb0: Span,
    ib: Span,
    regions: Span,
    catalog: Span,
    game_sha256: Digest,
    content_sha256: Digest,
}
#[repr(C)]
pub struct Layout {
    vertices: u32,
    triangles: u32,
    nodes: u32,
    chains: u32,
    indices: *const u32,
    node_vertex: *const u32,
    guide4: *const u32,
    binding4: *const u32,
    links: *const u32,
    skin2: *const u32,
    casp_instance: u64,
    geom_instance: u64,
    used_palette: u64,
    lod: u32,
    max_nodes: u32,
    bone_hashes: [u32; 60],
    palette: [u8; 256],
    geom_group: u32,
    casp_group: u32,
    geom_sha256: Digest,
    rig_sha256: Digest,
    scalp_sha256: Digest,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Input>() == 400 && size_of::<Layout>() == 696);

struct Remap {
    used: u64,
    hashes: [u32; 60],
    palette: [u8; 256],
}
struct Owned {
    triangles: Box<[[u32; 3]]>,
    nodes: Box<[u32]>,
    guides: Box<[[u32; 4]]>,
    bindings: Box<[[u32; 4]]>,
    links: Box<[u32]>,
    skin: Box<[[u32; 2]]>,
    casp: u64,
    geom: u64,
    lod: u32,
    max_nodes: u32,
    remap: Remap,
    geom_group: u32,
    casp_group: u32,
    geom_sha256: Digest,
    rig_sha256: Digest,
    scalp_sha256: Digest,
    origin: [Digest; 3],
}
impl Owned {
    fn bytes(&self) -> usize {
        size_of::<Self>()
            + 12 * self.triangles.len()
            + 4 * self.nodes.len()
            + 16 * self.guides.len()
            + 28 * self.bindings.len()
    }
    fn view(&self) -> Layout {
        Layout {
            vertices: self.bindings.len() as u32,
            triangles: self.triangles.len() as u32,
            nodes: self.nodes.len() as u32,
            chains: self.guides.len() as u32,
            indices: self.triangles.as_ptr().cast(),
            node_vertex: self.nodes.as_ptr(),
            guide4: self.guides.as_ptr().cast(),
            binding4: self.bindings.as_ptr().cast(),
            links: self.links.as_ptr(),
            skin2: self.skin.as_ptr().cast(),
            casp_instance: self.casp,
            geom_instance: self.geom,
            used_palette: self.remap.used,
            lod: self.lod,
            max_nodes: self.max_nodes,
            bone_hashes: self.remap.hashes,
            palette: self.remap.palette,
            geom_group: self.geom_group,
            casp_group: self.casp_group,
            geom_sha256: self.geom_sha256,
            rig_sha256: self.rig_sha256,
            scalp_sha256: self.scalp_sha256,
        }
    }
}

struct Store {
    next: u64,
    bytes: usize,
    layouts: BTreeMap<u64, Owned>,
}
// All pointers in a view target fixed allocations, never BTreeMap entries.
// Only short publication/lookup/removal operations take the worker registry lock.
static STORE: Mutex<Store> = Mutex::new(Store {
    next: 1,
    bytes: 0,
    layouts: BTreeMap::new(),
});

fn address<T>(ptr: *const T, bytes: usize) -> Result<(usize, usize)> {
    if ptr.is_null() || !ptr.is_aligned() || bytes == 0 || bytes > isize::MAX as usize {
        return Err(Error::Args);
    }
    Ok((
        ptr as usize,
        (ptr as usize).checked_add(bytes).ok_or(Error::Args)?,
    ))
}
fn distinct(a: (usize, usize), b: (usize, usize)) -> Result<()> {
    if a.0 < b.1 && b.0 < a.1 {
        return Err(Error::Args);
    }
    Ok(())
}
fn hash(data: &[u8]) -> Result<Digest> {
    sha256(data).map_err(|_| Error::Pin)
}
impl Asset {
    fn key(&self) -> profile::ResourceKey {
        profile::ResourceKey {
            kind: self.kind,
            group: self.group,
            instance: self.instance,
        }
    }
}

// Exact provider lane: only for a separately resolved unambiguous asset.
// Never invoked as a fallback for an EA catalog failure.
fn direct(g: &DecodedGeometry, vb: &[u8]) -> Result<Remap> {
    let mut r = Remap {
        used: 0,
        hashes: [0; 60],
        palette: [255; 256],
    };
    for (s, v) in g.skin.iter().zip(vb.chunks_exact(36)) {
        for i in 0..4 {
            let weight = v[24 + i];
            if s.weights[i] != f32::from(weight) / 255. {
                return Err(Error::Skin);
            }
            if weight == 0 {
                continue;
            }
            let src = s.palette_indices[i] as usize;
            let dst = v[20 + i];
            let bone = *g.palette_hashes.get(src).ok_or(Error::Skin)?;
            if dst >= 60
                || (r.palette[src] != 255 && r.palette[src] != dst)
                || (r.used & (1u64 << dst) != 0 && r.hashes[dst as usize] != bone)
            {
                return Err(Error::Skin);
            }
            r.palette[src] = dst;
            r.hashes[dst as usize] = bone;
            r.used |= 1u64 << dst;
        }
    }
    Ok(r)
}

fn topology(g: &DecodedGeometry, vb: &[u8], ib: &[u8], width: usize) -> Result<()> {
    let n = g.positions.len();
    if n == 0
        || n > 250000
        || n * 36 != vb.len()
        || g.triangles.is_empty()
        || g.triangles.len() > 500000
        || !matches!(width, 2 | 4)
        || g.triangles.len() * 3 * width != ib.len()
    {
        return Err(Error::Topology);
    }
    for (&i, word) in g.triangles.iter().flatten().zip(ib.chunks_exact(width)) {
        let actual = if width == 2 {
            u16::from_le_bytes([word[0], word[1]]) as u32
        } else {
            u32::from_le_bytes(word.try_into().unwrap())
        };
        if actual != i || i as usize >= n {
            return Err(Error::Topology);
        }
    }
    if g.skin.len() != n
        || vb.chunks_exact(36).any(|v| {
            let sum: u16 = v[24..28].iter().map(|&k| k as u16).sum();
            !(250..=260).contains(&sum) || v[20..24].iter().any(|&j| j >= 60)
        })
    {
        return Err(Error::Skin);
    }
    Ok(())
}
fn style(s: ProfileStyle) -> u32 {
    match s {
        ProfileStyle::ShortAnchored => 0,
        ProfileStyle::LongDrape => 1,
        ProfileStyle::CoherentPonytail => 2,
        ProfileStyle::CoherentBraid => 3,
        ProfileStyle::Curled => 4,
        ProfileStyle::AlphaCard => 5,
        ProfileStyle::Loose => 6,
    }
}
unsafe fn prepare(src: *const Input, out: *mut u64) -> Result<Owned> {
    let dest = address(out, size_of::<u64>())?;
    distinct(address(src, size_of::<Input>())?, dest)?;
    // SAFETY: caller guarantees that the complete input remains readable.
    let input = unsafe { src.read() };
    if input.abi_bytes as usize != size_of::<Input>()
        || !matches!(input.ib_width, 2 | 4)
        || input.lod >= 32
    {
        return Err(Error::Args);
    }
    if input.evidence & !DIRECT != REQUIRED
        || input.game_sha256 == [0; 32]
        || input.content_sha256 == [0; 32]
    {
        return Err(Error::Evidence);
    }
    let bytes = |s: Span, limit: usize| -> Result<&[u8]> {
        if s.bytes > limit {
            return Err(Error::Capacity);
        }
        distinct(address(s.data, s.bytes)?, dest)?;
        // SAFETY: sizes, alignment, address overflow and output aliasing were
        // checked. The C caller guarantees that each entire span is readable.
        Ok(unsafe { slice::from_raw_parts(s.data, s.bytes) })
    };
    let asset = |a: Asset, kind: u32| -> Result<&[u8]> {
        if a.kind != kind || a.instance == 0 {
            return Err(Error::Asset);
        }
        let data = bytes(a.payload, MAX_RESOURCE)?;
        if a.sha256 == [0; 32] || hash(data)? != a.sha256 {
            return Err(Error::Pin);
        }
        Ok(data)
    };
    let cfg = Config::default();
    let casp = profile::decode_casp(asset(input.casp, 0x034aeecb)?).map_err(|_| Error::Decode)?;
    let key = input.geom.key();
    let lod = input.lod as u8;
    if !casp.links_hair(lod, key)
        || casp.lods[&lod].iter().filter(|&&k| k == key).count() != 1
        || key == input.scalp.key()
        || input.geom.sha256 == input.scalp.sha256
    {
        return Err(Error::Asset);
    }
    let raw = asset(input.geom, 0x015a1849)?;
    let g = profile::decode_geom_resource(raw, &cfg).map_err(|_| Error::Decode)?;
    let vb = bytes(input.vb0, 250000 * 36)?;
    let ib = bytes(input.ib, 500000 * 3 * 4)?;
    topology(&g, vb, ib, input.ib_width as usize)?;
    let remap = if input.evidence & DIRECT == 0 {
        let catalog = Catalog::open(
            bytes(input.catalog, MAX_RESOURCE)?,
            input.game_sha256,
            input.content_sha256,
        )
        .map_err(|_| Error::Pin)?;
        // Catalog entries are keyed on little-endian u16 triangle order.
        // An equivalent u32 stream is accepted only after exact comparison.
        let index_digest = if input.ib_width == 2 {
            hash(ib)?
        } else {
            let mut packed = Vec::with_capacity(ib.len() / 2);
            for &v in g.triangles.iter().flatten() {
                packed.extend(u16::try_from(v).map_err(|_| Error::Topology)?.to_le_bytes());
            }
            hash(&packed)?
        };
        let entry = catalog
            .lookup_stream(
                index_digest,
                3 * g.triangles.len() as u32,
                g.positions.len() as u32,
                vb,
            )
            .ok_or(Error::Asset)?;
        if entry.mesh != key
            || entry.lod_mask & (1 << lod) == 0
            || entry.geometry_sha256 != input.geom.sha256
        {
            return Err(Error::Asset);
        }
        let b = entry
            .bind(vb, entry.pattern_sha256)
            .map_err(|_| Error::Skin)?;
        b.verify_source(&g, vb).map_err(|_| Error::Skin)?;
        Remap {
            used: b.used_palette,
            hashes: b.bone_hashes,
            palette: b.palette,
        }
    } else {
        if input.catalog.bytes != 0 || !input.catalog.data.is_null() {
            return Err(Error::Evidence);
        }
        direct(&g, vb)?
    };
    if remap.used == 0 {
        return Err(Error::Skin);
    }
    let rig = profile::decode_rig(asset(input.rig, 0x8eaf13de)?).map_err(|_| Error::Decode)?;
    rig.bind_palette(&g).map_err(|_| Error::Skin)?;
    let scalp = profile::decode_geom_resource(asset(input.scalp, 0x015a1849)?, &cfg)
        .map_err(|_| Error::Decode)?;
    let distances =
        profile::scalp_distances(&g.positions, &scalp.positions, &scalp.triangles, true)
            .map_err(|_| Error::Asset)?;
    let per_vertex;
    let regions = if input.regions.bytes == 0 && input.regions.data.is_null() {
        RegionEvidence::VerifiedHairOnly
    } else {
        if input.regions.bytes != g.positions.len() {
            return Err(Error::Evidence);
        }
        per_vertex = bytes(input.regions, 250000)?
            .iter()
            .map(|v| match v {
                0 => Ok(Region::VerifiedHair),
                1 => Ok(Region::ExplicitRigid),
                2 => Ok(Region::ProtectedOther),
                _ => Err(Error::Evidence),
            })
            .collect::<Result<Vec<_>>>()?;
        RegionEvidence::PerVertex(&per_vertex)
    };
    let p = profile::generate_profile(
        &g,
        &distances,
        ProfileEvidence {
            trusted_casp_hair: true,
            exact_rig_binding: true,
            exact_scalp_bind_space: true,
            rig_bones: rig.roles(),
            regions,
            authored_style: if g.shader_hash == 0x5eda9cde {
                AuthorStyle::AlphaCards
            } else {
                AuthorStyle::Unspecified
            },
        },
        cfg,
    );
    if !matches!(p.status, ProfileStatus::Candidate | ProfileStatus::Partial)
        || !p.original_skinning_unchanged
    {
        return Err(Error::Coverage);
    }
    let dominant = if p
        .components
        .iter()
        .any(|c| c.style == ProfileStyle::CoherentPonytail)
    {
        ProfileStyle::CoherentPonytail
    } else {
        p.components
            .iter()
            .max_by_key(|c| c.mobile_vertices)
            .ok_or(Error::Coverage)?
            .style
    };
    let limits = derived_limits(&g, dominant).ok_or(Error::Coverage)?;
    let layout = seams::bindings(&g, &p, limits).map_err(|_| Error::Coverage)?;
    let n = g.positions.len();
    let chains = layout.chains.len();
    let count: usize = layout.chains.iter().map(Vec::len).sum();
    if layout.native_mobile_fallback != 0
        || layout.covered_mobile == 0
        || layout.vertex_bindings.len() != n
        || !(1..=2048).contains(&chains)
        || !(2 * chains..=4096).contains(&count)
    {
        return Err(Error::Coverage);
    }
    let neutral: Vec<_> = g
        .positions
        .iter()
        .map(|&[x, y, z]| Vec3::new(x, -z, y))
        .collect();
    if !layout.sample_native(&neutral, &mut vec![Vec3::ZERO; count]) {
        return Err(Error::Coverage);
    }
    let mut nodes = Vec::with_capacity(count);
    let mut guides = Vec::with_capacity(chains);
    let mut max_nodes = 0;
    for (chain, &kind) in layout.chains.iter().zip(&layout.chain_styles) {
        max_nodes = max_nodes.max(chain.len() as u32);
        guides.push([nodes.len() as u32, chain.len() as u32, style(kind), 0]);
        nodes.extend_from_slice(chain);
    }
    let mut bindings = Vec::with_capacity(n);
    for (i, b) in layout.vertex_bindings.iter().enumerate() {
        if b.guide_a >= count
            || b.guide_b >= count
            || !(0.0..=1.0).contains(&b.mobility)
            || !(0.0..=1.0).contains(&b.blend)
            || (p.anchors[i] != 0 && !b.rigid && b.mobility > 0.)
        {
            return Err(Error::Coverage);
        }
        bindings.push([
            b.guide_a as u32,
            b.guide_b as u32,
            b.blend.to_bits(),
            if b.rigid { 0 } else { b.mobility.to_bits() },
        ]);
    }
    let mut links = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    for (i, &j) in follower_links(&neutral, &layout.vertex_bindings)
        .iter()
        .enumerate()
    {
        if j >= n || seen[j] || bindings[i] != bindings[j] {
            return Err(Error::Coverage);
        }
        seen[j] = true;
        links.push(u32::try_from(j).map_err(|_| Error::Capacity)?);
    }
    let skin = vb
        .chunks_exact(36)
        .map(|row| {
            [
                u32::from_le_bytes(row[20..24].try_into().unwrap()),
                u32::from_le_bytes(row[24..28].try_into().unwrap()),
            ]
        })
        .collect();
    Ok(Owned {
        triangles: g.triangles.into_boxed_slice(),
        nodes: nodes.into_boxed_slice(),
        guides: guides.into_boxed_slice(),
        bindings: bindings.into_boxed_slice(),
        links: links.into_boxed_slice(),
        skin,
        casp: input.casp.instance,
        geom: input.geom.instance,
        lod: input.lod,
        max_nodes,
        remap,
        geom_group: input.geom.group,
        casp_group: input.casp.group,
        geom_sha256: input.geom.sha256,
        rig_sha256: input.rig.sha256,
        scalp_sha256: input.scalp.sha256,
        origin: [input.casp.sha256, input.game_sha256, input.content_sha256],
    })
}

fn status(f: impl FnOnce() -> Result<()> + std::panic::UnwindSafe) -> u32 {
    match catch_unwind(f) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => e as u32,
        Err(_) => Error::Internal as u32,
    }
}

/// # Safety
/// Input and every borrowed range must be valid and immutable throughout
/// preparation. The handle output must be writable, aligned and separate.
#[no_mangle]
pub unsafe extern "C" fn thp_profile_prepare_v1(input: *const Input, out: *mut u64) -> u32 {
    status(|| {
        // SAFETY: follows the caller contract above.
        let layout = unsafe { prepare(input, out) }?;
        let mut store = STORE.lock().map_err(|_| Error::Internal)?;
        let size = layout.bytes();
        if store.layouts.len() >= MAX_HANDLES || size > MAX_STORAGE - store.bytes {
            return Err(Error::Capacity);
        }
        let id = store.next;
        store.next = id.checked_add(1).ok_or(Error::Capacity)?;
        store.layouts.insert(id, layout);
        store.bytes += size;
        // SAFETY: checked prior to allocating or publishing a handle.
        unsafe { out.write(id) };
        Ok(())
    })
}
/// # Safety
/// Output must be writable and distinct from layout storage. The caller
/// serializes release against every outstanding read of the returned pointers.
#[no_mangle]
pub unsafe extern "C" fn thp_profile_view_v1(handle: u64, out: *mut Layout) -> u32 {
    status(|| {
        address(out, size_of::<Layout>())?;
        let store = STORE.lock().map_err(|_| Error::Internal)?;
        let owned = store.layouts.get(&handle).ok_or(Error::Stale)?;
        // SAFETY: output length and alignment checked; caller owns its lifetime.
        unsafe { out.write(owned.view()) };
        Ok(())
    })
}
/// Copy the CASP, game and provider pins at provisioning time. The frame
/// path compares this value without touching the worker profile lock.
/// # Safety
/// Output must cover 96 distinct writable bytes.
#[no_mangle]
pub unsafe extern "C" fn thp_profile_origin_v1(handle: u64, out: *mut [Digest; 3]) -> u32 {
    status(|| {
        address(out, 96)?;
        let store = STORE.lock().map_err(|_| Error::Internal)?;
        let owned = store.layouts.get(&handle).ok_or(Error::Stale)?;
        unsafe { out.write(owned.origin) };
        Ok(())
    })
}
/// Invalidate exactly one profile after the final worker/GPU upload read.
#[no_mangle]
pub extern "C" fn thp_profile_release_v1(handle: u64) -> u32 {
    status(|| {
        let mut store = STORE.lock().map_err(|_| Error::Internal)?;
        let old = store.layouts.remove(&handle).ok_or(Error::Stale)?;
        store.bytes -= old.bytes();
        drop(store);
        drop(old);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, mem::MaybeUninit, ptr};
    fn span(data: &[u8]) -> Span {
        Span {
            data: if data.is_empty() {
                ptr::null()
            } else {
                data.as_ptr()
            },
            bytes: data.len(),
        }
    }
    fn frame(data: &[u8]) -> Asset {
        let payload = &data[24..];
        Asset {
            kind: u32::from_le_bytes(data[8..12].try_into().unwrap()),
            group: u32::from_le_bytes(data[12..16].try_into().unwrap()),
            instance: u64::from_le_bytes(data[16..24].try_into().unwrap()),
            payload: span(payload),
            sha256: hash(payload).unwrap(),
        }
    }
    #[test]
    fn handles_and_extents_fail_closed() {
        let mut out = MaybeUninit::<Layout>::uninit();
        let mut id = 19;
        assert_eq!(unsafe { thp_profile_prepare_v1(ptr::null(), &mut id) }, 1);
        assert_eq!(id, 19);
        assert_eq!(unsafe { thp_profile_view_v1(0, out.as_mut_ptr()) }, 10);
        assert_eq!(thp_profile_release_v1(0), 10);
        // Zero-initialization is valid for the POD fields. No resources exist.
        let mut call: Input = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { thp_profile_prepare_v1(&call, &mut id) }, 1);
        call.abi_bytes = size_of::<Input>() as u32;
        call.ib_width = 2;
        assert_eq!(unsafe { thp_profile_prepare_v1(&call, &mut id) }, 2);
        assert_eq!(id, 19);
    }

    #[test]
    fn remap_requires_an_exact_bijection() {
        use profile::SkinWeights;
        let g = DecodedGeometry {
            version: 15,
            shader_hash: 0,
            merge_group: 0,
            sort_order: 0,
            positions: vec![[0.; 3]; 3],
            triangles: vec![[0, 1, 2]],
            palette_hashes: vec![11, 19],
            weight_encoding: Some(profile::WeightEncoding::NormalizedU8),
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
        let mut vb = vec![0u8; 108];
        vb[20..28].copy_from_slice(&[17, 9, 20, 22, 200, 55, 0, 0]);
        vb[56] = 9;
        vb[60] = 255;
        vb[92] = 17;
        vb[96] = 255;
        topology(&g, &vb, &[0, 0, 1, 0, 2, 0], 2).unwrap();
        topology(&g, &vb, &[0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0], 4).unwrap();
        assert!(topology(&g, &vb, &[0, 0, 2, 0, 1, 0], 2).is_err());
        assert_eq!(direct(&g, &vb).unwrap().used, (1 << 9) | (1 << 17));
        vb[56] = 8;
        assert!(direct(&g, &vb).is_err());
        vb[56] = 17;
        vb[21] = 17;
        assert!(direct(&g, &vb).is_err());
        vb[56] = 9;
        vb[21] = 9;
        vb[24] = 199;
        assert!(direct(&g, &vb).is_err());
    }

    /// Stream ea.samples RIG + SCAL, then seven EA and five cc.prepare
    /// CASP/GEOM pairs. Test-only VB0 skin and IB are derived from the
    /// selected sources with nonidentity palette numbering, not a game draw.
    #[test]
    #[ignore = "requires private neutral fixture frames and catalog"]
    fn private_profile_bridge() {
        run_matrix(
            Callbacks {
                prepare: thp_profile_prepare_v1,
                view: thp_profile_view_v1,
                release: thp_profile_release_v1,
                packaged: false,
                scene: None,
            },
            std::io::stdin().lock(),
        );
    }

    type Prepare = unsafe extern "C" fn(*const Input, *mut u64) -> u32;
    type View = unsafe extern "C" fn(u64, *mut Layout) -> u32;
    type Release = unsafe extern "C" fn(u64) -> u32;
    type SceneFn = unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
        *const Input,
        *const f32,
        *const u8,
        usize,
    ) -> i32;
    struct SceneCall {
        image: *mut std::ffi::c_void,
        getter: *mut std::ffi::c_void,
        run: SceneFn,
        shader: Vec<u8>,
        custom: Vec<u8>,
    }
    struct Callbacks {
        prepare: Prepare,
        view: View,
        release: Release,
        packaged: bool,
        scene: Option<SceneCall>,
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    #[ignore = "requires pinned package, helper and verified private neutral mesh stream"]
    fn packaged_profile_bridge() {
        use std::{env, ffi::c_void, mem::transmute};
        let mut stream = Vec::new();
        std::io::stdin()
            .lock()
            .take((MAX_RESOURCE + 1) as u64)
            .read_to_end(&mut stream)
            .unwrap();
        assert!(stream.len() <= MAX_RESOURCE);
        assert_eq!(
            hex(hash(&stream).unwrap()),
            env::var("THP_GUIDE_STREAM_SHA256").unwrap()
        );
        super::super::gpu_stream_test::with_packaged_profiles(
            |[prepare, view, release], [image, getter, scene_fn]| {
                let scene = if env::var("THP_GUIDE_SCENE").as_deref() == Ok("1") {
                    assert!(!scene_fn.is_null() && !image.is_null() && !getter.is_null());
                    let mut shader: Vec<_> = stream.drain(..4024).collect();
                    assert_eq!(
                        hex(hash(&shader).unwrap()),
                        "06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0"
                    );
                    if env::var("THP_GUIDE_SHADOW_FIRST").as_deref() == Ok("1") {
                        assert_eq!(
                            hex(hash(&stream[..1756]).unwrap()),
                            "730aa2d7b0ae6ce5e3f35c412f79b216606fd0024112a3bbf521584fe08025d4"
                        );
                        shader.extend(stream.drain(..1756));
                    }
                    let n = u32::from_le_bytes(stream[..4].try_into().unwrap()) as usize;
                    assert!((120..=64 * 1024 * 1024).contains(&n) && n <= stream.len() - 4);
                    let custom = stream[4..4 + n].to_vec();
                    stream.drain(..4 + n);
                    assert_eq!(&custom[..8], b"THPCC002");
                    assert_eq!(
                        hex(hash(&custom).unwrap()),
                        env::var("THP_CC_CATALOG_SHA256").unwrap()
                    );
                    // SAFETY: ABI exported by the digest-checked WARP test helper.
                    Some(SceneCall {
                        image,
                        getter,
                        shader,
                        custom,
                        run: unsafe { transmute::<*mut c_void, SceneFn>(scene_fn) },
                    })
                } else {
                    None
                };
                // SAFETY: validated non-null callbacks from the pinned module's
                // EngineApi. Their C signatures and layouts match profile_bridge.h.
                let api = unsafe {
                    Callbacks {
                        prepare: transmute::<*mut c_void, Prepare>(prepare),
                        view: transmute::<*mut c_void, View>(view),
                        release: transmute::<*mut c_void, Release>(release),
                        packaged: true,
                        scene,
                    }
                };
                run_matrix(api, stream.as_slice())
            },
        );
    }

    fn hex(digest: Digest) -> String {
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn validate_layout(view: &Layout, source: &DecodedGeometry, slots: &[u8; 256]) {
        let vertices = source.positions.len();
        assert_eq!(view.vertices as usize, vertices);
        assert!((1..=2048).contains(&view.chains));
        assert!((2 * view.chains..=4096).contains(&view.nodes));
        let mut mask = 0u64;
        for (i, &slot) in slots.iter().enumerate() {
            if slot == 255 {
                continue;
            }
            assert!(slot < 60 && mask & (1 << slot) == 0);
            assert_eq!(view.bone_hashes[slot as usize], source.palette_hashes[i]);
            mask |= 1 << slot;
        }
        assert_eq!(view.used_palette, mask);
        for p in [view.guide4, view.node_vertex, view.binding4, view.links] {
            assert!(!p.is_null() && p.is_aligned());
        }
        // SAFETY: bounds were checked above. The selected pinned API owns
        // these arrays until our release call, including all linked records.
        let (guides, nodes, bindings, links) = unsafe {
            (
                slice::from_raw_parts(view.guide4, 4 * view.chains as usize),
                slice::from_raw_parts(view.node_vertex, view.nodes as usize),
                slice::from_raw_parts(view.binding4, 4 * vertices),
                slice::from_raw_parts(view.links, vertices),
            )
        };
        assert!(nodes.iter().all(|&v| v < view.vertices));
        let mut offset = 0;
        let mut longest = 0;
        for row in guides.chunks_exact(4) {
            assert_eq!(row[0], offset);
            assert!((2..=128).contains(&row[1]) && row[2] <= 6 && row[3] == 0);
            longest = longest.max(row[1]);
            let chain = &nodes[offset as usize..(offset + row[1]) as usize];
            assert_eq!(bindings[4 * chain[0] as usize + 3], 0);
            assert!(chain[1..]
                .iter()
                .all(|&v| f32::from_bits(bindings[4 * v as usize + 3]) > 0.));
            offset += row[1];
        }
        assert_eq!(offset, view.nodes);
        assert_eq!(longest, view.max_nodes);
        let mut seen = vec![false; vertices];
        for (row, &link) in bindings.chunks_exact(4).zip(links) {
            assert!(row[0] < view.nodes && row[1] < view.nodes);
            assert!(row[2..]
                .iter()
                .all(|&w| (0.0..=1.).contains(&f32::from_bits(w))));
            let j = link as usize;
            assert!(j < vertices && !seen[j] && row == &bindings[j * 4..j * 4 + 4]);
            seen[j] = true;
        }
    }

    fn run_matrix(api: Callbacks, mut stream: impl Read) {
        let catalog = std::fs::read(std::env::var_os("THP_EA_CATALOG").unwrap()).unwrap();
        assert!((120..=MAX_RESOURCE).contains(&catalog.len()));
        let game_sha256 = catalog[24..56].try_into().unwrap();
        let content_sha256 = catalog[56..88].try_into().unwrap();
        if api.packaged {
            assert_eq!(
                hex(hash(&catalog).unwrap()),
                std::env::var("THP_PROFILE_CATALOG_SHA256").unwrap()
            );
            assert_eq!(
                hex(game_sha256),
                std::env::var("THP_GUIDE_PACKAGE_GAME").unwrap()
            );
        }
        let mut read = |tag: &[u8; 4]| {
            let mut header = [0; 8];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..4], tag);
            let n = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
            assert!((17..=MAX_RESOURCE).contains(&n));
            let mut data = vec![0; n + 8];
            data[..8].copy_from_slice(&header);
            stream.read_exact(&mut data[8..]).unwrap();
            data
        };
        let rig = read(b"RIG ");
        let scalp = read(b"SCAL");
        for ordinal in 0..12 {
            let casp = read(b"CASP");
            let geom = read(b"GEOM");
            let g = profile::decode_geom_resource(&geom[24..], &Config::default()).unwrap();
            let mut vb = vec![0; g.skin.len() * 36];
            let mut slots = [255; 256];
            let mut next = 0u8;
            for (i, source) in g.skin.iter().enumerate() {
                let vertex = &mut vb[i * 36..][..36];
                let [x, y, z] = g.positions[i];
                for (k, value) in [x, -z, y].iter().enumerate() {
                    let fixed = (value * 8192f32).round_ties_even();
                    assert!(fixed.abs() <= 32767.);
                    vertex[2 * k..2 * k + 2].copy_from_slice(&(fixed as i16).to_le_bytes());
                }
                for j in 0..4 {
                    let w = source.weights[j];
                    if w == 0. {
                        vertex[20 + j] = 2;
                        continue;
                    }
                    let k = source.palette_indices[j] as usize;
                    if slots[k] == 255 {
                        slots[k] = 59 - next;
                        next += 1;
                    }
                    vertex[20 + j] = slots[k];
                    vertex[24 + j] = (w * 255.).round() as u8;
                }
            }
            let width = if ordinal % 2 == 0 { 2usize } else { 4 };
            let mut ib = Vec::new();
            for i in g.triangles.iter().flatten() {
                ib.extend(&i.to_le_bytes()[..width]);
            }
            let ea = ordinal < 7;
            let input = Input {
                abi_bytes: size_of::<Input>() as u32,
                evidence: if ea { REQUIRED } else { REQUIRED | DIRECT },
                lod: 0,
                ib_width: width as u32,
                casp: frame(&casp),
                geom: frame(&geom),
                rig: frame(&rig),
                scalp: frame(&scalp),
                vb0: span(&vb),
                ib: span(&ib),
                regions: span(&[]),
                catalog: span(if ea { &catalog } else { &[] }),
                game_sha256,
                content_sha256,
            };
            let mut id = 0;
            assert_eq!(
                unsafe { (api.prepare)(&input, &mut id) },
                0,
                "case {ordinal}"
            );
            assert_ne!(id, 0);
            if !api.packaged {
                let mut origin = [[0u8; 32]; 3];
                assert_eq!(unsafe { thp_profile_origin_v1(id, &mut origin) }, 0);
                assert_eq!(
                    origin,
                    [input.casp.sha256, input.game_sha256, input.content_sha256]
                );
            }
            let mut raw = MaybeUninit::<Layout>::uninit();
            assert_eq!(unsafe { (api.view)(id, raw.as_mut_ptr()) }, 0);
            let view = unsafe { raw.assume_init_ref() };
            assert_eq!(view.lod, input.lod);
            assert_eq!(view.casp_instance, input.casp.instance);
            assert_eq!(view.geom_instance, input.geom.instance);
            assert_eq!(view.casp_group, input.casp.group);
            assert_eq!(view.geom_group, input.geom.group);
            assert_eq!(view.geom_sha256, input.geom.sha256);
            assert_eq!(view.rig_sha256, input.rig.sha256);
            assert_eq!(view.scalp_sha256, input.scalp.sha256);
            assert_eq!(view.palette, slots);
            assert_eq!(view.vertices as usize, g.positions.len());
            assert_eq!(view.triangles as usize, g.triangles.len());
            assert!(!view.indices.is_null() && !view.skin2.is_null());
            assert!(
                unsafe { slice::from_raw_parts(view.indices, 3 * g.triangles.len()) }
                    == g.triangles.as_flattened(),
                "source triangle order changed"
            );
            let skin = unsafe { slice::from_raw_parts(view.skin2.cast::<u8>(), vb.len() / 36 * 8) };
            for (s, v) in skin.chunks_exact(8).zip(vb.chunks_exact(36)) {
                assert!(s == &v[20..28], "packed joint or weight mismatch");
            }
            validate_layout(view, &g, &slots);
            if let Some(scene) = api.scene.as_ref() {
                // The scene verifier currently qualifies whole 16-bit draws.
                // Keep the independent width-4 profile regression above.
                let ib16: Vec<u8> = g
                    .triangles
                    .iter()
                    .flatten()
                    .flat_map(|i| u16::try_from(*i).unwrap().to_le_bytes())
                    .collect();
                let selected = if ea { &catalog } else { &scene.custom };
                let render = Input {
                    evidence: REQUIRED,
                    catalog: span(selected),
                    content_sha256: selected[56..88].try_into().unwrap(),
                    ib_width: 2,
                    ib: span(&ib16),
                    ..input
                };
                let xyz: Vec<[f32; 3]> = g.positions.iter().map(|&[x, y, z]| [x, -z, y]).collect();
                // SAFETY: synchronous, all live spans and both DLLs are
                // retained until the command list and comparison complete.
                let rc = unsafe {
                    (scene.run)(
                        scene.image,
                        scene.getter,
                        &render,
                        xyz.as_ptr().cast(),
                        scene.shader.as_ptr(),
                        scene.shader.len(),
                    )
                };
                println!("THP_SCENE ordinal={ordinal} rc={rc}");
                assert_eq!(rc, 0);
            }
            println!(
                "case={ordinal} vertices={} triangles={} nodes={} chains={} max_nodes={}",
                view.vertices, view.triangles, view.nodes, view.chains, view.max_nodes
            );
            assert_eq!(unsafe { (api.release)(id) }, 0);
            assert_eq!(unsafe { (api.view)(id, raw.as_mut_ptr()) }, 10);
            assert_eq!(unsafe { (api.release)(id) }, 10);
            let reject = |call: Input, code: u32| {
                let mut sentinel = 987;
                assert_eq!(unsafe { (api.prepare)(&call, &mut sentinel) }, code);
                assert_eq!(sentinel, 987);
            };
            reject(
                Input {
                    evidence: 0,
                    ..input
                },
                2,
            );
            reject(
                Input {
                    rig: Asset {
                        sha256: [0; 32],
                        ..input.rig
                    },
                    ..input
                },
                3,
            );
            reject(
                Input {
                    geom: Asset {
                        instance: 0,
                        ..input.geom
                    },
                    ..input
                },
                5,
            );
            if ea {
                reject(
                    Input {
                        content_sha256: [0; 32],
                        ..input
                    },
                    2,
                );
            }
            let mut wrong = ib.clone();
            wrong[0] ^= 1;
            reject(
                Input {
                    ib: span(&wrong),
                    ..input
                },
                6,
            );
            let mut bad = vb.clone();
            bad[24] ^= 1;
            reject(
                Input {
                    vb0: span(&bad),
                    ..input
                },
                7,
            );
            if api.packaged {
                println!("THP_PROFILE_CASE ordinal={ordinal} route=engine_v1 ib_width={width} checks={} stale=2 released=1",if ea {6}else{5});
            }
        }
        assert_eq!(stream.read(&mut [0]).unwrap(), 0);
    }
}
