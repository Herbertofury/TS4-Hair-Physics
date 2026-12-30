//! Offline automatic guide generation from the exact decoded GEOM connectivity
//! and already verified rig/scalp mobility profile. No original change, no
//! guessed guide across disconnected/accessory regions. Every mobile vertex
//! must have a bounded topological correspondence or its component stays native.
use crate::{deform::VertexBinding,profile::{DecodedGeometry,GeneratedProfile,ProfileStatus,ProfileStyle},solver::Vec3};
use std::{cmp::Ordering,collections::BinaryHeap};

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct GuideLimits {
    pub max_guides_per_component:usize,
    pub max_nodes_per_guide:usize,
    /// Calibrated local-space geodesic lateral distance from a source guide.
    pub max_lateral:f32,
}
#[derive(Clone,Debug)]
pub struct GuideLayout {
    pub chains:Vec<Vec<u32>>,
    pub roots:Vec<usize>,
    pub chain_components:Vec<usize>,
    pub chain_styles:Vec<ProfileStyle>,
    pub vertex_bindings:Vec<VertexBinding>,
    pub covered_mobile:usize,
    pub native_mobile_fallback:usize,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum GuideBuildError{Unqualified,Invalid,Bounds}
#[derive(Clone,Copy)]struct Node{ d:f32, v:usize, source:usize }
impl Eq for Node{}
impl PartialEq for Node{fn eq(&self,o:&Self)->bool{self.d.to_bits()==o.d.to_bits()&&self.v==o.v&&self.source==o.source}}
impl Ord for Node{fn cmp(&self,o:&Self)->Ordering{o.d.total_cmp(&self.d).then_with(||o.v.cmp(&self.v)).then_with(||o.source.cmp(&self.source))}}
impl PartialOrd for Node{fn partial_cmp(&self,o:&Self)->Option<Ordering>{Some(self.cmp(o))}}

fn point(g:&DecodedGeometry,i:usize)->Vec3{let [x,y,z]=g.positions[i];Vec3::new(x,y,z)}
fn dijkstra(adj:&[Vec<(usize,f32)>],seeds:&[(usize,usize)],part:&[usize],part_idx:usize,
    profile:&GeneratedProfile, blocked:&[bool])
    ->(Vec<f32>,Vec<usize>,Vec<usize>){
    let mut dist=vec![f32::INFINITY;adj.len()];let mut prev=vec![usize::MAX;adj.len()];
    let mut owner=vec![usize::MAX;adj.len()];let mut q=BinaryHeap::new();
    for &(v,source) in seeds{if dist[v]>0.||source<owner[v]{dist[v]=0.;owner[v]=source;prev[v]=usize::MAX;q.push(Node{d:0.,v,source});}}
    while let Some(n)=q.pop(){if n.d!=dist[n.v]||n.source!=owner[n.v]{continue}
        // Only explicit seeds may leave an immobile region. A path can never
        // pass through a tie, scalp, or accessory and emerge on another lock.
        for &(v,w) in &adj[n.v]{if part[v]!=part_idx||profile.mobility[v]==0.||blocked.get(v)==Some(&true){continue}let nd=n.d+w;
            if nd<dist[v]||(nd==dist[v]&&n.source<owner[v]){dist[v]=nd;owner[v]=n.source;prev[v]=n.v;q.push(Node{d:nd,v,source:n.source});}
        }
    }(dist,prev,owner)
}
fn native_binding()->VertexBinding{VertexBinding{guide_a:0,guide_b:0,blend:0.,mobility:0.,rigid:true}}
fn segment(p:Vec3,a:Vec3,b:Vec3)->(f32,f32){let ab=b-a;let d=ab.dot(ab);let t=if d>0.{((p-a).dot(ab)/d).clamp(0.,1.)}else{0.};((p-(a+ab*t)).length(),t)}

/// Keep source endpoints and refine the largest arc-parameterized error
/// first. Dense straight strips need not fail the solver's node limit. Never
/// remove a bend that cannot be represented within the same spatial bound.
fn sample_path(g:&DecodedGeometry,path:&[usize],arc:&[f32],limits:GuideLimits)->Option<Vec<u32>>{
    let count=limits.max_nodes_per_guide;
    if path.len()<=count{return Some(path.iter().map(|&i|i as u32).collect())}
    let mut kept=vec![0,path.len()-1];
    loop{
        let mut best=None;
        let mut largest=-1.;
        for (k,w) in kept.windows(2).enumerate(){
            let (lo,hi)=(w[0],w[1]);
            if hi-lo<2{continue}
            let a=point(g,path[lo]);let b=point(g,path[hi]);
            let length=arc[path[hi]]-arc[path[lo]];
            if length<=0.{return None}
            for i in lo+1..hi{
                let t=(arc[path[i]]-arc[path[lo]])/length;
                let error=(point(g,path[i])-(a+(b-a)*t)).length();
                if !error.is_finite(){return None}
                // For a straight span split near the arc midpoint, avoiding
                // very short links caused by roundoff near either endpoint.
                let priority=error.max(length*1e-5*t*(1.-t));
                if priority>largest{largest=priority;best=Some((k+1,i));}
            }
        }
        if kept.len()==count{
            if largest>limits.max_lateral{return None}
            break
        }
        let (k,i)=best?;kept.insert(k,i);
    }
    let result:Vec<_>=kept.iter().map(|&i|path[i] as u32).collect();
    result.windows(2).all(|w|(point(g,w[0]as usize)-point(g,w[1]as usize)).length()>1e-7).then_some(result)
}

/// Nearest Euclidean projection alone can snap to a different level of a
/// folded card. Vertices at the same depth below the tie or scalp inherit
/// one common displacement even on a curved, flaring sheet.
fn station(g:&DecodedGeometry,chain:&[u32],arc:&[f32],v:usize,lateral:f32)->Option<(usize,usize,f32)>{
    let b=chain.partition_point(|&i|arc[i as usize]<arc[v]).clamp(1,chain.len()-1);
    let (i,j)=(chain[b-1] as usize,chain[b] as usize);
    let length=arc[j]-arc[i];
    if length<=0.{return None}
    let t=((arc[v]-arc[i])/length).clamp(0.,1.);
    let p=point(g,i)+(point(g,j)-point(g,i))*t;
    ((point(g,v)-p).length()<=lateral).then_some((b-1,b,t))
}

/// Source-scale default, derived from actual nonzero mesh edges rather than
/// world-space guess. The profile/rig must still qualify actual native scale.
pub fn derived_limits(g:&DecodedGeometry,style:ProfileStyle)->Option<GuideLimits>{
    let mut edges=Vec::new();for &[a,b,c] in &g.triangles{
        for (i,j) in [(a,b),(b,c),(c,a)]{
            if i as usize>=g.positions.len()||j as usize>=g.positions.len(){return None}
            let d=(point(g,i as usize)-point(g,j as usize)).length();
            if d.is_finite()&&d>1e-7{edges.push(d);}
        }
    }
    if edges.is_empty(){return None}let mid=edges.len()/2;edges.select_nth_unstable_by(mid,f32::total_cmp);
    let multiplier=match style{ProfileStyle::CoherentBraid|ProfileStyle::CoherentPonytail=>12.,ProfileStyle::AlphaCard=>8.,_=>10.};
    let max_lateral=edges[mid]*multiplier;
    // UV seam recovery can rejoin many independent locks into one component.
    // Allow allocation up to the supported worker bound, only on demand. The
    // measured lateral distance and 4096-node total remain mandatory.
    (max_lateral.is_finite()&&max_lateral>0.).then_some(GuideLimits{max_guides_per_component:128,max_nodes_per_guide:128,max_lateral})
}

pub fn build_guides(g:&DecodedGeometry,p:&GeneratedProfile,limits:GuideLimits)->Result<GuideLayout,GuideBuildError>{
    let n=g.positions.len();
    if !p.original_skinning_unchanged||!matches!(p.status,ProfileStatus::Candidate|ProfileStatus::Partial){return Err(GuideBuildError::Unqualified)}
    if n==0||n>250_000||g.triangles.len()>500_000||p.mobility.len()!=n||p.anchors.len()!=n||
        p.mobility.iter().any(|v|!v.is_finite()||!(0.0..=1.0).contains(v))||
        p.anchors.iter().zip(&p.mobility).any(|(&pin,&mobility)|pin>1||(pin==1&&mobility!=0.))||
        g.positions.iter().flatten().any(|v|!v.is_finite()) {return Err(GuideBuildError::Invalid)}
    if limits.max_guides_per_component==0||limits.max_guides_per_component>128||
        !(2..=128).contains(&limits.max_nodes_per_guide)||!limits.max_lateral.is_finite()||limits.max_lateral<=0. {return Err(GuideBuildError::Bounds)}
    let mut part=vec![usize::MAX;n];for (i,c) in p.components.iter().enumerate(){for &v in &c.vertex_indices{
        let a=v as usize;if a>=n||part[a]!=usize::MAX{return Err(GuideBuildError::Invalid)}part[a]=i;
    }}
    if part.contains(&usize::MAX){return Err(GuideBuildError::Invalid)}
    let mut adj=vec![Vec::new();n];
    for &[a,b,c] in &g.triangles{for (i,j) in [(a,b),(b,c),(c,a)]{let (i,j)=(i as usize,j as usize);
        if i>=n||j>=n{return Err(GuideBuildError::Invalid)}if i==j||part[i]!=part[j]{continue}
        let d=(point(g,i)-point(g,j)).length();if d.is_finite()&&d>1e-7{adj[i].push((j,d));adj[j].push((i,d));}
    }}
    for row in &mut adj{row.sort_unstable_by(|a,b|a.0.cmp(&b.0).then_with(||a.1.total_cmp(&b.1)));row.dedup_by_key(|x|x.0);}
    let mut out=GuideLayout{chains:Vec::new(),roots:Vec::new(),chain_components:Vec::new(),chain_styles:Vec::new(),vertex_bindings:vec![native_binding();n],covered_mobile:0,native_mobile_fallback:0};
    for (pi,c) in p.components.iter().enumerate(){
        let mobile:Vec<_>=c.vertex_indices.iter().map(|&v|v as usize).filter(|&v|p.mobility[v]>0.).collect();
        if mobile.is_empty(){continue}
        if c.protected_or_ambiguous{out.native_mobile_fallback+=mobile.len();continue}
        let anchors:Vec<_>=c.anchor_indices.iter().map(|&v|v as usize).collect();
        if anchors.is_empty()||anchors.iter().any(|&v|v>=n||part[v]!=pi||p.anchors[v]!=1||p.mobility[v]!=0.){out.native_mobile_fallback+=mobile.len();continue}
        let seeds:Vec<_>=anchors.iter().map(|&v|(v,v)).collect();
        let (from_root,prior,_)=dijkstra(&adj,&seeds,&part,pi,p,&[]);
        if mobile.iter().any(|&v|!from_root[v].is_finite()){out.native_mobile_fallback+=mobile.len();continue}
        let mut chains:Vec<Vec<u32>>=Vec::new();let mut guide_seeds:Vec<(usize,usize)>=Vec::new();
        let mut nodes:Vec<(usize,usize,usize)>=Vec::new(); // vertex, chain, offset
        let mut chosen=vec![false;n];let mut feasible=true;let mut monotone=Vec::new();
        loop{
            let (distance,_,owners)=if chains.is_empty(){(vec![f32::INFINITY;n],Vec::new(),vec![usize::MAX;n])}else{dijkstra(&adj,&guide_seeds,&part,pi,p,&[])};
            let next=mobile.iter().copied().filter(|&v|distance[v]>limits.max_lateral)
                .max_by(|&a,&b|distance[a].total_cmp(&distance[b]).then_with(||from_root[a].total_cmp(&from_root[b])).then_with(||b.cmp(&a)));
            if let Some(tip)=next{
                if chains.len()>=limits.max_guides_per_component{feasible=false;break}
                let mut path=vec![tip];let mut v=tip;
                while prior[v]!=usize::MAX{v=prior[v];path.push(v);}
                // If a wider lock's shortest route overlaps a previous guide,
                // search again with those mobile nodes excluded. Only a true
                // anchored root can belong to more than one simulated chain.
                if path.iter().any(|&i|chosen[i]&&p.mobility[i]>0.){
                    let (_,alternate,_)=dijkstra(&adj,&seeds,&part,pi,p,&chosen);
                    path.clear();path.push(tip);v=tip;
                    while alternate[v]!=usize::MAX{v=alternate[v];path.push(v);}
                }
                if path.len()<2||p.anchors[v]!=1{feasible=false;break}
                path.reverse();let ci=chains.len();
                // Only the exact initial scalp root may be shared. Independent
                // solver chains cannot diverge at a joint or traverse another
                // immovable authored surface as a supposedly mobile node.
                if path.iter().skip(1).any(|&i|chosen[i]||p.anchors[i]!=0||p.mobility[i]<=0.){feasible=false;break}
                if !path.iter().any(|&a|!chosen[a]){feasible=false;break}
                let Some(chain)=sample_path(g,&path,&from_root,limits)else{feasible=false;break};
                monotone.push(chain.windows(2).all(|w|from_root[w[0]as usize]<from_root[w[1]as usize]));
                let mut i=0;
                for &a in path.iter().skip(1){
                    if i+1<chain.len()&&chain[i+1]as usize==a{i+=1;}
                    chosen[a]=true;guide_seeds.push((a,nodes.len()));nodes.push((a,ci,i));
                }
                chains.push(chain);continue
            }
            // Actual topological coverage is complete. Build bindings only after
            // the whole component qualifies. Multiple guides never cross components.
            let base=out.chains.iter().map(Vec::len).sum::<usize>();if base+chains.iter().map(Vec::len).sum::<usize>()>4096{feasible=false;break}let mut starts=Vec::new();let mut offset=base;for chain in &chains{starts.push(offset);offset+=chain.len();}
            let mut candidates=Vec::with_capacity(mobile.len());
            for &v in &mobile{
                let owner=owners[v];if owner>=nodes.len(){feasible=false;break}
                let (_,ci,ni)=nodes[owner];let chain=&chains[ci];let a=chain[ni] as usize;let q=point(g,v);let mut best=(f32::INFINITY,ni,ni,0.);
                if monotone[ci]{
                    if let Some((i,j,t))=station(g,chain,&from_root,v,limits.max_lateral){
                        candidates.push((v,VertexBinding{guide_a:starts[ci]+i,guide_b:starts[ci]+j,blend:t,mobility:p.mobility[v],rigid:false}));
                        continue
                    }
                }
                if ni>0{let(d,t)=segment(q,point(g,chain[ni-1]as usize),point(g,a));best=(d,ni-1,ni,t);}
                if ni+1<chain.len(){let(d,t)=segment(q,point(g,a),point(g,chain[ni+1]as usize));if d<best.0{best=(d,ni,ni+1,t);}}
                if !best.0.is_finite()||best.0>limits.max_lateral{feasible=false;break}
                candidates.push((v,VertexBinding{guide_a:starts[ci]+best.1,guide_b:starts[ci]+best.2,blend:best.3,mobility:p.mobility[v],rigid:false}));
            }
            if feasible{for (v,b) in candidates{out.vertex_bindings[v]=b;}out.covered_mobile+=mobile.len();out.roots.extend(starts);out.chain_components.extend(std::iter::repeat(pi).take(chains.len()));out.chain_styles.extend(std::iter::repeat(c.style).take(chains.len()));out.chains.extend(chains);}
            break
        }
        if !feasible{out.native_mobile_fallback+=mobile.len();}
    }
    Ok(out)
}
impl GuideLayout {
    /// Gather original evaluated nodes in the exact flattened order consumed
    /// by deform_transient_with_pins. The owning adapter must establish the
    /// pose, topology and vertex order. Failed gathers leave output intact.
    pub fn sample_native(&self, post_skin_vertices: &[Vec3], out: &mut [Vec3]) -> bool {
        if post_skin_vertices.len() != self.vertex_bindings.len()
            || self.chains.is_empty() || self.chains.len() != self.roots.len()
            || self.chains.len() != self.chain_components.len()
            || self.chains.len() != self.chain_styles.len()
            || !(2..=4096).contains(&out.len()) {
            return false;
        }
        let mut offset = 0;
        for (chain, &root) in self.chains.iter().zip(&self.roots) {
            if root != offset || !(2..=128).contains(&chain.len())
                || chain.len() > out.len() - offset { return false; }
            for (i, &index) in chain.iter().enumerate() {
                let Some(&position) = post_skin_vertices.get(index as usize) else { return false; };
                let b = &self.vertex_bindings[index as usize];
                if !position.finite() || (i == 0 && (!b.rigid || b.mobility != 0.0))
                    || (i != 0 && (b.rigid || !(0.0 < b.mobility && b.mobility <= 1.0))) {
                    return false;
                }
            }
            offset += chain.len();
        }
        if offset != out.len() { return false; }
        for (node, &index) in out.iter_mut().zip(self.chains.iter().flatten()) {
            *node = post_skin_vertices[index as usize];
        }
        true
    }

