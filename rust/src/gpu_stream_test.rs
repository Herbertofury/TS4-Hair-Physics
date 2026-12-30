//! Detached, test-only D3D11 WARP integration. No public export, file-based
//! mesh fixture, game launch, draw interception or runtime registration.
#![cfg(all(windows, target_pointer_width = "64"))]
use crate::{
    classifier::Config,
    guide_builder::derived_limits,
    profile::{
        decode_geom_resource, decode_rig, generate_profile, scalp_distances, AuthorStyle,
        ProfileEvidence, ProfileStyle, RegionEvidence,
    },
    seams,
};
use std::{
    env,
    ffi::{c_char, c_void},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr,
};

type CheckMesh = unsafe extern "C" fn(
    ordinal: u32,
    vertices: u32,
    triangles: u32,
    nodes: u32,
    chains: u32,
    positions4: *const f32,
    indices: *const u32,
    node_vertices: *const u32,
    guide4: *const u32,
    bindings4: *const u32,
    links: *const u32,
) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(path: *const u16, reserved: *mut c_void, flags: u32) -> *mut c_void;
    fn GetModuleFileNameW(module: *mut c_void, path: *mut u16, size: u32) -> u32;
    fn GetProcAddress(module: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptHash(
        algorithm: usize,
        secret: *const u8,
        secret_length: u32,
        input: *const u8,
        length: u32,
        output: *mut u8,
        output_length: u32,
    ) -> i32;
}

fn digest(bytes: &[u8]) -> String {
    let mut result = [0u8; 32];
    let n = u32::try_from(bytes.len()).unwrap();
    // SAFETY: SDK BCRYPT_SHA256_ALG_HANDLE. Both byte ranges are valid
    // for the whole synchronous call and do not overlap.
    let status = unsafe {
        BCryptHash(
            0x41,
            ptr::null(),
            0,
            bytes.as_ptr(),
            n,
            result.as_mut_ptr(),
            32,
        )
    };
    assert_eq!(status, 0);
    result.iter().map(|b| format!("{b:02x}")).collect()
}

struct Loaded {
    module: *mut c_void,
    // Keep writes, rename and deletion denied until after unload.
    _held: File,
}
impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: this test owns a successful LoadLibraryExW reference.
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

fn reject_links(path: &Path) {
    for component in path.ancestors() {
        let meta = fs::symlink_metadata(component).unwrap();
        assert_eq!(meta.file_attributes() & 0x400, 0, "linked WARP path");
    }
}

impl Loaded {
    fn open() -> Self {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let expected = manifest
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("generated/guide-warp/Release/guide_warp.dll");
        reject_links(&expected);
        let supplied =
            PathBuf::from(env::var_os("THP_GUIDE_WARP").expect("missing explicit WARP library"));
        assert!(supplied.is_absolute());
        reject_links(&supplied);
        let path = expected.canonicalize().unwrap();
        assert_eq!(
            supplied.canonicalize().unwrap(),
            path,
            "unexpected WARP library path"
        );
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let metadata = file.metadata().unwrap();
        assert!(metadata.is_file() && (1..=128 * 1024 * 1024).contains(&metadata.len()));
        let mut raw = Vec::with_capacity(metadata.len() as usize);
        file.read_to_end(&mut raw).unwrap();
        let pin = env::var("THP_GUIDE_WARP_SHA256").expect("missing explicit WARP digest");
        assert_eq!(
            digest(&raw),
            pin.to_ascii_lowercase(),
            "WARP library pin mismatch"
        );
        drop(raw);
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: absolute, NUL-terminated path to the pinned project library.
        // Dependencies may resolve only from the Windows system directory.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), 0x800) };
        assert!(
            !module.is_null(),
            "WARP load error: {}",
            io::Error::last_os_error()
        );
        let loaded = Self {
            module,
            _held: file,
        };
        let mut resolved = vec![0u16; 32768];
        // SAFETY: the loaded module is held throughout and storage is writable.
        let n = unsafe { GetModuleFileNameW(module, resolved.as_mut_ptr(), resolved.len() as u32) }
            as usize;
        assert!(n > 0 && n < resolved.len());
        let actual = PathBuf::from(std::ffi::OsString::from_wide(&resolved[..n]));
        assert_eq!(
            actual.canonicalize().unwrap(),
            path,
            "unexpected loaded image"
        );
        loaded
    }
    fn check_mesh(&self) -> CheckMesh {
        // SAFETY: the pinned project fixture exports this exact C interface.
        let function = unsafe { GetProcAddress(self.module, c"check_mesh".as_ptr()) };
        assert!(!function.is_null(), "check_mesh missing");
        unsafe { std::mem::transmute::<*mut c_void, CheckMesh>(function) }
    }
}

fn style_id(style: ProfileStyle) -> u32 {
    match style {
        ProfileStyle::ShortAnchored => 0,
        ProfileStyle::LongDrape => 1,
        ProfileStyle::CoherentPonytail => 2,
        ProfileStyle::CoherentBraid => 3,
        ProfileStyle::Curled => 4,
        ProfileStyle::AlphaCard => 5,
        ProfileStyle::Loose => 6,
    }
}

