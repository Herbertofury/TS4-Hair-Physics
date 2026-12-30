//! Read-only GEOM ingestion and automatic physics profile candidates.
//! The runtime adapter must establish exact CASP, rig, scalp and material
//! ownership. Original skinning, indices, UV/material bytes are never changed.
use crate::classifier::{self, Config as ClassifierConfig, Reason, Status, Triangle, Vertex};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, sync::Arc};

const MAX_CHANNELS: usize = 64;
const MAX_PALETTE: usize = 256; // GEOM assignment channels use four u8 indices.
const MAX_SCALP_TRIANGLES: usize = 100_000;
const WEIGHT_EPS: f64 = 1.0e-12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryError {
    UnqualifiedWrapper, InvalidMagic, UnsupportedVersion, Truncated, InvalidLayout,
    GeometryLimit, InvalidCoordinate, InvalidSkin, InvalidTriangle, InvalidTail,
    UnqualifiedScalp, InvalidScalp,
    InvalidCasp, InvalidRig, MissingWeightedBone, UnverifiedHairLink,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightEncoding { NormalizedU8, Float32 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinWeights { pub palette_indices: [u8;4], pub weights: [f32;4] }
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedGeometry {
    pub version: u32,
    pub shader_hash: u32,
    pub merge_group: u32,
    pub sort_order: u32,
    pub positions: Vec<[f32;3]>,
    pub triangles: Vec<Triangle>,
    pub skin: Vec<SkinWeights>,
    pub palette_hashes: Vec<u32>,
    pub weight_encoding: Option<WeightEncoding>,
}

struct Reader<'a> { raw: &'a [u8], pos: usize }
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], GeometryError> {
        let end=self.pos.checked_add(n).ok_or(GeometryError::Truncated)?;
        let v=self.raw.get(self.pos..end).ok_or(GeometryError::Truncated)?;
        self.pos=end; Ok(v)
    }
    fn u8(&mut self)->Result<u8,GeometryError>{Ok(self.take(1)?[0])}
    fn u32(&mut self)->Result<u32,GeometryError>{Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))}
    fn i32_count(&mut self)->Result<usize,GeometryError>{let n=self.u32()? as i32;if n<0 {Err(GeometryError::InvalidTail)}else{Ok(n as usize)}}
    fn skip_rows(&mut self,n:usize,stride:usize)->Result<(),GeometryError>{let len=n.checked_mul(stride).ok_or(GeometryError::Truncated)?;self.take(len)?;Ok(())}
}
fn f32s<const N:usize>(raw:&[u8])->[f32;N]{std::array::from_fn(|i|f32::from_le_bytes(raw[i*4..i*4+4].try_into().unwrap()))}
fn finite3(p:[f32;3])->bool {p.iter().all(|v|v.is_finite())}
fn validate_skin(s:SkinWeights,palette_len:usize)->bool {
    let mut total=0.0f64;
    for (&i,&w) in s.palette_indices.iter().zip(&s.weights) {
        if !w.is_finite() || !(0.0..=1.0).contains(&w) || (w>0.0 && i as usize>=palette_len) {return false;}
        total+=f64::from(w);
    }
    // Authored normalized-byte weights can be one or two quantization steps
    // away from unity. Never rewrite the weights: normalize only in analysis.
    total==0.0 || (0.98..=1.02).contains(&total)
}

/// Decode the observed native GEOM resource structure independently from the
/// renderer. The 44-byte wrapper offset is permitted only if the adapter has
/// separately authenticated the enclosing resource layout. GEOM 15 appends
/// 20-byte state records before its TGI table (External CAS layout). Reading
/// them never authorizes a particular active state or changes native topology.
pub fn decode_geom(raw:&[u8], offset:usize, wrapper_verified:bool, limits:&ClassifierConfig)->Result<DecodedGeometry,GeometryError> {
    decode_channels(raw,offset,wrapper_verified,limits,false).map(|r|r.0)
}
type Channels=(DecodedGeometry,Option<Vec<[f32;2]>>);
fn decode_channels(raw:&[u8], offset:usize, wrapper_verified:bool, limits:&ClassifierConfig,
                   read_uv:bool)->Result<Channels,GeometryError> {
    let mut uv=None;
    let mut seen_uv=false;
    if offset!=0 && (offset!=44 || !wrapper_verified) {return Err(GeometryError::UnqualifiedWrapper);}
    let mut r=Reader{raw,pos:offset};
    if r.take(4)?!=b"GEOM" {return Err(GeometryError::InvalidMagic);}
    let version=r.u32()?;if !matches!(version,5|12|13|14|15){return Err(GeometryError::UnsupportedVersion);}
    let relative = r.u32()? as usize;
    let table_start = r.pos.checked_add(relative).ok_or(GeometryError::InvalidTail)?;
    let table_size = r.u32()? as usize;
    if version == 15 && (table_size < 4 || table_start.checked_add(table_size) != Some(raw.len())) {
        return Err(GeometryError::InvalidTail);
    }
    let shader_hash=r.u32()?;
    if shader_hash!=0 {let n=r.u32()? as usize; if !r.take(n)?.starts_with(b"MTNF"){return Err(GeometryError::InvalidLayout);}}
    let merge_group=r.u32()?;let sort_order=r.u32()?;let count=r.u32()? as usize;let fields=r.u32()? as usize;
    if count==0 || fields==0 || fields>MAX_CHANNELS {return Err(GeometryError::InvalidLayout);}
    if count>limits.maximum_vertices {return Err(GeometryError::GeometryLimit);}
    let mut stride=0usize;let(mut pos,mut ids,mut weights,mut encoding)=(None,None,None,None);
    for _ in 0..fields {
        let kind=r.u32()?;let subtype=r.u32()?;let size=r.u8()? as usize;
        if size==0 {return Err(GeometryError::InvalidLayout);}
        match kind {
            1 => {if subtype!=1||size!=12||pos.replace(stride).is_some(){return Err(GeometryError::InvalidLayout);}},
            3 if read_uv && !seen_uv => {
                // First UV channel only. Never silently substitute the second map.
                seen_uv=true;
                if subtype==1 && size==8 {uv=Some(stride);}
            },
            4 => {if subtype!=2||size!=4||ids.replace(stride).is_some(){return Err(GeometryError::InvalidLayout);}},
            5 => {let e=match (subtype,size){(2,4)=>WeightEncoding::NormalizedU8,(1,16)=>WeightEncoding::Float32,_=>return Err(GeometryError::InvalidLayout)};
                if weights.replace(stride).is_some(){return Err(GeometryError::InvalidLayout);}encoding=Some(e);},
            _=>{}, // Read through opaque normals/UV/color/tangent channels only.
        }
        stride=stride.checked_add(size).ok_or(GeometryError::GeometryLimit)?;
    }
    let pos=pos.ok_or(GeometryError::InvalidLayout)?;
    if ids.is_some()!=weights.is_some(){return Err(GeometryError::InvalidSkin);}
    let rows=r.take(count.checked_mul(stride).ok_or(GeometryError::GeometryLimit)?)?;
    let mut positions=Vec::with_capacity(count); let mut skin=Vec::with_capacity(if ids.is_some(){count}else{0});
    for row in rows.chunks_exact(stride) {
        let p=f32s::<3>(&row[pos..pos+12]);if !finite3(p){return Err(GeometryError::InvalidCoordinate);}positions.push(p);
        if let (Some(i),Some(w),Some(e))=(ids,weights,encoding){
            let palette_indices=row[i..i+4].try_into().unwrap();
            let values=match e{WeightEncoding::NormalizedU8=>std::array::from_fn(|j|f32::from(row[w+j])/255.0),WeightEncoding::Float32=>f32s::<4>(&row[w..w+16])};
            skin.push(SkinWeights{palette_indices,weights:values});
        }
    }
    let _submeshes=r.u32()?;let width=r.u8()? as usize;let face_points=r.u32()? as usize;
    if !matches!(width,1|2|4)||face_points%3!=0 {return Err(GeometryError::InvalidTriangle);}
    let face_count=face_points/3;if face_count==0||face_count>limits.maximum_triangles{return Err(GeometryError::GeometryLimit);}
    let face_bytes=r.take(face_points.checked_mul(width).ok_or(GeometryError::GeometryLimit)?)?;
    let mut triangles=Vec::with_capacity(face_count);
    for face in face_bytes.chunks_exact(3*width){
        let mut tri=[0;3];for i in 0..3{let raw=&face[i*width..(i+1)*width];tri[i]=match width{1=>u32::from(raw[0]),2=>u32::from(u16::from_le_bytes(raw.try_into().unwrap())),4=>u32::from_le_bytes(raw.try_into().unwrap()),_=>unreachable!()};}
        if tri.iter().any(|&i|i as usize>=count){return Err(GeometryError::InvalidTriangle);}triangles.push(tri);
    }
    // The tail layout follows the already independently observed GEOM 5/12/13/14
    // structure. All omitted channels are bounded reads, not lossy rewrites.
    if version==5 {r.take(4)?;} else {
        let uv=r.i32_count()?;if uv>r.raw.len().saturating_sub(r.pos)/8{return Err(GeometryError::InvalidTail);}
        for _ in 0..uv{if r.u32()? as usize>=count{return Err(GeometryError::InvalidTail);}let n=r.i32_count()?;r.skip_rows(n,8)?;}
        if version>=13{let n=r.i32_count()?;if n>r.raw.len().saturating_sub(r.pos)/6{return Err(GeometryError::InvalidTail);}for _ in 0..n{if r.u32()? as usize>=count{return Err(GeometryError::InvalidTail);}r.take(2)?;}}
        let slots=r.i32_count()?;r.skip_rows(slots,if version>=14{66}else{63})?;
    }
    let palette_count=r.i32_count()?;if palette_count>MAX_PALETTE{return Err(GeometryError::InvalidSkin);}
    let mut palette_hashes=Vec::with_capacity(palette_count);let mut unique=BTreeSet::new();
    for _ in 0..palette_count{let h=r.u32()?;if !unique.insert(h){return Err(GeometryError::InvalidSkin);}palette_hashes.push(h);}
    if !skin.iter().all(|v|validate_skin(*v,palette_count)){return Err(GeometryError::InvalidSkin);}
    if version == 15 {
        let states = r.i32_count()?;
        r.skip_rows(states, 20)?;
        if r.pos != table_start { return Err(GeometryError::InvalidTail); }
    }
    if r.pos<raw.len(){let n=r.i32_count()?;r.skip_rows(n,16)?;}
    if r.pos!=raw.len(){return Err(GeometryError::InvalidTail);}
    let texture=uv.and_then(|k|{
        let mut out=Vec::with_capacity(count);
        for row in rows.chunks_exact(stride) {
            let point=f32s::<2>(&row[k..k+8]);
            if !point.iter().all(|v|v.is_finite()){return None}
            out.push(point);
        }
        Some(out)
    });
    Ok((DecodedGeometry{version,shader_hash,merge_group,sort_order,positions,triangles,skin,palette_hashes,weight_encoding:encoding},texture))
}

