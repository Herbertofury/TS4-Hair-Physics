use std::ops::{Add, AddAssign, Div, Mul, Sub, SubAssign};

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const fn new(x: f32, y: f32, z: f32) -> Self { Self { x, y, z } }
    pub fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
    pub fn length(self) -> f32 {
        // Stable native hypot; C++ three-argument hypot may differ by a few ULPs.
        self.x.hypot(self.y).hypot(self.z)
    }
    pub fn dot(self, b: Self) -> f32 { self.x*b.x + self.y*b.y + self.z*b.z }
    pub fn cross(self, b: Self) -> Self {
        Self::new(self.y*b.z-self.z*b.y, self.z*b.x-self.x*b.z, self.x*b.y-self.y*b.x)
    }
}
impl Add for Vec3 {
    type Output = Self;
    fn add(self, b: Self) -> Self { Self::new(self.x+b.x, self.y+b.y, self.z+b.z) }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, b: Self) -> Self { Self::new(self.x-b.x, self.y-b.y, self.z-b.z) }
}
impl Mul<f32> for Vec3 {
    type Output = Self;
    fn mul(self, k: f32) -> Self { Self::new(self.x*k, self.y*k, self.z*k) }
}
impl Mul<Vec3> for f32 {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 { v*self }
}
impl Div<f32> for Vec3 {
    type Output = Self;
    fn div(self, k: f32) -> Self { Self::new(self.x/k, self.y/k, self.z/k) }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, b: Self) { *self = *self + b; }
}
impl SubAssign for Vec3 {
    fn sub_assign(&mut self, b: Self) { *self = *self - b; }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Uncertified,
    Stale,
    Layout,
    Degenerate,
    Invalid,
}

mod baseline { use super::*;
#[derive(Clone, Copy, Default)]
pub struct Accum {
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
    pub fn planes(self, i: usize, native: &[Vec3], solved: &[Vec3]) -> (Vec3, Vec3) {
        if !self.opposite_pair {
            return (self.before, self.after);
        }
        let [a, b] = self.first_edge.map(|v| v as usize);
        let area = |x: &[Vec3]| (x[a.min(b)] - x[i]).cross(x[a.max(b)] - x[i]);
        (area(native), area(solved))
    }
}

pub fn accumulate(indices:&[[u32;3]],native:&[Vec3],solved:&[Vec3],sums:&mut[Accum])->Result<(),Error>{
        sums.fill(Accum::default());
        for &tri in indices {
            let [a, b, c] = tri.map(|v| v as usize);
            let old = (native[b] - native[a]).cross(native[c] - native[a]);
            let new = (solved[b] - solved[a]).cross(solved[c] - solved[a]);
            if old != new && (old.dot(new) <= 0. || !new.finite()) {
                return Err(Error::Degenerate);
            }
            sums[a].include([tri[1], tri[2]], old, new);
            sums[b].include([tri[2], tri[0]], old, new);
            sums[c].include([tri[0], tri[1]], old, new);
        }

Ok(())}
}
mod lean { use super::*;
#[derive(Clone, Copy, Default)]
pub struct Accum {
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

    // Called only for one representative of a qualified all-paired fan.
    // Reuse the original area sums and reserved bits above the bounded count.
    fn include_paired(&mut self, before: Vec3, after: Vec3, authored: Vec3) {
        // Topology caps keep ordinary incident counts well below these bits.
        const CHANGED:u32=1<<30;
        const AMBIGUOUS:u32=1<<31;
        if before != after { self.count |= CHANGED; }
        let alignment = before.dot(authored);
        // Compare squared lengths in f64 to avoid multiple f32 hypot
        // operations and overflow of the product. Non-finite/underflowed
        // individual squared lengths fail closed.
        let scale2 = before.dot(before) as f64 * authored.dot(authored) as f64;
        if !alignment.is_finite() || !scale2.is_finite() || scale2 <= 0.
            || (alignment as f64).powi(2) <= 1e-12 * scale2 {
            self.count |= AMBIGUOUS;
            return;
        }
        let sign = if alignment < 0. { -1. } else { 1. };
        self.before += before * sign;
        self.after += after * sign;
    }

