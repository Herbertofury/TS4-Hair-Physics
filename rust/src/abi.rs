//! Native C ABI for the synthetic portable solver, matching include/hair/abi.h.
//!
//! No game hooks, game state, background threads, or host allocator dependency.
//! Raw memory is borrowed only for each call. Handles are owned by the creating
//! thread and accessed by lookup, never by dereferencing an untrusted handle.
//! The caller must still honor the documented raw buffer/lifetime contract:
//! non-null does not prove a raw address is readable or writable. The host
//! must cease all calls and destroy every live handle before unloading the DLL.

use crate::solver::{self, Config, Guide, Sphere, Vec3};
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

pub const THP_ABI_VERSION: u32 = 1;
pub const THP_MAX_GUIDE_POINTS: usize = 128;
pub const THP_MAX_COLLIDERS: usize = 64;

/// Values and C representation correspond to thp_result in abi.h.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThpResult {
    Ok = 0,
    Invalid = 1,
    Fallback = 2,
}

/// These are independent from solver internals and do not depend on its layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ThpVec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ThpSphere {
    pub center: ThpVec3,
    pub radius: f32,
}

/// Opaque to callers. Only this library may allocate/destroy its contents.
/// The C declaration intentionally exposes no layout.
#[repr(C)]
pub struct ThpGuide {
    _opaque: [u8; 0],
}

impl ThpVec3 {
    fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    fn to_solver(self) -> Vec3 {
        Vec3 {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }
}

impl From<Vec3> for ThpVec3 {
    fn from(value: Vec3) -> Self {
        Self {
            x: value.x,
            y: value.y,
            z: value.z,
        }
    }
}

type HandleMap = HashMap<*const ThpGuide, Box<Guide>>;

thread_local! {
    // Only the creating thread owns its map entries. Foreign-thread calls see
    // no matching key (and never dereference another thread's allocation).
    // The boxes stay at stable addresses if the hash table reallocates.
    // Thread teardown also reclaims abandoned handles. The caller must not use
    // a destroyed handle or one retained after the owner thread terminates;
    // a reused allocation address does not carry a fresh generation token.
    static GUIDES: RefCell<HandleMap> = RefCell::new(HashMap::new());
}

fn aligned_nonnull<T>(p: *const T) -> bool {
    !p.is_null() && p.is_aligned()
}

fn boundary(f: impl FnOnce() -> ThpResult) -> ThpResult {
    // Internal Rust unwinds (in an unwind-capable build) stop here. This cannot
    // recover from invalid caller memory, an aborting panic, or allocator abort.
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(ThpResult::Fallback)
}

fn with_handles(f: impl FnOnce(&mut HandleMap) -> ThpResult) -> ThpResult {
    GUIDES
        .try_with(|cell| match cell.try_borrow_mut() {
            Ok(mut map) => f(&mut map),
            Err(_) => ThpResult::Fallback, // Reentrant call, fail closed.
        })
        .unwrap_or(ThpResult::Fallback) // TLS unavailable during thread teardown.
}

#[unsafe(no_mangle)]
pub extern "C" fn thp_abi_version() -> u32 {
    THP_ABI_VERSION
}

/// Creates a guide using exactly count caller-owned rest points. An accessible
/// output slot is set to NULL before validation and only populated on success.
///
/// # Safety
/// `output`, if non-null, must be a properly aligned, writable pointer slot.
/// `rest`, when count is in the supported range and rest is non-null, must be
/// aligned, initialized and readable for count elements. Buffers must not
/// overlap. The caller must not race these memory accesses. Handle remains
/// valid only on this creating thread until one owner destroy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn thp_guide_create(
    rest: *const ThpVec3,
    count: usize,
    output: *mut *mut ThpGuide,
) -> ThpResult {
    boundary(|| {
        if !aligned_nonnull(output) {
            return ThpResult::Invalid;
        }
        // SAFETY: C caller owns a writable output slot; no initialized value is
        // required because ptr::write does not read/drop the prior contents.
        unsafe { output.write(ptr::null_mut()) };
        if !(2..=THP_MAX_GUIDE_POINTS).contains(&count) || !aligned_nonnull(rest) {
            return ThpResult::Invalid;
        }

        with_handles(|map| {
            let mut points = Vec::new();
            if points.try_reserve_exact(count).is_err() {
                return ThpResult::Fallback;
            }
            for i in 0..count {
                // SAFETY: count was bounded, and rest is caller-owned,
                // correctly aligned and readable for exactly that capacity.
                let point = unsafe { rest.add(i).read() };
                if !point.finite() {
                    return ThpResult::Invalid;
                }
                points.push(point.to_solver());
            }
            let mut guide = Guide::default();
            if !solver::initialize(&mut guide, points) {
                return ThpResult::Invalid;
            }
            if map.try_reserve(1).is_err() {
                return ThpResult::Fallback;
            }
            let mut boxed = Box::new(guide);
            let handle: *mut ThpGuide = (&mut *boxed as *mut Guide).cast();
            map.insert(handle.cast_const(), boxed);
            // SAFETY: The writable output slot remains valid and disjoint
            // from rest for this call. The owner map has retained the box.
            unsafe { output.write(handle) };
            ThpResult::Ok
        })
    })
}