/// Resolve a single GEOM chunk directly from the DBPF payload. Reject
/// ambiguous object counts and truncated or overlapping RCOL extents.
pub fn decode_geom_resource(raw: &[u8], limits: &ClassifierConfig) -> Result<DecodedGeometry, GeometryError> {
    decode_geom(resource_chunk(raw)?,0,false,limits)
}
/// Retrieve original UV0 with positions and weights in one decode. Unsupported
/// UV encodings disable strand generation while ordinary hair remains usable.
pub fn decode_surface(raw:&[u8],limits:&ClassifierConfig)->Result<Channels,GeometryError>{
    decode_channels(resource_chunk(raw)?,0,false,limits,true)
}
fn resource_chunk(raw:&[u8])->Result<&[u8],GeometryError>{
    if raw.starts_with(b"GEOM") { return Ok(raw); }
    let mut r = Reader { raw, pos: 0 };
    if r.u32()? != 3 { return Err(GeometryError::UnqualifiedWrapper); }
    r.take(8)?;
    let external = r.u32()? as usize;
    if r.u32()? != 1 { return Err(GeometryError::UnqualifiedWrapper); }
    r.skip_rows(external.checked_add(1).ok_or(GeometryError::InvalidLayout)?, 16)?;
    let start = r.u32()? as usize;
    let size = r.u32()? as usize;
    if start != r.pos || start.checked_add(size) != Some(raw.len()) { return Err(GeometryError::UnqualifiedWrapper); }
    Ok(&raw[start..])
}