    pub fn verified_planes(self, i: usize, native: &[Vec3], solved: &[Vec3]) -> Result<(Vec3, Vec3), Error> {
        if self.count & (1<<31) != 0 {
            return if self.count & (1<<30) != 0 { Err(Error::Degenerate) } else { Ok((Vec3::ZERO, Vec3::ZERO)) };
        }
        Ok(self.planes(i, native, solved))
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
/// Cold topology qualification: exactly two copies of one indexed face with
/// opposite cyclic parity comprise a pair. Unpaired, repeated-index, or
/// multiplicity >2 faces retain the ordinary authored winding path.
/// Tags: 0 = ordinary, 1 = representative, 2 = reverse copy.
pub(crate) fn reverse_face_pairs(indices: &[[u32; 3]]) -> Box<[u8]> {
    let mut rows: Vec<_> = indices.iter().enumerate().filter_map(|(i, &t)| {
        let mut key = t;
        key.sort_unstable();
        if key[0] == key[1] || key[1] == key[2] { return None; }
        let odd = ((t[0] > t[1]) as u8 + (t[0] > t[2]) as u8 + (t[1] > t[2]) as u8) % 2 != 0;
        Some((key, i, odd))
    }).collect();
    rows.sort_unstable_by_key(|r| (r.0, r.1));
    let mut tags = vec![0; indices.len()];
    let mut a = 0;
    while a < rows.len() {
        let mut b = a + 1;
        while b < rows.len() && rows[b].0 == rows[a].0 { b += 1; }
        if b == a + 2 && rows[a].2 != rows[a + 1].2 {
            tags[rows[a].1] = 1;
            tags[rows[a + 1].1] = 2;
        }
        a = b;
    }
    tags.into_boxed_slice()
}
/// Cold per-face mask, only allocated for topologies that have a multi-face
/// double-sided vertex. Bits 0..2 select qualifying corners; bit 3 selects
/// the representative. All other corners retain the exact ordinary path.
pub(crate) fn shading_masks(indices: &[[u32; 3]], vertices: usize) -> Box<[u8]> {
    let tags = reverse_face_pairs(indices);
    if tags.iter().all(|&tag| tag == 0) { return Box::new([]); }
    let mut counts = vec![(0u32,0u32); vertices];
    for (&tri, &tag) in indices.iter().zip(tags.iter()) {
        for v in tri {
            let c = &mut counts[v as usize];
            c.0 += 1;
            c.1 += (tag != 0) as u32;
        }
    }
    let masks: Vec<_> = indices.iter().zip(tags.iter()).map(|(tri,&tag)| {
        if tag == 0 { return 0; }
        let mut bits = 0;
        for (k,&v) in tri.iter().enumerate() {
            let (all,paired) = counts[v as usize];
            if all >= 4 && all == paired { bits |= 1 << k; }
        }
        if bits != 0 && tag == 1 { bits |= 8; }
        bits
    }).collect();
    if masks.iter().all(|&m| m == 0) { Box::new([]) } else { masks.into_boxed_slice() }
}
#[inline]
fn face_areas(tri: [u32;3], native: &[Vec3], solved: &[Vec3]) -> Result<(Vec3,Vec3),Error> {
    let [a,b,c] = tri.map(|v| v as usize);
    let old = (native[b] - native[a]).cross(native[c] - native[a]);
    let new = (solved[b] - solved[a]).cross(solved[c] - solved[a]);
    if old != new && (old.dot(new) <= 0. || !new.finite()) { return Err(Error::Degenerate); }
    Ok((old,new))
}
pub fn accumulate_faces(indices: &[[u32;3]], masks: &[u8], native: &[Vec3], solved: &[Vec3],
    normals: &[Vec3], sums: &mut [Accum]) -> Result<(),Error> {
    sums.fill(Accum::default());
    if masks.is_empty() {
        // Common single-sided topology: original arithmetic and no mask lookup.
        for &tri in indices {
            let [a,b,c] = tri.map(|v| v as usize);
            let old = (native[b] - native[a]).cross(native[c] - native[a]);
            let new = (solved[b] - solved[a]).cross(solved[c] - solved[a]);
            if old != new && (old.dot(new) <= 0. || !new.finite()) { return Err(Error::Degenerate); }
            sums[a].include([tri[1],tri[2]],old,new);
            sums[b].include([tri[2],tri[0]],old,new);
            sums[c].include([tri[0],tri[1]],old,new);
        }
    } else {
        if masks.len() != indices.len() { return Err(Error::Layout); }
        for (&tri,&mask) in indices.iter().zip(masks) {
            let (old,new)=face_areas(tri,native,solved)?;
            for k in 0..3 {
                let i=tri[k] as usize;
                if mask & (1 << k) == 0 {
                    sums[i].include([tri[(k+1)%3],tri[(k+2)%3]],old,new);
                } else if mask & 8 != 0 {
                    sums[i].include_paired(old,new,normals[i]);
                }
            }
        }
    }
    Ok(())
}

}
use std::{hint::black_box,time::Instant};
fn main() {
println!("Accum bytes: baseline {} lean {}",std::mem::size_of::<baseline::Accum>(),std::mem::size_of::<lean::Accum>());
for nquad in [2500usize,25000] {
 let mut native=Vec::new();let mut solved=Vec::new();let mut ordinary=Vec::new();let mut paired=Vec::new();
 for i in 0..nquad{
 let base=(i*4) as u32;
 let x=(i%100) as f32*0.005;let z=(i/100) as f32*0.002;
 let rest=[Vec3::new(x,0.,z),Vec3::new(x+0.001,0.,z),Vec3::new(x,0.1,z),Vec3::new(x+0.001,0.1,z)];
 let bent=[rest[0],rest[1],rest[2]+Vec3::new(0.,0.,0.001+(i%8)as f32*0.0001),rest[3]+Vec3::new(0.,0.,0.001+(i%8)as f32*0.0001)];
 native.extend(rest);solved.extend(bent);
 for t in [[base,base+1,base+2],[base+1,base+3,base+2]]{ordinary.push(t);paired.push(t);paired.push([t[2],t[1],t[0]]);}
 }
 let normals=vec![Vec3::new(0.,0.,1.);native.len()];
 let mut a=vec![baseline::Accum::default();native.len()];let mut b=vec![lean::Accum::default();native.len()];
 for (name,tri) in [("ordinary",&ordinary),("paired",&paired)] {
 let mask=lean::shading_masks(tri,native.len());
 baseline::accumulate(tri,&native,&solved,&mut a).unwrap();
 lean::accumulate_faces(tri,&mask,&native,&solved,&normals,&mut b).unwrap();
 let mut old_bad=0;let mut mismatches=0;
 for (i,(x,y)) in a.iter().zip(&b).enumerate(){
 let (p,q)=x.planes(i,&native,&solved);
 let (r,s)=y.verified_planes(i,&native,&solved).unwrap();
 assert!(r.length()>0. && s.length()>0.);
 if p.length()==0. || q.length()==0.{old_bad+=1;}
 if (p,q)!=(r,s){mismatches+=1;}
 }
 if name=="ordinary"{assert_eq!(mismatches,0);}
 else{assert_eq!(old_bad,nquad*2);}
 let old=|a:&mut[baseline::Accum]|{
 baseline::accumulate(black_box(tri),black_box(&native),black_box(&solved),a).unwrap();
 black_box(a);
 };
 let new=|b:&mut[lean::Accum]|{
 lean::accumulate_faces(black_box(tri),black_box(&mask),black_box(&native),black_box(&solved),black_box(&normals),b).unwrap();
 black_box(b);
 };
 for _ in 0..10{old(&mut a);new(&mut b);}
 let mut os=Vec::new();let mut ns=Vec::new();
 for i in 0..31{
 if i%2==0 {
 let t=Instant::now();for _ in 0..10{old(&mut a);}os.push(t.elapsed().as_secs_f64()*100.);
 let t=Instant::now();for _ in 0..10{new(&mut b);}ns.push(t.elapsed().as_secs_f64()*100.);
 } else {
 let t=Instant::now();for _ in 0..10{new(&mut b);}ns.push(t.elapsed().as_secs_f64()*100.);
 let t=Instant::now();for _ in 0..10{old(&mut a);}os.push(t.elapsed().as_secs_f64()*100.);
 }
 }
 os.sort_by(|a,b|a.total_cmp(b));ns.sort_by(|a,b|a.total_cmp(b));
 println!("{} vertices={} triangles={} masks={} old_canceled={} changed={} old_p50/p95={:.3}/{:.3}ms lean_p50/p95={:.3}/{:.3}ms ratio={:.3}",name,native.len(),tri.len(),mask.len(),old_bad,mismatches,os[15],os[29],ns[15],ns[29],ns[15]/os[15]);
 }
}
}