/// Advances one fixed default-config solver step. Invalid input or a foreign
/// handle never changes any guide's visible state.
///
/// # Safety
/// If collider_count is nonzero and within the supported range, colliders
/// must either be NULL (rejected) or an aligned initialized buffer readable for
/// that count. The buffer must not overlap this library's opaque state or be
/// concurrently mutated. The handle must be live and owner-thread-bound for
/// successful use. Any unrecognized handle is rejected without dereferencing it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn thp_guide_step(
    guide: *mut ThpGuide,
    root: ThpVec3,
    acceleration: ThpVec3,
    colliders: *const ThpSphere,
    collider_count: usize,
) -> ThpResult {
    boundary(|| {
        if guide.is_null()
            || !root.finite()
            || !acceleration.finite()
            || collider_count > THP_MAX_COLLIDERS
            || (collider_count != 0 && !aligned_nonnull(colliders))
        {
            return ThpResult::Invalid;
        }
        with_handles(|map| {
            let Some(owned) = map.get_mut(&guide.cast_const()) else {
                return ThpResult::Invalid;
            };
            let mut local = [Sphere {
                center: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                radius: 0.0,
            }; THP_MAX_COLLIDERS];
            for (i, slot) in local.iter_mut().take(collider_count).enumerate() {
                // SAFETY: positive count was checked and the caller provides
                // an aligned initialized sphere array. No pointer is
                // dereferenced when collider_count == 0.
                let collider = unsafe { colliders.add(i).read() };
                if !collider.center.finite()
                    || !collider.radius.is_finite()
                    || collider.radius < 0.0
                {
                    return ThpResult::Invalid;
                }
                *slot = Sphere {
                    center: collider.center.to_solver(),
                    radius: collider.radius,
                };
            }
            if solver::step(
                owned.as_mut(),
                root.to_solver(),
                acceleration.to_solver(),
                &local[..collider_count],
                &Config::default(),
            ) {
                ThpResult::Ok
            } else {
                ThpResult::Fallback
            }
        })
    })
}

/// Copies a complete guide position array; mismatched sizes leave output
/// untouched. No pointer into library-owned state is exposed.
///
/// # Safety
/// If output is non-null, and count equals the guide's position count, it
/// must be aligned and writable for count ThpVec3 values, disjoint from
/// library-owned allocations and free of competing accesses. The output need
/// not hold initialized values. Only a live owner-thread handle can succeed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn thp_guide_copy_positions(
    guide: *const ThpGuide,
    output: *mut ThpVec3,
    count: usize,
) -> ThpResult {
    boundary(|| {
        if guide.is_null()
            || !(2..=THP_MAX_GUIDE_POINTS).contains(&count)
            || !aligned_nonnull(output)
        {
            return ThpResult::Invalid;
        }
        with_handles(|map| {
            let Some(owned) = map.get(&guide) else {
                return ThpResult::Invalid;
            };
            if count != owned.position.len() {
                return ThpResult::Invalid;
            }
            for (i, point) in owned.position.iter().copied().enumerate() {
                // SAFETY: count equals the bounded length and the caller
                // provides that many writable slots; no prior contents read.
                unsafe { output.add(i).write(point.into()) };
            }
            ThpResult::Ok
        })
    })
}