// Exact nearest-point-on-triangle distance. f64 avoids overflow for finite
// authored f32 coordinates. No scalp plane/sphere or visually guessed radius.
type D3=[f64;3];
fn d3(p:[f32;3])->D3{p.map(f64::from)}
fn sub(a:D3,b:D3)->D3{std::array::from_fn(|i|a[i]-b[i])}
fn add(a:D3,b:D3)->D3{std::array::from_fn(|i|a[i]+b[i])}
fn mul(a:D3,t:f64)->D3{a.map(|x|x*t)}
fn dot(a:D3,b:D3)->f64{a.iter().zip(b).map(|(x,y)|x*y).sum()}
fn norm2(a:D3)->f64{dot(a,a)}
fn area2(a:D3,b:D3,c:D3)->f64{let ab=sub(b,a);let ac=sub(c,a);norm2([ab[1]*ac[2]-ab[2]*ac[1],ab[2]*ac[0]-ab[0]*ac[2],ab[0]*ac[1]-ab[1]*ac[0]])}
fn segment2(p:D3,a:D3,b:D3)->f64{let ab=sub(b,a);let d=norm2(ab);let t=if d>0.0{(dot(sub(p,a),ab)/d).clamp(0.0,1.0)}else{0.0};norm2(sub(p,add(a,mul(ab,t))))}
fn triangle2(p:D3,a:D3,b:D3,c:D3)->f64{
    let ab=sub(b,a);let ac=sub(c,a);let ap=sub(p,a);
    let aa=dot(ab,ab);let cc=dot(ac,ac);let ax=dot(ab,ac);let det=aa*cc-ax*ax;
    if det>0.0{let d1=dot(ab,ap);let d2=dot(ac,ap);let u=(cc*d1-ax*d2)/det;let v=(aa*d2-ax*d1)/det;
        if u>=0.0&&v>=0.0&&u+v<=1.0{return norm2(sub(ap,add(mul(ab,u),mul(ac,v))));}}
    segment2(p,a,b).min(segment2(p,b,c)).min(segment2(p,c,a))
}
#[derive(Clone,Copy)]struct Bounds{lo:D3,hi:D3}
impl Bounds{
    fn point(p:D3)->Self{Self{lo:p,hi:p}}
    fn merge(self,b:Self)->Self{Self{lo:std::array::from_fn(|i|self.lo[i].min(b.lo[i])),hi:std::array::from_fn(|i|self.hi[i].max(b.hi[i]))}}
    fn distance2(self,p:D3)->f64{(0..3).map(|i|if p[i]<self.lo[i]{(self.lo[i]-p[i]).powi(2)}else if p[i]>self.hi[i]{(p[i]-self.hi[i]).powi(2)}else{0.0}).sum()}
}
#[derive(Clone,Copy)]struct SurfaceTriangle{points:[D3;3],bounds:Bounds,center:D3,idx:usize}
struct Node{bounds:Bounds,range:std::ops::Range<usize>,children:Option<(usize,usize)>}
fn build_nodes(rows:&mut[SurfaceTriangle],nodes:&mut Vec<Node>,start:usize)->usize{
    let bounds=rows.iter().skip(1).fold(rows[0].bounds,|b,r|b.merge(r.bounds));let idx=nodes.len();nodes.push(Node{bounds,range:start..start+rows.len(),children:None});
    if rows.len()>8{let axis=(0..3).max_by(|&a,&b|(bounds.hi[a]-bounds.lo[a]).total_cmp(&(bounds.hi[b]-bounds.lo[b]))).unwrap();
        let mid=rows.len()/2;rows.select_nth_unstable_by(mid,|a,b|a.center[axis].total_cmp(&b.center[axis]).then(a.idx.cmp(&b.idx)));
        let(left,right)=rows.split_at_mut(mid);let l=build_nodes(left,nodes,start);let rr=build_nodes(right,nodes,start+mid);nodes[idx].children=Some((l,rr));}
    idx
}
fn nearest(p:D3,rows:&[SurfaceTriangle],nodes:&[Node],idx:usize,best:&mut f64){
    let node=&nodes[idx];if node.bounds.distance2(p)>*best{return;}
    if let Some((a,b))=node.children{let(near,far)=if nodes[a].bounds.distance2(p)<=nodes[b].bounds.distance2(p){(a,b)}else{(b,a)};nearest(p,rows,nodes,near,best);nearest(p,rows,nodes,far,best);}
    else{for t in &rows[node.range.clone()]{if t.bounds.distance2(p)<=*best{*best=best.min(triangle2(p,t.points[0],t.points[1],t.points[2]));}}}
}
/// Build a read-only BVH for the verified same-bind-space scalp mesh once,
/// and compute exact nearest surface distances for the original hair vertices.
/// A body mesh not positively identified as scalp is not an admissible input.
pub fn scalp_distances(hair:&[[f32;3]], scalp:&[[f32;3]], triangles:&[Triangle], exact_same_bind_scalp:bool)->Result<Vec<f32>,GeometryError>{
    if !exact_same_bind_scalp{return Err(GeometryError::UnqualifiedScalp);}
    if hair.is_empty()||scalp.is_empty()||triangles.is_empty()||triangles.len()>MAX_SCALP_TRIANGLES||hair.len()>ClassifierConfig::default().maximum_vertices{return Err(GeometryError::GeometryLimit);}
    if !hair.iter().chain(scalp).copied().all(finite3){return Err(GeometryError::InvalidCoordinate);}
    let mut rows=Vec::with_capacity(triangles.len());for (idx,t) in triangles.iter().enumerate(){if t.iter().any(|&i|i as usize>=scalp.len()){return Err(GeometryError::InvalidScalp);}
        let points=t.map(|i|d3(scalp[i as usize]));if area2(points[0],points[1],points[2])==0.0{continue;}let bounds=points.iter().skip(1).fold(Bounds::point(points[0]),|b,&p|b.merge(Bounds::point(p)));let center=mul(add(add(points[0],points[1]),points[2]),1.0/3.0);rows.push(SurfaceTriangle{points,bounds,center,idx});}
    if rows.is_empty(){return Err(GeometryError::InvalidScalp);}
    let mut nodes=Vec::new();let root=build_nodes(&mut rows,&mut nodes,0);
    hair.iter().map(|&p|{let mut best=f64::INFINITY;nearest(d3(p),&rows,&nodes,root,&mut best);let v=best.sqrt()as f32;if v.is_finite(){Ok(v)}else{Err(GeometryError::InvalidCoordinate)}}).collect()
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum BoneRole{Scalp,HairMovable,Other,Unknown}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct RigBone{pub hash:u32,pub role:BoneRole}
// Static resource readers follow this project's original hairphysics/casp.py
// and rig.py. All resource choices, including override winners, belong to
// the adapter. These readers cannot infer an active actor or pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceKey { pub kind: u32, pub group: u32, pub instance: u64 }

#[derive(Debug)]
pub struct CasPart {
    pub version: u32,
    pub body_type: u32,
    pub age_gender: u32,
    pub species: u32,
    pub occult_mask: Option<u32>,
    pub region_map: ResourceKey,
    pub lods: BTreeMap<u8, Vec<ResourceKey>>,
}

impl CasPart {
    /// A positive link is necessary but cannot establish current visibility.
    pub fn links_hair(&self, lod: u8, mesh: ResourceKey) -> bool {
        self.body_type == 2 && mesh.kind == 0x015A1849 && mesh.instance != 0
            && self.lods.get(&lod).is_some_and(|keys| keys.contains(&mesh))
    }
}

impl Reader<'_> {
    fn skip_count8(&mut self, width: usize) -> Result<(), GeometryError> {
        let count = self.u8()?;
        self.skip_rows(count as usize, width)
    }
    fn link(&mut self, keys: &[ResourceKey]) -> Result<ResourceKey, GeometryError> {
        keys.get(self.u8()? as usize).copied().ok_or(GeometryError::InvalidCasp)
    }
    fn bone_index(&mut self, size: usize) -> Result<Option<usize>, GeometryError> {
        match self.u32()? {
            u32::MAX => Ok(None),
            v if (v as usize) < size => Ok(Some(v as usize)),
            _ => Err(GeometryError::InvalidRig),
        }
    }
}

pub fn decode_casp(raw: &[u8]) -> Result<CasPart, GeometryError> {
    use GeometryError::InvalidCasp;
    let mut r = Reader { raw, pos: 0 };
    let version = r.u32()?;
    if !(26..=52).contains(&version) { return Err(GeometryError::UnsupportedVersion); }
    let boundary = (r.u32()? as usize).checked_add(8).ok_or(InvalidCasp)?;
    let mut table = Reader { raw, pos: boundary };
    let count = table.u8()? as usize;
    if raw.len() - table.pos != count * 16 { return Err(InvalidCasp); }
    let mut keys = Vec::with_capacity(count);
    for _ in 0..count {
        let instance = u64::from_le_bytes(table.take(8)?.try_into().unwrap());
        keys.push(ResourceKey { instance, group: table.u32()?, kind: table.u32()? });
    }
    r.raw = &raw[..boundary];
    if r.u32()? != 0 { return Err(InvalidCasp); } // unsupported preset data
    let mut bytes = 0usize;
    for shift in (0..=28).step_by(7) {
        let octet = r.u8()?;
        if shift == 28 && octet > 15 { return Err(InvalidCasp); }
        bytes |= ((octet & 127) as usize) << shift;
        if octet < 128 { break; }
    }
    if bytes % 2 != 0 || char::decode_utf16(r.take(bytes)?.chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0],w[1]]))).any(|w| w.is_err()) {
        return Err(InvalidCasp);
    }
    if !f32::from_bits(r.u32()?).is_finite() { return Err(InvalidCasp); }
    r.take(11)?; // swatch order, outfit, material hash and flags
    if version >= 39 { r.take(1)?; }
    if version >= 50 { r.take(2)?; }
    let exclusions = if version >= 51 { r.i32_count()? } else if version >= 41 { 2 } else { 1 };
    r.skip_rows(exclusions, 8)?;
    r.take(if version > 36 { 8 } else { 4 })?;
    let tags = r.i32_count()?;
    r.skip_rows(tags, if version >= 37 { 6 } else { 4 })?;
    r.take(if version >= 43 { 17 } else { 13 })?;
    let body_type = r.u32()?;
    r.take(4)?;
    let age_gender = r.u32()?;
    let species = if version >= 32 { r.u32()? } else { 1 };
    if version >= 34 { r.take(12)?; } else if r.u8()? != 0 { r.take(1)?; }
    r.skip_count8(4)?; // swatch colors
    r.link(&keys)?;
    r.link(&keys)?;
    if version >= 28 { r.take(8)?; }
    if version >= 30 && r.u8()? != 0 { r.take(12)?; }
    let occult_mask = if version >= 31 { Some(r.u32()?) } else { None };
    if version >= 46 { r.take(8)?; }
    if version >= 38 { r.take(8)?; }
    if version >= 39 { r.take(8)?; }
    if version >= 44 { r.take(44)?; }
    if version >= 46 { r.skip_count8(1)?; }
    r.link(&keys)?;
    r.link(&keys)?;
    r.take(4)?;
    let mut lods = BTreeMap::new();
    for _ in 0..r.u8()? {
        let level = r.u8()?;
        r.take(4)?;
        r.skip_count8(12)?;
        let mut meshes = Vec::new();
        for _ in 0..r.u8()? { meshes.push(r.link(&keys)?); }
        if lods.insert(level, meshes).is_some() { return Err(InvalidCasp); }
    }
    for _ in 0..r.u8()? { r.link(&keys)?; }
    r.link(&keys)?;
    r.link(&keys)?;
    r.take(1)?;
    let region_map = r.link(&keys)?;
    for _ in 0..r.u8()? {
        r.take(1)?;
        if !f32::from_bits(r.u32()?).is_finite() { return Err(InvalidCasp); }
    }
    r.link(&keys)?;
    r.link(&keys)?;
    if version >= 27 { r.take(4)?; }
    for since in [29,42,49,52] { if version >= since { r.link(&keys)?; } }
    if r.pos != boundary { return Err(InvalidCasp); }
    Ok(CasPart { version, body_type, age_gender, species, occult_mask, region_map, lods })
}

