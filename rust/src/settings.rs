//! Versioned, profile-local controls. Rendering never waits for profile I/O.
//! IDs are qualified stable Sim/style IDs. Zero is a wildcard, never a guessed ID.
use crate::solver::{Config, StylePhysics};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThpSettings {
    pub size: u32,
    pub version: u32,
    pub enabled: u32,
    pub preset: u32,
    pub strength: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub bounce: f32,
    pub inertia: f32,
    pub gravity: f32,
    pub wetness: f32,
    pub wetness_enabled: u32,
}

const _: () = assert!(std::mem::size_of::<ThpSettings>() == 48);
const NATURAL: ThpSettings = ThpSettings {
    size: 48,
    version: 1,
    enabled: 1,
    preset: 1,
    strength: 1.,
    stiffness: 1.,
    damping: 1.,
    bounce: 0.25,
    inertia: 1.,
    gravity: 1.,
    wetness: 0.,
    wetness_enabled: 1,
};

impl ThpSettings {
    pub fn preset(index: u32) -> Option<Self> {
        let (strength, stiffness, damping, bounce, inertia) = match index {
            0 => (0.68, 1.38, 1.45, 0.05, 0.72),
            1 => return Some(NATURAL),
            2 => (1.1, 0.76, 0.88, 0.38, 1.13),
            3 => (1.25, 0.58, 0.8, 0.52, 1.3),
            _ => return None,
        };
        Some(Self {
            preset: index,
            strength,
            stiffness,
            damping,
            bounce,
            inertia,
            ..NATURAL
        })
    }
    fn valid(self) -> bool {
        self.size == NATURAL.size
            && self.version == 1
            && self.preset < 4
            && self.enabled <= 1
            && self.wetness_enabled <= 1
            && [self.strength, self.inertia, self.gravity]
                .iter()
                .all(|x| (0.0..=2.0).contains(x))
            && [self.stiffness, self.damping]
                .iter()
                .all(|x| (0.1..=2.0).contains(x))
            && [self.wetness, self.bounce]
                .iter()
                .all(|x| (0.0..=1.0).contains(x))
    }
    pub fn wetness_amount(self, game: f32) -> Option<f32> {
        if self.wetness_enabled == 0 {
            Some(0.)
        } else if (0.0..=1.).contains(&game) {
            Some(game.max(self.wetness))
        } else {
            None
        }
    }
    pub(crate) fn config(self, cfg: Config) -> Config {
        // Bounce adjusts the free swing decay, never contact restitution.
        Config {
            damping: cfg.damping * self.damping / (0.75 + self.bounce),
            gravity: cfg.gravity * self.gravity * self.strength,
            ..cfg
        }
    }
    pub(crate) fn style(self, mut style: StylePhysics, wetness: f32) -> Option<StylePhysics> {
        // Scale free motion before CCD. Blending corrected geometry back
        // toward the skin would undo contact against a hand or garment.
        style.bend_scale *= self.strength / self.stiffness;
        style.shape_compliance /= self.stiffness;
        style.twist_compliance /= self.stiffness;
        if wetness == 0. {
            Some(style)
        } else {
            style.with_wetness(wetness)
        }
    }
}

type Scope = (u64, u64);
const GLOBAL: Scope = (0, 0);
const MAX_OVERRIDES: usize = 65536;

#[derive(Clone, Debug, PartialEq)]
struct Store {
    global: ThpSettings,
    overrides: BTreeMap<Scope, ThpSettings>,
}
impl Store {
    const fn new() -> Self {
        Self {
            global: NATURAL,
            overrides: BTreeMap::new(),
        }
    }
    fn get(&self, (sim, hair): Scope) -> ThpSettings {
        self.overrides
            .get(&(sim, hair))
            .or_else(|| self.overrides.get(&(sim, 0)))
            .or_else(|| self.overrides.get(&(0, hair)))
            .copied()
            .unwrap_or(self.global)
    }
    fn effective(&self, scope: Scope) -> ThpSettings {
        let mut result = self.get(scope);
        result.enabled &= self.global.enabled;
        result
    }
    fn set(&mut self, scope: Scope, value: ThpSettings) -> bool {
        if !value.valid() {
            return false;
        }
        if scope == GLOBAL {
            self.global = value;
        } else {
            if self.overrides.len() >= MAX_OVERRIDES && !self.overrides.contains_key(&scope) {
                return false;
            }
            self.overrides.insert(scope, value);
        }
        true
    }
    fn reset(&mut self, scope: Scope) {
        if scope == GLOBAL {
            *self = Self::new();
        } else {
            self.overrides.remove(&scope);
        }
    }
}

static LIVE: RwLock<Store> = RwLock::new(Store::new());
pub fn current(sim: u64, hair: u64) -> Option<ThpSettings> {
    Some(LIVE.try_read().ok()?.effective((sim, hair)))
}