/// Destroys only a handle owned by the calling thread. A foreign/null/unknown
/// handle changes nothing; the owner's original handle remains available.
///
/// # Safety
/// A successful destroy ends the handle's lifetime; the caller must not use it
/// afterward or attempt to destroy it again. No foreign allocator is invoked.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn thp_guide_destroy(guide: *mut ThpGuide) {
    let _ = boundary(|| {
        if guide.is_null() {
            return ThpResult::Invalid;
        }
        with_handles(|map| {
            let owned = map.remove(&guide.cast_const());
            if owned.is_some() {
                // Rust's own allocator drops the owned box and solver buffers.
                drop(owned);
                if map.is_empty() {
                    // Return the table storage after the last normal destroy,
                    // rather than retaining a high-water allocation indefinitely.
                    *map = HashMap::new();
                }
                ThpResult::Ok
            } else {
                ThpResult::Invalid
            }
        })
    });
}

// ABI shape checks independent of the rest of the solver. Rust's enum values
// and standard C enum ABI used by our Rust/C++ native fixtures match.
const _: [(); 12] = [(); std::mem::size_of::<ThpVec3>()];
const _: [(); 16] = [(); std::mem::size_of::<ThpSphere>()];
const _: [(); 4] = [(); std::mem::size_of::<ThpResult>()];
const _: [(); 4] = [(); std::mem::align_of::<ThpVec3>()];
const _: [(); 4] = [(); std::mem::align_of::<ThpSphere>()];

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;
    #[test]
    fn opaque_abi_contract() {
        let rest=[ThpVec3{x:0.,y:0.,z:0.},ThpVec3{x:0.,y:0.,z:-0.2},ThpVec3{x:0.,y:0.,z:-0.4}];
        let mut a=ptr::null_mut();
        let mut b=ptr::null_mut();
        unsafe {
            assert_eq!(thp_abi_version(),THP_ABI_VERSION);
            assert_eq!(thp_guide_create(rest.as_ptr(),rest.len(),&mut a),ThpResult::Ok);
            assert_eq!(thp_guide_create(rest.as_ptr(),rest.len(),&mut b),ThpResult::Ok);
            for _ in 0..240 {
                assert_eq!(thp_guide_step(a,ThpVec3{x:0.2,y:0.,z:0.},ThpVec3{x:1.,y:0.,z:0.},ptr::null(),0),ThpResult::Ok);
            }
            let mut aa=[ThpVec3::default();3];
            let mut bb=[ThpVec3::default();3];
            assert_eq!(thp_guide_copy_positions(a,aa.as_mut_ptr(),3),ThpResult::Ok);
            assert_eq!(thp_guide_copy_positions(b,bb.as_mut_ptr(),3),ThpResult::Ok);
            assert!((aa[0].x-0.2).abs()<1e-6&&bb[0].x==0.);
            assert_eq!(thp_guide_copy_positions(a,aa.as_mut_ptr(),2),ThpResult::Invalid);
            let key=a as usize;
            let foreign=std::thread::spawn(move||{
                let mut output=[ThpVec3::default();3];
                thp_guide_copy_positions(key as *const ThpGuide,output.as_mut_ptr(),3)
            }).join().unwrap();
            assert_eq!(foreign,ThpResult::Invalid);
            thp_guide_destroy(a);
            thp_guide_destroy(b);
        }
    }
}