fn read_frame<'a>(stream: &mut &'a [u8]) -> &'a [u8] {
    let (prefix, tail) = stream.split_at_checked(4).expect("truncated length");
    let n = u32::from_le_bytes(prefix.try_into().unwrap()) as usize;
    assert!((1..=128 * 1024 * 1024).contains(&n));
    let (payload, next) = tail.split_at_checked(n).expect("truncated mesh frame");
    *stream = next;
    payload
}

#[test]
#[ignore = "requires pinned project WARP test DLL and private EA/CC stream"]
fn private_gpu_stream() {
    let mut payload = Vec::new();
    io::stdin()
        .lock()
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut payload)
        .unwrap();
    assert!(payload.len() <= 128 * 1024 * 1024);
    assert_eq!(
        digest(&payload),
        env::var("THP_GUIDE_STREAM_SHA256").expect("missing fixture digest")
    );
    let mut stream = payload.as_slice();
    let cfg = Config::default();
    let rig = decode_rig(read_frame(&mut stream)).unwrap();
    let head = decode_geom_resource(read_frame(&mut stream), &cfg).unwrap();
    let library = Loaded::open();
    let check = library.check_mesh();
    let mut failures = 0;
    for ordinal in 0..12 {
        let g = decode_geom_resource(read_frame(&mut stream), &cfg).unwrap();
        rig.bind_palette(&g).unwrap();
        let distances =
            scalp_distances(&g.positions, &head.positions, &head.triangles, true).unwrap();
        let p = generate_profile(
            &g,
            &distances,
            ProfileEvidence {
                trusted_casp_hair: true,
                exact_rig_binding: true,
                exact_scalp_bind_space: true,
                rig_bones: rig.roles(),
                regions: RegionEvidence::VerifiedHairOnly,
                authored_style: if g.shader_hash == 0x5eda9cde {
                    AuthorStyle::AlphaCards
                } else {
                    AuthorStyle::Unspecified
                },
            },
            cfg,
        );
        let style = if p
            .components
            .iter()
            .any(|c| c.style == ProfileStyle::CoherentPonytail)
        {
            ProfileStyle::CoherentPonytail
        } else {
            p.components
                .iter()
                .max_by_key(|c| c.mobile_vertices)
                .unwrap()
                .style
        };
        let layout = seams::bindings(&g, &p, derived_limits(&g, style).unwrap()).unwrap();
        assert_eq!(layout.native_mobile_fallback, 0);
        assert!(layout.covered_mobile > 0);
        let positions: Vec<[f32; 4]> = g
            .positions
            .iter()
            .map(|&[x, y, z]| [x, -z, y, 1.])
            .collect();
        let vertices = positions.len();
        let triangles = g.triangles.len();
        assert!(
            triangles > 0
                && g.triangles
                    .iter()
                    .flatten()
                    .all(|&v| (v as usize) < vertices)
        );
        let count = layout.chains.len();
        assert!(count > 0 && count == layout.roots.len() && count == layout.chain_styles.len());
        let mut nodes = Vec::new();
        let mut guides = Vec::with_capacity(count);
        let mut max_nodes = 0;
        for (i, chain) in layout.chains.iter().enumerate() {
            assert_eq!(nodes.len(), layout.roots[i]);
            assert!((2..=128).contains(&chain.len()));
            assert!(chain.iter().all(|&v| (v as usize) < vertices));
            guides.push([
                nodes.len() as u32,
                chain.len() as u32,
                style_id(layout.chain_styles[i]),
                0,
            ]);
            nodes.extend_from_slice(chain);
            max_nodes = max_nodes.max(chain.len());
        }
        assert!((2..=4096).contains(&nodes.len()));
        assert_eq!(layout.vertex_bindings.len(), vertices);
        let neutral: Vec<_> = positions
            .iter()
            .map(|&[x, y, z, _]| crate::solver::Vec3::new(x, y, z))
            .collect();
        let links: Vec<u32> = crate::instance::follower_links(&neutral, &layout.vertex_bindings)
            .iter()
            .map(|&i| {
                assert!(i < vertices);
                u32::try_from(i).expect("follower link overflow")
            })
            .collect();
        assert_eq!(links.len(), vertices);
        let bindings: Vec<[u32; 4]> = layout
            .vertex_bindings
            .iter()
            .map(|b| {
                assert!(b.guide_a < nodes.len() && b.guide_b < nodes.len());
                assert!((0.0..=1.0).contains(&b.blend) && (0.0..=1.0).contains(&b.mobility));
                [
                    b.guide_a as u32,
                    b.guide_b as u32,
                    b.blend.to_bits(),
                    if b.rigid { 0 } else { b.mobility.to_bits() },
                ]
            })
            .collect();
        // SAFETY: all arrays are contiguous, count-checked, in-bounds and
        // immutable for this synchronous call. No pointers survive the call.
        let rc = unsafe {
            check(
                ordinal,
                vertices as u32,
                triangles as u32,
                nodes.len() as u32,
                count as u32,
                positions.as_ptr().cast(),
                g.triangles.as_ptr().cast(),
                nodes.as_ptr(),
                guides.as_ptr().cast(),
                bindings.as_ptr().cast(),
                links.as_ptr(),
            )
        };
        println!("THP_GPU_CASE ordinal={ordinal} vertices={vertices} triangles={triangles} nodes={} chains={count} max_nodes={max_nodes} rc={rc}",nodes.len());
        if rc != 0 {
            failures += 1;
        }
    }
    assert!(stream.is_empty(), "extra private frame");
    assert_eq!(failures, 0);
}