/// One nonblocking effective snapshot, including the global veto.
/// Zero means native output only. Never reuse an earlier snapshot.
///
/// # Safety
/// out must point to eight writable, non-aliased floats in GuideConfig order.
#[no_mangle]
pub unsafe extern "C" fn thp_settings_guide_v1(
    sim: u64, hair: u64, wet: f32, maximum: f32, out: *mut f32,
) -> u32 {
    guarded(|| {
        if out.is_null() || sim == 0 || hair == 0 || !(maximum > 0. && maximum <= 1000.) {
            return None;
        }
        let settings = current(sim, hair)?;
        if settings.enabled == 0 || settings.strength == 0. || !settings.valid() {
            return None;
        }
        let base = Config::default();
        let values = [base.dt, base.gravity * settings.gravity,
            settings.inertia * settings.strength,
            settings.damping / (0.75 + settings.bounce),
            settings.strength, settings.stiffness, settings.wetness_amount(wet)?, maximum];
        // SAFETY: the caller provides exactly one writable GuideConfig.
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len()) };
        Some(())
    })
}

const LIMIT: u64 = 8 * 1024 * 1024;
const HEADER: &[u8] = b"THPSET01";
fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}
impl Store {
    fn encode(&self) -> Vec<u8> {
        let mut bytes = HEADER.to_vec();
        for (&(sim, hair), &v) in std::iter::once((&GLOBAL, &self.global)).chain(&self.overrides) {
            bytes.extend(sim.to_le_bytes());
            bytes.extend(hair.to_le_bytes());
            for n in [v.enabled, v.preset, v.wetness_enabled] {
                bytes.extend(n.to_le_bytes());
            }
            for x in [
                v.strength,
                v.stiffness,
                v.damping,
                v.bounce,
                v.inertia,
                v.gravity,
                v.wetness,
            ] {
                bytes.extend(x.to_le_bytes());
            }
        }
        bytes.extend(checksum(&bytes).to_le_bytes());
        bytes
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 68 || bytes.len() > LIMIT as usize || !bytes.starts_with(HEADER) {
            return None;
        }
        let (data, crc) = bytes.split_at(bytes.len() - 4);
        if crc != checksum(data).to_le_bytes() || (data.len() - 8) % 56 != 0 {
            return None;
        }
        let mut result = Self::new();
        for (index, row) in data[8..].chunks_exact(56).enumerate() {
            let id = (
                u64::from_le_bytes(row[0..8].try_into().ok()?),
                u64::from_le_bytes(row[8..16].try_into().ok()?),
            );
            if (id == GLOBAL) != (index == 0) || result.overrides.contains_key(&id) {
                return None;
            }
            let word = |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap());
            let f = |i| f32::from_bits(word(i));
            if !result.set(
                id,
                ThpSettings {
                    enabled: word(16),
                    preset: word(20),
                    wetness_enabled: word(24),
                    strength: f(28),
                    stiffness: f(32),
                    damping: f(36),
                    bounce: f(40),
                    inertia: f(44),
                    gravity: f(48),
                    wetness: f(52),
                    ..NATURAL
                },
            ) {
                return None;
            }
        }
        Some(result)
    }
}