#[derive(Debug)]
pub struct BindBone {
    pub parent: Option<usize>,
    pub position: [f32; 3],
    pub orientation_raw: [f32; 4],
    pub scale: [f32; 3],
}

#[derive(Debug)]
pub struct DecodedRig {
    roles: Vec<RigBone>,
    by_hash: BTreeMap<u32, usize>,
    bind: Vec<BindBone>,
}
impl DecodedRig {
    pub fn roles(&self) -> &[RigBone] { &self.roles }
    pub fn bind(&self) -> &[BindBone] { &self.bind }

    /// Resolve only active influence slots. Zero-weight padding is not a bone.
    pub fn bind_palette(&self, g: &DecodedGeometry) -> Result<Vec<Option<usize>>, GeometryError> {
        if g.positions.is_empty() || g.skin.len() != g.positions.len() || g.palette_hashes.len() > MAX_PALETTE {
            return Err(GeometryError::InvalidSkin);
        }
        let palette: Vec<_> = g.palette_hashes.iter().map(|h| self.by_hash.get(h).copied()).collect();
        for &row in &g.skin {
            if !validate_skin(row, palette.len()) { return Err(GeometryError::InvalidSkin); }
            for (i, w) in row.palette_indices.into_iter().zip(row.weights) {
                if w > 0.0 && palette[i as usize].is_none() { return Err(GeometryError::MissingWeightedBone); }
            }
        }
        Ok(palette)
    }
}