    /// Each independent guide root must remain precisely in the same evaluated
    /// native coordinate frame before its deltas may be used.
    pub fn verify_pins(&self,native:&[Vec3],solved:&[Vec3])->bool{
        !self.roots.is_empty()&&native.len()==solved.len()&&native.len()==self.chains.iter().map(Vec::len).sum()&&
            self.roots.iter().all(|&r|native.get(r).zip(solved.get(r)).is_some_and(|(a,b)|a==b))
    }
}
#[cfg(test)]mod tests{
 use super::*;use crate::profile::ComponentProfile;use crate::classifier::Reason;

 /// Two independent locks attached to a common band. Every cross section
 /// has three vertices, with longitudinal curvature and alternating diagonals.
 fn ribbons(rows:usize,locks:usize,style:ProfileStyle)->(DecodedGeometry,GeneratedProfile){
    let mut positions=Vec::new();let mut triangles=Vec::new();let mut pins=Vec::new();
    let mut mobility=Vec::new();let mut anchors=Vec::new();
    let mut last_pin=0;
    for lock in 0..locks {
        let base=positions.len() as u32;
        for r in 0..=rows{
            let t=r as f32/rows as f32;
            for col in 0..3{
                positions.push([lock as f32*0.08+col as f32*0.01,0.04*(t*4.).sin(),-0.30*t]);
                mobility.push((t*3.).min(1.));anchors.push(u8::from(r==0));
                if r==0 {pins.push(base+col);}
                if r!=0 && col!=0 {
                    let j=base+r as u32*3+col;
                    if r%2==0{triangles.extend([[j-4,j-3,j],[j-4,j,j-1]])}
                    else{triangles.extend([[j-4,j-3,j-1],[j-3,j,j-1]])}
                }
            }
        }
        // The sections meet only via the exact immobile band. No mobile
        // guide must cross it to drive a different lock.
        if lock!=0{
            let connector=positions.len()as u32;
            positions.push([lock as f32*0.08-0.03,0.01,0.]);
            pins.push(connector);mobility.push(0.);anchors.push(1);
            triangles.push([last_pin,connector,base]);
        }
        last_pin=base+2;
    }
    let n=positions.len();
    let g=DecodedGeometry{version:14,shader_hash:0,merge_group:0,sort_order:0,positions,triangles,
        skin:vec![],palette_hashes:vec![],weight_encoding:None};
    let p=GeneratedProfile{status:ProfileStatus::Candidate,mobility,anchors,
        classification_reasons:vec![Reason::Mobile;n],components:vec![ComponentProfile{
        vertex_indices:(0..n as u32).collect(),mobile_vertices:n-pins.len(),anchor_indices:pins,
        style,parameters:style.parameters(),protected_or_ambiguous:false}],original_skinning_unchanged:true};
    (g,p)
 }
 #[test]
 fn wide_merged_band_supports_more_than_32_independent_mobile_locks(){
    let(g,p)=ribbons(5,40,ProfileStyle::LongDrape);
    let limits=derived_limits(&g,ProfileStyle::LongDrape).unwrap();
    let layout=build_guides(&g,&p,limits).unwrap();
    assert_eq!(layout.chains.len(),40);
    assert_eq!(layout.covered_mobile,40*5*3);
    assert_eq!(layout.native_mobile_fallback,0);
    let capped=build_guides(&g,&p,GuideLimits{max_guides_per_component:32,..limits}).unwrap();
    assert_eq!(capped.covered_mobile,0);
    assert_eq!(capped.native_mobile_fallback,40*5*3);
 }
 #[test]
 fn pinned_band_isolates_two_curved_tails_and_preserves_every_section(){
    use crate::{deform::{deform_transient_with_pins,DeformResult,NativePose,PoseKey,SolvedPose},
        runtime::{ActivationProof,HairIdentity}};
    let(g,p)=ribbons(8,2,ProfileStyle::CoherentPonytail);
    let limits=GuideLimits{max_guides_per_component:8,max_nodes_per_guide:16,max_lateral:0.6};
    let layout=build_guides(&g,&p,limits).unwrap();
    assert_eq!(layout.covered_mobile,48);assert_eq!(layout.native_mobile_fallback,0);
    assert_eq!(layout.chains.len(),2);
    assert_eq!(layout.chain_styles,[ProfileStyle::CoherentPonytail;2]);
    let vertices=(0..g.positions.len()).map(|i|point(&g,i)).collect::<Vec<_>>();
    let mut native=vec![Vec3::ZERO;layout.chains.iter().map(Vec::len).sum()];
    assert!(layout.sample_native(&vertices,&mut native));
    let mut solved=native.clone();
    // Contrasting lateral displacements reveal any cross-band owner leak.
    for (c,&start) in layout.chains.iter().zip(&layout.roots){
        let side=if c[0]<27 {1.}else{-1.};
        for j in 1..c.len(){solved[start+j].y+=side*0.003*j as f32;}
    }
    let hair=HairIdentity{sim:1,mesh:2,rig:3,material:4,outfit:1,occult_form:0,lot_generation:1,device_generation:1,instance_generation:1,lod:0};
    let key=PoseKey{hair,pose_generation:1,topology_generation:1};
    let proof=ActivationProof{installed_patch_verified:true,renderer_verified:true,exact_hair_draw_verified:true,
        actual_pose_and_morph_generation_verified:true,exclusive_deformation_ownership_verified:true,..ActivationProof::default()};
    let mut out=vertices.clone();
    let apply=|s:&[Vec3],dst:&mut[Vec3]|deform_transient_with_pins(proof,&NativePose{key,vertices:&vertices,guides:&native},
        &SolvedPose{source:key,guides:s,accepted_contact:true},&layout.vertex_bindings,&layout.roots,0.15,dst);
    assert_eq!(apply(&solved,&mut out),DeformResult::Applied{changed_vertices:48});
    for &v in &p.components[0].anchor_indices{assert_eq!(out[v as usize],vertices[v as usize]);}
    for lock in 0..2 {
        for r in 1..=8 {
            let s=lock*27+r*3;
            assert_eq!(out[s].y,out[s+1].y);assert_eq!(out[s].y,out[s+2].y);
            assert_eq!(out[s].y>vertices[s].y,lock==0);
        }
    }
    solved[layout.roots[1]].x+=0.001;
    let old=out.clone();
    assert_eq!(apply(&solved,&mut out),DeformResult::NativeStale);
    assert_eq!(old,out);
 }
 #[test]
 fn automatically_classified_cropped_and_long_strips_keep_distinct_motion(){
    use crate::profile::{generate_profile,scalp_distances,ProfileEvidence,AuthorStyle,RegionEvidence,
        SkinWeights,WeightEncoding,RigBone,BoneRole};
    let mut tip_mobility=Vec::new();
    for (length,style) in [(0.049,ProfileStyle::ShortAnchored),(0.30,ProfileStyle::LongDrape)]{
        let(mut g,_)=ribbons(8,1,style);
        for pos in &mut g.positions{pos[1]*=length/0.30;pos[2]*=length/0.30;}
        g.skin=vec![SkinWeights{palette_indices:[0;4],weights:[1.,0.,0.,0.]};g.positions.len()];
        g.weight_encoding=Some(WeightEncoding::NormalizedU8);g.palette_hashes.push(7);
        let distances=scalp_distances(&g.positions,&[[-1.,-1.,0.],[1.,-1.,0.],[0.,1.,0.]],&[[0,1,2]],true).unwrap();
        let ev=ProfileEvidence{trusted_casp_hair:true,exact_rig_binding:true,exact_scalp_bind_space:true,
            rig_bones:&[RigBone{hash:7,role:BoneRole::Scalp}],regions:RegionEvidence::VerifiedHairOnly,
            authored_style:AuthorStyle::Unspecified};
        let mut p=generate_profile(&g,&distances,ev,crate::classifier::Config::default());
        let limits=derived_limits(&g,style).unwrap();
        let layout=build_guides(&g,&p,limits).unwrap();
        assert_eq!(layout.chain_styles,[style]);
        assert_eq!(layout.covered_mobile,p.components[0].mobile_vertices);
        assert_eq!(layout.native_mobile_fallback,0);
        for (i,&pin) in p.anchors.iter().enumerate(){
            if pin!=0{assert!(layout.vertex_bindings[i].rigid)}
        }
        tip_mobility.push(layout.vertex_bindings.last().unwrap().mobility);
        *p.anchors.last_mut().unwrap()=1;
        assert_eq!(build_guides(&g,&p,limits).unwrap_err(),GuideBuildError::Invalid);
    }
    assert!(tip_mobility[0]>0.&&tip_mobility[0]<tip_mobility[1]);
 }
 #[test]
 fn dense_alpha_card_keeps_every_follower_after_bounded_resampling(){
    let(mut g,p)=ribbons(180,1,ProfileStyle::AlphaCard);
    let limits=GuideLimits{max_guides_per_component:8,max_nodes_per_guide:24,max_lateral:0.03};
    let l=build_guides(&g,&p,limits).unwrap();
    assert_eq!(l.covered_mobile,540);assert_eq!(l.native_mobile_fallback,0);
    assert_eq!(l.chains.len(),1);assert_eq!(l.chains[0].len(),24);
    for row in l.vertex_bindings.chunks_exact(3){
        assert_eq!(row[0],row[1]);assert_eq!(row[1],row[2]);
    }
    g.triangles.reverse();
    let r=build_guides(&g,&p,limits).unwrap();
    assert_eq!(l.chains,r.chains);assert_eq!(l.vertex_bindings,r.vertex_bindings);
 }