// Only mod-owned storage. Never accept a path supplied by a game package.
fn profile() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let folder = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let folder = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")));
    let base = folder
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::InvalidInput)?;
    Ok(base.join("TS4HairPhysics"))
}
fn normal(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}
fn ensure_dir(dir: &Path) -> io::Result<()> {
    for parent in dir.ancestors().skip(1) {
        let m = fs::symlink_metadata(parent)?;
        if !m.is_dir() || !normal(&m) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    match fs::create_dir(dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let m = fs::symlink_metadata(dir)?;
    if !m.is_dir() || !normal(&m) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}
fn read_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let m = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    if !m.is_file() || !normal(&m) || m.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT as usize {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(bytes))
}
struct Disk {
    dir: PathBuf,
    previous: Option<Vec<u8>>,
}
impl Disk {
    fn load(dir: PathBuf) -> io::Result<(Self, Store)> {
        ensure_dir(&dir)?;
        let previous = read_file(&dir.join("settings.v1"))?;
        let store = match &previous {
            Some(bytes) => Store::decode(bytes).ok_or(io::ErrorKind::InvalidData)?,
            None => Store::new(),
        };
        Ok((Self { dir, previous }, store))
    }
    fn save(&mut self, store: Store) -> io::Result<()> {
        ensure_dir(&self.dir)?;
        let path = self.dir.join("settings.v1");
        let bytes = store.encode();
        if read_file(&path)? != self.previous {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if self.previous.as_deref() == Some(&bytes) {
            return Ok(());
        }
        let tmp = self
            .dir
            .join(format!("settings.{}.tmp", std::process::id()));
        let mut writer = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = (|| {
            writer.write_all(&bytes)?;
            writer.sync_all()?;
            drop(writer);
            if read_file(&tmp)?.as_deref() != Some(&bytes) || read_file(&path)? != self.previous {
                return Err(io::ErrorKind::InvalidData.into());
            }
            fs::rename(&tmp, &path)
        })();
        if result.is_err() && read_file(&tmp).ok().flatten().as_deref() == Some(&bytes) {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        self.previous = Some(bytes);
        Ok(())
    }
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

fn guarded(f: impl FnOnce() -> Option<()> + std::panic::UnwindSafe) -> u32 {
    u32::from(matches!(std::panic::catch_unwind(f), Ok(Some(()))))
}

#[no_mangle]
pub extern "C" fn thp_settings_open() -> u32 {
    guarded(|| {
        let mut disk = DISK.lock().ok()?;
        if disk.is_none() {
            let (opened, store) = Disk::load(profile().ok()?).ok()?;
            *LIVE.write().ok()? = store;
            *disk = Some(opened);
        }
        Some(())
    })
}

#[no_mangle]
pub extern "C" fn thp_settings_save() -> u32 {
    guarded(|| {
        let mut disk = DISK.lock().ok()?;
        let snapshot = LIVE.read().ok()?.clone();
        disk.as_mut()?.save(snapshot).ok()
    })
}

#[no_mangle]
pub extern "C" fn thp_settings_reset(sim: u64, hair: u64) -> u32 {
    guarded(|| {
        LIVE.try_write().ok()?.reset((sim, hair));
        Some(())
    })
}

/// # Safety
/// `out` must point to a writable V1 struct owned exclusively by the caller.
#[no_mangle]
pub unsafe extern "C" fn thp_settings_get(sim: u64, hair: u64, out: *mut ThpSettings) -> u32 {
    guarded(|| {
        if out.is_null() {
            return None;
        }
        let value = LIVE.try_read().ok()?.get((sim, hair));
        unsafe {
            out.write_unaligned(value);
        }
        Some(())
    })
}

/// # Safety
/// `value` must point to a readable V1 struct for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn thp_settings_set(sim: u64, hair: u64, value: *const ThpSettings) -> u32 {
    guarded(|| {
        if value.is_null() {
            return None;
        }
        let v = unsafe { value.read_unaligned() };
        LIVE.try_write().ok()?.set((sim, hair), v).then_some(())
    })
}

/// # Safety
/// `out` must point to a writable V1 struct owned exclusively by the caller.
#[no_mangle]
pub unsafe extern "C" fn thp_settings_preset(preset: u32, out: *mut ThpSettings) -> u32 {
    guarded(|| {
        if out.is_null() {
            return None;
        }
        let value = ThpSettings::preset(preset)?;
        unsafe {
            out.write_unaligned(value);
        }
        Some(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        instance::fixture::Fixture,
        solver::{SolverStyle, Vec3},
    };

    #[test]
    fn scopes_resolve_without_leaking_and_global_off_wins() {
        let mut store = Store::new();
        let bold = ThpSettings::preset(3).unwrap();
        let calm = ThpSettings::preset(0).unwrap();
        let flowing = ThpSettings::preset(2).unwrap();
        assert!(store.set((0, 50), calm));
        assert!(store.set((12, 0), bold));
        assert!(store.set((12, 50), flowing));
        assert_eq!(store.get((13, 50)), calm);
        assert_eq!(store.get((12, 51)), bold);
        assert_eq!(store.get((12, 50)), flowing);
        assert_eq!(store.get((13, 51)), NATURAL);
        store.global.enabled = 0;
        assert_eq!(store.effective((12, 50)).enabled, 0);
        store.reset((12, 50));
        assert_eq!(store.get((12, 50)), bold);
        store.reset(GLOBAL);
        assert_eq!(store, Store::new());
    }

    #[test]
    fn profile_roundtrip_integrity_and_interrupted_write() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "settings-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        assert!(!dir.exists());
        let (mut disk, mut store) = Disk::load(dir.clone()).unwrap();
        disk.save(store.clone()).unwrap();
        let original = store.encode();
        let path = dir.join("settings.v1");
        assert!(store.set((1, 2), ThpSettings::preset(3).unwrap()));
        let tmp = dir.join(format!("settings.{}.tmp", std::process::id()));
        fs::write(&tmp, b"interrupted").unwrap();
        assert!(disk.save(store.clone()).is_err());
        assert_eq!(fs::read(&tmp).unwrap(), b"interrupted");
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(&tmp).unwrap();
        disk.save(store.clone()).unwrap();
        assert_eq!(Disk::load(dir.clone()).unwrap().1, store);
        let mut data = store.encode();
        data[11] ^= 1;
        fs::write(&path, &data).unwrap();
        assert!(Disk::load(dir.clone()).is_err());
        assert!(disk.save(Store::new()).is_err());
        assert_eq!(fs::read(&path).unwrap(), data);
        assert!(Store::decode(&data[..data.len() - 1]).is_none());
        fs::remove_file(&path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn settings_ranges_and_wet_physics() {
        for invalid in [
            ThpSettings {
                strength: f32::NAN,
                ..NATURAL
            },
            ThpSettings {
                version: 2,
                ..NATURAL
            },
            ThpSettings {
                enabled: 2,
                ..NATURAL
            },
            ThpSettings { size: 4, ..NATURAL },
            ThpSettings {
                stiffness: 0.,
                ..NATURAL
            },
            ThpSettings {
                inertia: 2.1,
                ..NATURAL
            },
            ThpSettings {
                damping: 0.,
                ..NATURAL
            },
            ThpSettings {
                bounce: 1.01,
                ..NATURAL
            },
            ThpSettings {
                gravity: -1.,
                ..NATURAL
            },
            ThpSettings {
                wetness: -0.2,
                ..NATURAL
            },
        ] {
            assert!(!invalid.valid());
        }
        let dry = StylePhysics::for_kind(SolverStyle::Loose);
        assert_eq!(NATURAL.style(dry, 0.), Some(dry));
        let wet = NATURAL.style(dry, 1.).unwrap();
        assert!(
            wet.damping_scale > dry.damping_scale
                && wet.inverse_mass_scale < dry.inverse_mass_scale
        );
        let manual = ThpSettings {
            wetness: 0.5,
            ..NATURAL
        };
        assert_eq!(manual.wetness_amount(0.1), Some(0.5));
        assert_eq!(manual.wetness_amount(0.8), Some(0.8));
        assert_eq!(manual.wetness_amount(f32::NAN), None);
        assert_eq!(
            ThpSettings {
                wetness_enabled: 0,
                ..manual
            }
            .wetness_amount(1.),
            Some(0.)
        );
        let base = Config::default();
        assert_eq!(NATURAL.config(base), base);
        assert!(
            ThpSettings {
                bounce: 1.,
                ..NATURAL
            }
            .config(base)
            .damping
                < base.damping
        );
        assert!(
            ThpSettings {
                gravity: 0.5,
                ..NATURAL
            }
            .config(base)
            .gravity
                < base.gravity
        );
    }

    #[test]
    fn menu_abi_changes_real_worker_output_preserves_contact_and_recovers() {
        let fixture = Fixture::new();
        let sim = fixture.draw.hair.sim;
        let hair = 1234567;
        let apply = |id| {
            let mut input = fixture.input();
            input.inertia = Vec3::new(0., 0.6, 0.);
            let mut instance = fixture.instance();
            let c = instance.step_configured(input, id, 0.).unwrap().unwrap();
            assert!(c.every_displaced_vertex_and_face_verified);
            assert_eq!(instance.frame().positions[0], fixture.vertices[0]);
            assert!(instance.frame().positions[2].x >= 0.004 - 1e-6);
            instance.frame().positions.clone()
        };
        let reference = apply(None);
        let mut outputs = vec![];
        for index in 0..4 {
            let mut v = NATURAL;
            assert_eq!(unsafe { thp_settings_preset(index, &mut v) }, 1);
            assert_eq!(unsafe { thp_settings_set(sim, hair, &v) }, 1);
            let mut observed = NATURAL;
            assert_eq!(unsafe { thp_settings_get(sim, hair, &mut observed) }, 1);
            assert_eq!(observed, v);
            outputs.push(apply(Some(hair)));
            assert_eq!(apply(None), reference);
        }
        assert_eq!(outputs[1], reference);
        for i in 0..4 {
            for j in 0..i {
                assert_ne!(outputs[i], outputs[j]);
            }
        }
        assert_eq!(unsafe { thp_settings_set(sim, hair, std::ptr::null()) }, 0);
        assert_eq!(unsafe { thp_settings_preset(99, std::ptr::null_mut()) }, 0);
        assert_eq!(
            unsafe {
                thp_settings_set(
                    sim,
                    hair,
                    &ThpSettings {
                        enabled: 0,
                        ..NATURAL
                    },
                )
            },
            1
        );
        let mut instance = fixture.instance();
        assert_eq!(
            instance.step_configured(fixture.input(), Some(hair), 0.),
            Ok(None)
        );
        assert!(instance.certificate().is_none());
        assert_eq!(thp_settings_reset(sim, hair), 1);
        assert_eq!(apply(Some(hair)), reference);
    }
}