pub fn decode_rig(raw: &[u8]) -> Result<DecodedRig, GeometryError> {
    use GeometryError::InvalidRig;
    let mut r = Reader { raw, pos: 0 };
    if (r.u32()?, r.u32()?) != (3,1) { return Err(GeometryError::UnsupportedVersion); }
    let n = r.i32_count()?;
    if n == 0 || n > u16::MAX as usize || n > (raw.len() - r.pos) / 60 { return Err(InvalidRig); }
    let mut by_hash = BTreeMap::new();
    let mut bind = Vec::with_capacity(n);
    let mut roles = Vec::with_capacity(n);
    for i in 0..n {
        let position = f32s::<3>(r.take(12)?);
        let orientation_raw = f32s::<4>(r.take(16)?);
        let scale = f32s::<3>(r.take(12)?);
        if !finite3(position) || !finite3(scale) || !orientation_raw.iter().all(|v| v.is_finite()) {
            return Err(InvalidRig);
        }
        let len = r.i32_count()?;
        let name = r.take(len)?;
        if !name.is_ascii() { return Err(InvalidRig); }
        r.bone_index(n)?;
        let parent = r.bone_index(n)?;
        let hash = r.u32()?;
        r.take(4)?;
        if by_hash.insert(hash, i).is_some() { return Err(InvalidRig); }
        // Exact head name + hash observed in EA RIG 3.1. Slot names and
        // custom head-like substrings cannot establish scalp attachment.
        let role = match (name == b"b__Head__", hash == 0x0F97B21B) {
            (true,true) => BoneRole::Scalp,
            (false,false) => BoneRole::Other,
            _ => return Err(InvalidRig),
        };
        roles.push(RigBone { hash, role });
        bind.push(BindBone { parent, position, orientation_raw, scale });
    }
    let mut seen = vec![usize::MAX; n];
    for start in 0..n {
        let mut current = Some(start);
        while let Some(i) = current {
            if seen[i] == start { return Err(InvalidRig); }
            if seen[i] != usize::MAX { break; }
            seen[i] = start;
            current = bind[i].parent;
        }
    }
    for _ in 0..r.i32_count()? {
        let entries = r.i32_count()?;
        for _ in 0..entries + 3 { r.bone_index(n)?; }
    }
    if r.pos != raw.len() { return Err(InvalidRig); }
    Ok(DecodedRig { roles, by_hash, bind })
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Region{VerifiedHair,ExplicitRigid,ProtectedOther,Ambiguous}
#[derive(Clone,Copy,Debug)]pub enum RegionEvidence<'a>{VerifiedHairOnly,PerVertex(&'a[Region]),Unverified}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum AuthorStyle{Unspecified,Loose,Ponytail,Braid,Curl,AlphaCards}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum ProfileStyle{ShortAnchored,Loose,LongDrape,CoherentPonytail,CoherentBraid,Curled,AlphaCard}
#[derive(Clone,Copy,Debug,PartialEq)]pub struct PhysicsParameters{
    pub solver: crate::solver::StylePhysics,
    /// A starting local-space margin; actual native scale/contact qualification
    /// remains mandatory. Never alter the user's game settings or rest mesh.
    pub collision_thickness:f32,
    pub restitution:f32,
}
impl ProfileStyle{
    pub const fn solver_kind(self)->crate::solver::SolverStyle{use crate::solver::SolverStyle as S;match self{
        Self::ShortAnchored=>S::ShortAnchored,Self::Loose=>S::Loose,Self::LongDrape=>S::LongDrape,
        Self::CoherentPonytail=>S::Ponytail,Self::CoherentBraid=>S::Coherent,Self::Curled=>S::Curly,Self::AlphaCard=>S::AlphaCard}}
    /// Use the same solver-owned style values and contact friction, rather than
    /// creating a second inconsistent physical preset system.
    pub fn parameters(self)->PhysicsParameters{PhysicsParameters{solver:crate::solver::StylePhysics::for_kind(self.solver_kind()),collision_thickness:0.001,restitution:0.0}}
}
impl PhysicsParameters{
    pub fn contact_config(self,projection:&crate::capsule::ProjectionConfig)->crate::contact::ContactConfig{
        let mut c=crate::contact::ContactConfig::from_projection(projection);
        c.static_friction=self.solver.static_friction;c.dynamic_friction=self.solver.dynamic_friction;c
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum ProfileStatus{Unqualified,Invalid,Static,Partial,Candidate}
#[derive(Clone,Debug,PartialEq)]pub struct ComponentProfile{pub vertex_indices:Vec<u32>,pub anchor_indices:Vec<u32>,pub style:ProfileStyle,pub parameters:PhysicsParameters,pub mobile_vertices:usize,pub protected_or_ambiguous:bool}
#[derive(Clone,Debug,PartialEq)]pub struct GeneratedProfile{pub status:ProfileStatus,pub mobility:Vec<f32>,pub anchors:Vec<u8>,pub classification_reasons:Vec<Reason>,pub components:Vec<ComponentProfile>,pub original_skinning_unchanged:bool}
impl GeneratedProfile{
    fn rejected(status:ProfileStatus)->Self{Self{status,mobility:Vec::new(),anchors:Vec::new(),classification_reasons:Vec::new(),components:Vec::new(),original_skinning_unchanged:true}}
}
#[derive(Clone,Copy,Debug)]pub struct ProfileEvidence<'a>{pub trusted_casp_hair:bool,pub exact_rig_binding:bool,pub exact_scalp_bind_space:bool,pub rig_bones:&'a[RigBone],pub regions:RegionEvidence<'a>,pub authored_style:AuthorStyle}
fn find(parent:&mut[usize],mut x:usize)->usize{while parent[x]!=x{let p=parent[x];parent[x]=parent[p];x=parent[x];}x}
fn unite(parent:&mut[usize],a:usize,b:usize){let a=find(parent,a);let b=find(parent,b);if a!=b{let(lo,hi)=if a<b{(a,b)}else{(b,a)};parent[hi]=lo;}}
/// Generate a residual-motion candidate from verified original geometry and
/// weights. A head-weighted distal lock remains mobile: head influence alone
/// is not proof of scalp attachment. Missing or ambiguous original metadata
/// keeps that complete connected component native, not partially deformable.
pub fn generate_profile(geom:&DecodedGeometry,distances:&[f32],e:ProfileEvidence<'_>,cfg:ClassifierConfig)->GeneratedProfile{
    let mut result=classify_components(geom,distances,e,cfg);
    if matches!(result.status,ProfileStatus::Unqualified|ProfileStatus::Invalid){return result}
    apply_ties(geom,distances,e.authored_style,cfg,&mut result);
    crate::seams::connect(geom,&mut result,distances,cfg);
    result
}

/// First phase keeps the original disconnected charts separate for tie detection.
pub(crate) fn classify_components(geom:&DecodedGeometry,distances:&[f32],e:ProfileEvidence<'_>,cfg:ClassifierConfig)->GeneratedProfile{
    let n=geom.positions.len();if !e.trusted_casp_hair||!e.exact_rig_binding||!e.exact_scalp_bind_space||matches!(e.regions,RegionEvidence::Unverified){return GeneratedProfile::rejected(ProfileStatus::Unqualified);}
    if n==0||n>cfg.maximum_vertices||geom.triangles.len()>cfg.maximum_triangles||geom.skin.len()!=n||distances.len()!=n||geom.palette_hashes.is_empty()||geom.triangles.is_empty()||!geom.positions.iter().copied().all(finite3)||distances.iter().any(|v|!v.is_finite()||*v<0.0)||geom.triangles.iter().flatten().any(|&i|i as usize>=n)||!geom.skin.iter().all(|&w|validate_skin(w,geom.palette_hashes.len())){return GeneratedProfile::rejected(ProfileStatus::Invalid);}
    let mut rig=HashMap::with_capacity(e.rig_bones.len());for b in e.rig_bones{if rig.insert(b.hash,b.role).is_some(){return GeneratedProfile::rejected(ProfileStatus::Unqualified);}}
    let palette:Vec<_>=geom.palette_hashes.iter().map(|h|rig.get(h).copied().unwrap_or(BoneRole::Unknown)).collect();
    let regions:Vec<Region>=match e.regions{RegionEvidence::VerifiedHairOnly=>vec![Region::VerifiedHair;n],RegionEvidence::PerVertex(v)if v.len()==n=>v.to_vec(),_=>return GeneratedProfile::rejected(ProfileStatus::Invalid)};
    let mut parent:Vec<_>=(0..n).collect();for &[a,b,c] in &geom.triangles{let(a,b,c)=(a as usize,b as usize,c as usize);if a==b||b==c||a==c||area2(d3(geom.positions[a]),d3(geom.positions[b]),d3(geom.positions[c]))==0.0{continue;}unite(&mut parent,a,b);unite(&mut parent,b,c);}
    let mut components:BTreeMap<usize,Vec<usize>>=BTreeMap::new();for i in 0..n{let p=find(&mut parent,i);components.entry(p).or_default().push(i);}
    let mut root_capable=vec![false;n];let mut unsupported=vec![false;n];
    for i in 0..n{let mut scalp=0.0f64;let mut total=0.0f64;let mut missing=false;
        for (&idx,&weight) in geom.skin[i].palette_indices.iter().zip(&geom.skin[i].weights){if weight<=0.0{continue;}let r=palette[idx as usize];let w=f64::from(weight);total+=w;if r==BoneRole::Scalp{scalp+=w;}if r==BoneRole::Unknown{missing=true;}}
        root_capable[i]=regions[i]==Region::VerifiedHair&&!missing&&total>WEIGHT_EPS&&scalp/total>=0.5;
        unsupported[i]=regions[i]==Region::Ambiguous||(regions[i]==Region::VerifiedHair&&(missing||total<=WEIGHT_EPS));
    }
    let mut blocked=vec![false;n];for part in components.values(){if part.iter().any(|&i|unsupported[i]){for &i in part{blocked[i]=true;}}}
    let mut vertices=Vec::with_capacity(n);for i in 0..n{let p=geom.positions[i];
        // No geometric root when authored rig influence cannot establish an
        // eligible scalp anchor. The finite sentinel exceeds the root threshold.
        let scalp_distance=if root_capable[i]{distances[i]}else{f32::MAX};
        vertices.push(Vertex{x:p[0],y:p[1],z:p[2],scalp_distance,rigid:blocked[i]||matches!(regions[i],Region::ExplicitRigid|Region::ProtectedOther)});}
    let r=classifier::classify(&vertices,&geom.triangles,true,cfg);
    if matches!(r.status,Status::InvalidInput|Status::GeometryLimit|Status::UntrustedSemantic)||r.weights.len()!=n{return GeneratedProfile::rejected(ProfileStatus::Invalid);}
    let anchors:Vec<u8>=r.roots.iter().enumerate().map(|(i,&v)|if blocked[i]{0}else{v}).collect();
    let reasons:Vec<_>=r.reasons.iter().enumerate().map(|(i,&why)|if blocked[i]{Reason::AmbiguousComponent}else{why}).collect();
    let mut per=Vec::with_capacity(components.len());let mut mobile=0;let mut static_parts=0;
    for part in components.values(){let count=part.iter().filter(|&&i|r.weights[i]>0.0).count();mobile+=count;if count==0{static_parts+=1;}
        // Measure only free hair. A distant rigid ornament or an outlier
        // must not make a close-fitting crop respond like a long hanging lock.
        let mut spans:Vec<_>=part.iter().copied().filter(|&i|r.weights[i]>0.)
            .map(|i|distances[i]).collect();
        let rank=spans.len().saturating_sub(1)*95/100;
        let extent=if spans.is_empty(){0.}else{*spans.select_nth_unstable_by(rank,f32::total_cmp).1};
        let free_style=if extent>=cfg.full_mobility_distance{ProfileStyle::LongDrape}
            else if extent<=cfg.root_proximity+cfg.minimum_geodesic_length{ProfileStyle::ShortAnchored}
            else {ProfileStyle::Loose};
        let style=if count==0{ProfileStyle::ShortAnchored}else{match e.authored_style{
            AuthorStyle::Braid=>ProfileStyle::CoherentBraid,
            AuthorStyle::Curl=>ProfileStyle::Curled,
            AuthorStyle::AlphaCards=>ProfileStyle::AlphaCard,
            // A style tag alone does not locate the tie in this LOD.
            AuthorStyle::Unspecified|AuthorStyle::Ponytail|AuthorStyle::Loose=>free_style,
        }};
        per.push(ComponentProfile{vertex_indices:part.iter().map(|&i|i as u32).collect(),anchor_indices:part.iter().filter(|&&i|anchors[i]!=0).map(|&i|i as u32).collect(),style,parameters:style.parameters(),mobile_vertices:count,protected_or_ambiguous:part.iter().any(|&i|blocked[i]||regions[i]!=Region::VerifiedHair)});
    }
    let status=if mobile==0&&blocked.iter().any(|&b|b){ProfileStatus::Unqualified}else if mobile==0{ProfileStatus::Static}else if static_parts>0||blocked.iter().any(|&b|b){ProfileStatus::Partial}else{ProfileStatus::Candidate};
    let mut result=GeneratedProfile{status,mobility:r.weights,anchors,classification_reasons:reasons,components:per,original_skinning_unchanged:true};
    for c in &result.components {
        if c.style!=ProfileStyle::ShortAnchored {continue}
        for &index in &c.vertex_indices {
            let i=index as usize;
            let fraction=((distances[i]-cfg.root_proximity)/cfg.full_mobility_distance).clamp(0.,1.);
            // Limit the residual on short, scalp-hugging layers, preserving pins.
            result.mobility[i]*=0.15+0.85*fraction*fraction*(3.-2.*fraction);
        }
    }
    result
}

/// Re-root only independently qualified lock components. The reference mesh
/// retains every original vertex, bone, triangle and seam. The second graph
/// pass measures mobility from the actual ring instead of the scalp.
fn apply_ties(geom:&DecodedGeometry,distances:&[f32],style:AuthorStyle,
              cfg:ClassifierConfig,profile:&mut GeneratedProfile) {
    use crate::tie::detect_ties;
    if matches!(style,AuthorStyle::AlphaCards|AuthorStyle::Curl){return}
    let ties=detect_ties(geom,distances,profile,cfg);
    if ties.is_empty(){return}
    let mut lock=vec![false;profile.components.len()];
    let mut free=vec![false;profile.components.len()];
    let mut points=geom.positions.iter().map(|&[x,y,z]|Vertex {
        x,y,z,scalp_distance:f32::MAX,rigid:false
    }).collect::<Vec<_>>();
    for t in &ties {
        if t.anchors.is_empty() || free[t.component] {return}
        free[t.component]=true;
        for &i in &t.anchors{points[i as usize].scalp_distance=0.;}
        for &b in t.band_components.iter().chain(&t.proximal_components){lock[b]=true;}
    }
    if lock.iter().zip(&free).any(|(&a,&b)|a&&b){return}
    let r=classifier::classify(&points,&geom.triangles,true,cfg);
    if !r.has_mobile() || ties.iter().any(|t|
        t.distal.iter().any(|&v|r.weights[v as usize]<=0.) ||
        t.anchors.iter().any(|&v|r.roots[v as usize]==0)
    ){return}
    for (i,c) in profile.components.iter_mut().enumerate(){
        if !lock[i]{continue}
        for &v in &c.vertex_indices {
            profile.mobility[v as usize]=0.;
            profile.anchors[v as usize]=1;
            profile.classification_reasons[v as usize]=Reason::RigidAnchor;
        }
        c.anchor_indices.clone_from(&c.vertex_indices);
        c.mobile_vertices=0;
        c.style=ProfileStyle::ShortAnchored;
        c.parameters=c.style.parameters();
    }
    for t in ties{
        let c=&mut profile.components[t.component];
        c.anchor_indices=t.anchors;
        c.mobile_vertices=t.distal.len();
        c.style=if style==AuthorStyle::Braid{ProfileStyle::CoherentBraid}
            else {ProfileStyle::CoherentPonytail};
        c.parameters=c.style.parameters();
        for &v in &c.vertex_indices{
            let j=v as usize;
            profile.anchors[j]=r.roots[j];
            profile.mobility[j]=r.weights[j];
            profile.classification_reasons[j]=if r.roots[j]!=0{Reason::RigidAnchor}else{Reason::Mobile};
        }
    }
    profile.status=if profile.components.iter().any(|c|c.mobile_vertices==0 || c.protected_or_ambiguous){
        ProfileStatus::Partial
    }else{ProfileStatus::Candidate};
}

/// Profile cache keys are adapter-established content revisions, never actor
/// addresses. `semantic_qualification_sha256` must authenticate the winning CASP,
/// region/rig-role maps, author style and complete classifier configuration,
/// including the exact evidence scope. Geometry alone cannot identify those.
/// Changes to one hairstyle, rig, semantic qualification, morph/material revision
/// or build do not invalidate unrelated profiles. Per-frame lookups never parse assets.
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Hash)]pub struct ProfileKey{pub geometry_sha256:[u8;32],pub rig_sha256:[u8;32],pub scalp_sha256:[u8;32],pub semantic_qualification_sha256:[u8;32],pub material_revision:u64,pub morph_revision:u64,pub game_build:u64,pub profile_policy_revision:u64}
impl ProfileKey{fn valid(self)->bool{self.geometry_sha256!=[0;32]&&self.rig_sha256!=[0;32]&&self.scalp_sha256!=[0;32]&&self.semantic_qualification_sha256!=[0;32]&&self.game_build!=0&&self.profile_policy_revision!=0}}
pub struct ProfileCache{capacity:usize,seq:u64,rows:BTreeMap<ProfileKey,(u64,Arc<GeneratedProfile>)>}
impl ProfileCache{
    pub fn new(capacity:usize)->Self{Self{capacity,seq:0,rows:BTreeMap::new()}}
    fn tick(&mut self)->u64{if self.seq==u64::MAX{let mut keys:Vec<_>=self.rows.iter().map(|(k,v)|(*k,v.0)).collect();keys.sort_by_key(|x|x.1);for (i,(k,_)) in keys.into_iter().enumerate(){self.rows.get_mut(&k).unwrap().0=i as u64;}self.seq=self.rows.len()as u64;}self.seq+=1;self.seq}
    pub fn get(&mut self,key:ProfileKey)->Option<Arc<GeneratedProfile>>{if !key.valid(){return None;}let tick=self.tick();let row=self.rows.get_mut(&key)?;row.0=tick;Some(Arc::clone(&row.1))}
    pub fn insert(&mut self,key:ProfileKey,profile:Arc<GeneratedProfile>)->bool{if self.capacity==0||!key.valid()||matches!(profile.status,ProfileStatus::Invalid|ProfileStatus::Unqualified){return false;}if !self.rows.contains_key(&key)&&self.rows.len()>=self.capacity{if let Some(k)=self.rows.iter().min_by_key(|(_,v)|v.0).map(|(k,_)|*k){self.rows.remove(&k);}}let tick=self.tick();self.rows.insert(key,(tick,profile));true}
    pub fn invalidate_geometry(&mut self,hash:[u8;32]){self.rows.retain(|k,_|k.geometry_sha256!=hash)}
    pub fn invalidate_rig(&mut self,hash:[u8;32]){self.rows.retain(|k,_|k.rig_sha256!=hash)}
    pub fn invalidate_scalp(&mut self,hash:[u8;32]){self.rows.retain(|k,_|k.scalp_sha256!=hash)}
    pub fn invalidate_semantic_qualification(&mut self,hash:[u8;32]){self.rows.retain(|k,_|k.semantic_qualification_sha256!=hash)}
    pub fn invalidate_build(&mut self,build:u64){self.rows.retain(|k,_|k.game_build!=build)}
    pub fn len(&self)->usize{self.rows.len()}
    pub fn is_empty(&self)->bool{self.rows.is_empty()}
}