 #[test]fn actual_graph_path_and_pinned_input_are_immutable(){
  let mut geom=DecodedGeometry{version:14,shader_hash:0,merge_group:0,sort_order:0,positions:vec![[0.,0.,0.],[0.,0.,-1.],[0.1,0.,-1.],[0.,0.,-2.],[0.1,0.,-2.]],triangles:vec![[0,1,2],[1,3,4],[1,4,2]],skin:vec![],palette_hashes:vec![],weight_encoding:None};
  let p=GeneratedProfile{status:ProfileStatus::Candidate,mobility:vec![0.,0.5,0.5,1.,1.],anchors:vec![1,0,0,0,0],classification_reasons:vec![Reason::AmbiguousComponent;5],components:vec![ComponentProfile{vertex_indices:vec![0,1,2,3,4],anchor_indices:vec![0],style:ProfileStyle::LongDrape,parameters:ProfileStyle::LongDrape.parameters(),mobile_vertices:4,protected_or_ambiguous:false}],original_skinning_unchanged:true};
  let original=geom.positions.clone();let l=build_guides(&geom,&p,GuideLimits{max_guides_per_component:4,max_nodes_per_guide:16,max_lateral:0.5}).unwrap();
  assert_eq!(l.covered_mobile,4);assert_eq!(l.native_mobile_fallback,0);assert!(l.vertex_bindings[0].rigid);
  let native=l.chains.iter().flatten().map(|&v|point(&geom,v as usize)).collect::<Vec<_>>();assert!(l.verify_pins(&native,&native));assert_eq!(geom.positions,original);
  let mut posed:Vec<_>=(0..geom.positions.len()).map(|v|point(&geom,v)+Vec3::new(1.,2.,3.)).collect();
  let mut sampled=vec![Vec3::ZERO;native.len()];
  assert!(l.sample_native(&posed,&mut sampled));
  for (s,&p) in sampled.iter().zip(&native){assert_eq!(*s,p+Vec3::new(1.,2.,3.));}
  let frozen=sampled.clone();
  posed[*l.chains.last().unwrap().last().unwrap() as usize].y=f32::NAN;
  assert!(!l.sample_native(&posed,&mut sampled));
  assert_eq!(sampled,frozen);
  geom.triangles.clear();let l=build_guides(&geom,&p,GuideLimits{max_guides_per_component:4,max_nodes_per_guide:16,max_lateral:0.5}).unwrap();assert_eq!(l.native_mobile_fallback,4);
 }
}