#[cfg(test)] mod tests {
 use super::*;
 fn rig_bytes(rows:&[(&str,u32,i32)]) -> Vec<u8> {
    let mut data = Vec::new();
    for value in [3u32,1,rows.len() as u32] { data.extend(value.to_le_bytes()); }
    for &(name,hash,parent) in rows {
        for v in [0f32,0.,0.,0.,0.,0.,1.,1.,1.,1.] { data.extend(v.to_le_bytes()); }
        data.extend((name.len() as u32).to_le_bytes());
        data.extend(name.as_bytes());
        for v in [u32::MAX,parent as u32,hash,0] { data.extend(v.to_le_bytes()); }
    }
    data.extend(0u32.to_le_bytes());
    data
 }
 const HEAD:u32 = 0x0F97B21B;
 #[test]
 fn geom15_validates_rcol_state_and_tgi_extents() {
    let mut chunk=b"GEOM".to_vec();
    for v in [15u32,0,20,0,0,0,3,3] { chunk.extend(v.to_le_bytes()); }
    for (usage,kind,size) in [(1u32,1u32,12),(4,2,4),(5,2,4)] {
        chunk.extend(usage.to_le_bytes());
        chunk.extend(kind.to_le_bytes());
        chunk.push(size);
    }
    for p in [[0f32;3],[0.,1.,0.],[1.,0.,0.]] {
        for v in p { chunk.extend(v.to_le_bytes()); }
        chunk.extend([0,0,0,0,255,0,0,0]);
    }
    chunk.extend(1u32.to_le_bytes());
    chunk.push(2);
    chunk.extend(3u32.to_le_bytes());
    chunk.extend([0,0,1,0,2,0]);
    for v in [0,0,0,1,HEAD] { chunk.extend(v.to_le_bytes()); }
    let state_count=chunk.len();
    chunk.extend(1u32.to_le_bytes());
    chunk.extend([0;20]);
    let relative=(chunk.len()-12) as u32;
    chunk[8..12].copy_from_slice(&relative.to_le_bytes());
    chunk.extend(1u32.to_le_bytes());
    chunk.extend([0;16]);
    let mut raw=Vec::new();
    for v in [3u32,0,0,0,1,0,0,0,0,44,chunk.len() as u32] { raw.extend(v.to_le_bytes()); }
    raw.extend(&chunk);
    let cfg=ClassifierConfig::default();
    let parsed=decode_geom_resource(&raw,&cfg).unwrap();
    assert_eq!(parsed.version,15);
    assert_eq!(parsed.palette_hashes,[HEAD]);
    assert_eq!(parsed,decode_geom_resource(&chunk,&cfg).unwrap());
    for offset in [16,36,40,44+8,44+12,44+state_count,raw.len()-20] {
        let mut bad=raw.clone();
        bad[offset]+=1;
        assert!(decode_geom_resource(&bad,&cfg).is_err(), "offset {offset}");
    }
 }
 #[test]
 fn rig_requires_unambiguous_head_hierarchy_and_weighted_bones() {
    let raw = rig_bytes(&[("b__Head__",HEAD,1),("b__Neck__",0xBC81D5B8,-1)]);
    let rig = decode_rig(&raw).unwrap();
    assert_eq!(rig.roles()[0].role,BoneRole::Scalp);
    assert_eq!(rig.bind()[0].parent,Some(1));
    for n in 0..raw.len() { assert!(decode_rig(&raw[..n]).is_err()); }
    for rows in [
        [("A",1,1),("B",2,0)],
        [("A",1,-1),("B",1,0)],
        [("A",1,-1),("b__Head__",2,0)],
        [("A",1,-1),("b__Head___slot",HEAD,0)],
    ] { assert!(decode_rig(&rig_bytes(&rows)).is_err()); }
    let mut geom=fixture();
    assert_eq!(rig.bind_palette(&geom),Err(GeometryError::MissingWeightedBone));
    geom.palette_hashes=vec![HEAD,42];
    geom.skin[0].palette_indices=[0,1,255,255];
    assert_eq!(rig.bind_palette(&geom).unwrap(),vec![Some(0),None]);
    geom.skin[0].weights=[0.5,0.5,0.,0.];
    assert_eq!(rig.bind_palette(&geom),Err(GeometryError::MissingWeightedBone));
 }
 fn casp_bytes(body: u32) -> Vec<u8> {
    let mut data=Vec::new();
    data.extend(27u32.to_le_bytes());
    data.extend([0;8]); // offset, no presets
    data.extend([0;1+4+11+8+4+4+13]); // empty name through texture space
    data.extend(body.to_le_bytes());
    data.extend(0u32.to_le_bytes());
    data.extend(12408u32.to_le_bytes());
    data.extend([0;1+1+2+2+4]); // pack flag through sort layer
    data.extend([1,0,0,0,0,0,0,1,1]); // LOD 0 -> table entry 1
    data.extend([0;1+4+1+2+4]); // no slots, overrides, UV
    let offset=(data.len()-8) as u32;
    data[4..8].copy_from_slice(&offset.to_le_bytes());
    data.push(2);
    data.extend([0;16]);
    data.extend(17u64.to_le_bytes());
    data.extend(9u32.to_le_bytes());
    data.extend(0x015A1849u32.to_le_bytes());
    data
 }
 #[test]
 fn casp_uses_full_tgi_lod_and_hair_semantic() {
    let raw=casp_bytes(2);
    let part=decode_casp(&raw).unwrap();
    let mesh=ResourceKey{kind:0x015A1849,group:9,instance:17};
    assert!(part.links_hair(0,mesh));
    assert!(!part.links_hair(1,mesh));
    assert!(!part.links_hair(0,ResourceKey{group:8,..mesh}));
    assert!(!decode_casp(&casp_bytes(20)).unwrap().links_hair(0,mesh));
    for n in 0..raw.len() { assert!(decode_casp(&raw[..n]).is_err()); }
    let mut bad=raw.clone();
    let index=bad.len()-33-12-1;
    bad[index]=2;
    assert!(decode_casp(&bad).is_err());
    bad=raw;
    bad[4..8].fill(255);
    assert!(decode_casp(&bad).is_err());
 }
 #[test]
 fn resource_to_guide_requires_exact_winners_rig_scalp_and_regions() {
    use crate::pipeline::{HairResources,prepare_hair};
    let part=decode_casp(&casp_bytes(2)).unwrap();
    let rig=decode_rig(&rig_bytes(&[("b__Head__",HEAD,-1)])).unwrap();
    let mut geom=fixture();
    geom.palette_hashes[0]=HEAD;
    let input=HairResources{
        part:&part, lod:0, mesh:part.lods[&0][0], geometry:&geom, rig:&rig,
        scalp:&[[-0.1,0.,-0.1],[0.1,0.,-0.1],[0.,0.,0.1]], scalp_triangles:&[[0,1,2]],
        resolved_winners:true,exact_rig_binding:true,exact_scalp_bind_space:true,
        regions:RegionEvidence::VerifiedHairOnly,style:AuthorStyle::Unspecified,
    };
    let cfg=ClassifierConfig::default();
    let prepared=prepare_hair(input,cfg).unwrap();
    assert_eq!(prepared.layout.covered_mobile,2);
    assert_eq!(prepared.layout.native_mobile_fallback,0);
    assert_eq!(prepared.palette_binding,vec![Some(0)]);
    assert!(prepared.layout.vertex_bindings[0].rigid);
    for unqualified in [
        HairResources{lod:1,..input}, HairResources{resolved_winners:false,..input},
        HairResources{exact_rig_binding:false,..input}, HairResources{exact_scalp_bind_space:false,..input},
        HairResources{regions:RegionEvidence::Unverified,..input},
    ] { assert!(prepare_hair(unqualified,cfg).is_err()); }
 }
 fn fixture()->DecodedGeometry{DecodedGeometry{version:14,shader_hash:0,merge_group:0,sort_order:0,positions:vec![[0.,0.,0.],[0.02,0.,0.],[0.,0.1,0.],[0.02,0.1,0.],[1.,0.,0.],[1.02,0.,0.],[1.,0.1,0.]],triangles:vec![[0,1,2],[1,3,2],[4,5,6]],skin:vec![SkinWeights{palette_indices:[0;4],weights:[1.,0.,0.,0.]};7],palette_hashes:vec![42],weight_encoding:Some(WeightEncoding::NormalizedU8)}}
 fn evidence<'a>(bones:&'a[RigBone],regions:RegionEvidence<'a>)->ProfileEvidence<'a>{ProfileEvidence{trusted_casp_hair:true,exact_rig_binding:true,exact_scalp_bind_space:true,rig_bones:bones,regions,authored_style:AuthorStyle::Unspecified}}
 #[test]fn native_head_weighted_distal_hair_moves_and_unknown_component_does_not(){let g=fixture();let preserved=g.clone();let bone=[RigBone{hash:42,role:BoneRole::Scalp}];let r=generate_profile(&g,&[0.,0.,0.1,0.1,0.3,0.3,0.3],evidence(&bone,RegionEvidence::VerifiedHairOnly),ClassifierConfig::default());assert_eq!(r.status,ProfileStatus::Partial);assert_eq!(r.mobility[..4],[0.,0.,1.,1.]);assert_eq!(r.mobility[4..],[0.,0.,0.]);assert_eq!(g,preserved);assert_eq!(r.components[0].style,ProfileStyle::LongDrape);}
 #[test]fn explicit_rigid_and_ambiguous_fused_components_stay_native(){let g=fixture();let bone=[RigBone{hash:42,role:BoneRole::Scalp}];let mut regions=[Region::VerifiedHair;7];regions[2]=Region::Ambiguous;regions[4]=Region::ExplicitRigid;let r=generate_profile(&g,&[0.,0.,0.1,0.1,0.,0.3,0.3],evidence(&bone,RegionEvidence::PerVertex(&regions)),ClassifierConfig::default());assert!(r.mobility[..4].iter().all(|&x|x==0.));assert_eq!(r.mobility[4],0.);assert!(r.components[0].protected_or_ambiguous);}
 #[test]fn absent_rig_cannot_authorize_physics(){let g=fixture();let r=generate_profile(&g,&[0.;7],evidence(&[],RegionEvidence::VerifiedHairOnly),ClassifierConfig::default());assert_eq!(r.status,ProfileStatus::Unqualified);assert!(r.mobility.iter().all(|&x|x==0.));assert!(r.anchors.iter().all(|&x|x==0));}
 #[test]fn exact_scalp_surface_with_bvh_matches_simple_fixture(){let verts=[[0.,0.,0.],[1.,0.,0.],[0.,1.,0.]];let p=[[0.2,0.2,0.5],[2.,0.,0.]];let t=vec![[0,1,2];16];let d=scalp_distances(&p,&verts,&t,true).unwrap();assert_eq!(d,[0.5,1.]);assert_eq!(scalp_distances(&p,&verts,&t,false),Err(GeometryError::UnqualifiedScalp));}
 #[test]fn selective_cache_invalidation_and_lru(){let g=fixture();let bone=[RigBone{hash:42,role:BoneRole::Scalp}];let r=Arc::new(generate_profile(&g,&[0.,0.,0.1,0.1,0.3,0.3,0.3],evidence(&bone,RegionEvidence::VerifiedHairOnly),ClassifierConfig::default()));let key=ProfileKey{geometry_sha256:[1;32],rig_sha256:[2;32],scalp_sha256:[3;32],semantic_qualification_sha256:[5;32],material_revision:1,morph_revision:0,game_build:1,profile_policy_revision:1};let b=ProfileKey{geometry_sha256:[4;32],..key};let c=ProfileKey{geometry_sha256:[5;32],..key};let mut cache=ProfileCache::new(2);assert!(cache.insert(key,r.clone()));assert!(cache.insert(b,r.clone()));assert!(Arc::ptr_eq(&cache.get(key).unwrap(),&r));assert!(cache.insert(c,r));assert!(cache.get(b).is_none());cache.invalidate_geometry([1;32]);assert!(cache.get(key).is_none());assert!(cache.get(c).is_some());}
 #[test]fn shared_geometry_different_semantic_authority_never_reuses_profile(){
    let g=fixture();let bones=[RigBone{hash:42,role:BoneRole::Scalp}];let distances=[0.,0.,0.1,0.1,0.3,0.3,0.3];let cfg=ClassifierConfig::default();
    let a=Arc::new(generate_profile(&g,&distances,evidence(&bones,RegionEvidence::VerifiedHairOnly),cfg));
    let rigid=[Region::ExplicitRigid;7];let b=Arc::new(generate_profile(&g,&distances,evidence(&bones,RegionEvidence::PerVertex(&rigid)),cfg));
    assert_eq!(a.status,ProfileStatus::Partial);assert_eq!(b.status,ProfileStatus::Static);assert_ne!(a.mobility,b.mobility);
    let key=ProfileKey{geometry_sha256:[1;32],rig_sha256:[2;32],scalp_sha256:[3;32],semantic_qualification_sha256:[4;32],material_revision:1,morph_revision:2,game_build:3,profile_policy_revision:4};
    let other=ProfileKey{semantic_qualification_sha256:[5;32],..key};let missing=ProfileKey{semantic_qualification_sha256:[0;32],..key};let mut cache=ProfileCache::new(3);
    assert!(cache.insert(key,a.clone()));assert!(cache.get(other).is_none());assert!(!cache.insert(missing,a.clone()));assert!(cache.get(missing).is_none());assert_eq!(cache.len(),1);
    assert!(cache.insert(other,b.clone()));assert!(Arc::ptr_eq(&cache.get(key).unwrap(),&a));assert!(Arc::ptr_eq(&cache.get(other).unwrap(),&b));
    cache.invalidate_semantic_qualification(key.semantic_qualification_sha256);assert!(cache.get(key).is_none());assert!(Arc::ptr_eq(&cache.get(other).unwrap(),&b));assert_eq!(cache.len(),1);
 }
 #[test]fn geom_decoder_matches_observed_v14_field_layout_and_never_mutates_raw(){let mut raw=Vec::new();raw.extend_from_slice(b"GEOM");fn n(raw:&mut Vec<u8>,n:u32){raw.extend_from_slice(&n.to_le_bytes());}for v in [14,0,0,0,0,0,3,3]{n(&mut raw,v);}for(k,s,l)in [(1,1,12),(4,2,4),(5,2,4)]{n(&mut raw,k);n(&mut raw,s);raw.push(l);}for p in [[0.0f32,0.,0.],[0.01,0.,0.],[0.,0.1,0.]]{for v in p{raw.extend_from_slice(&v.to_le_bytes());}raw.extend_from_slice(&[0,0,0,0,255,0,0,0]);}n(&mut raw,1);raw.push(2);n(&mut raw,3);raw.extend_from_slice(&[0,0,1,0,2,0]);for v in [0,0,0,1,42,0]{n(&mut raw,v);}let before=raw.clone();let g=decode_geom(&raw,0,false,&ClassifierConfig::default()).unwrap();assert_eq!(g.triangles,vec![[0,1,2]]);assert_eq!(g.palette_hashes,[42]);assert_eq!(g.skin[2].weights,[1.,0.,0.,0.]);assert_eq!(raw,before);for i in [0,4,20,raw.len()-1]{assert!(decode_geom(&raw[..i],0,false,&ClassifierConfig::default()).is_err());}assert_eq!(decode_geom(&raw,44,false,&ClassifierConfig::default()),Err(GeometryError::UnqualifiedWrapper));}
}
