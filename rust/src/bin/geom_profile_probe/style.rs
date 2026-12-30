//! Read-only bind-geometry tests. No actor, rendered pose or contact claim.
use std::io::{self, Read, Write};
use ts4_hair_physics::{
    capsule::ProjectionConfig,
    classifier::Config,
    guide_builder::{derived_limits, GuideLayout},
    profile::{
        self, AuthorStyle, CasPart, DecodedGeometry, DecodedRig, ProfileEvidence, ProfileStyle,
        RegionEvidence, ResourceKey,
    },
    solver::{self, DrivenGuide, Vec3},
};
#[path = "coverage.rs"]
mod coverage;
use coverage::Mask;
#[derive(Default)]
struct Scene {
    mask: Option<Mask>,
    rigs: Vec<DecodedRig>,
    head: Option<CasPart>,
    hair: Option<CasPart>,
    pts: Vec<[f32; 3]>,
    faces: Vec<[u32; 3]>,
}
#[derive(Default)]
struct Metrics {
    strands: usize,
    moving_strands: usize,
    rejected: usize,
    strand_status: String,
    peak: f32,
    tail_peak: f32,
    tail_checks: usize,
    root_error: f32,
    residual: f32,
    checks: usize,
    failed: usize,
    tail_length: f32,
}
fn measure(
    g: &DecodedGeometry,
    layout: &GuideLayout,
    uv: Option<&[[f32; 2]]>,
    pins: &[u8],
    mask: Option<&Mask>,
) -> Metrics {
    let mut result = Metrics::default();
    let mut deltas = Vec::new();
    // An inertial control with no gravity separates head motion from initial drape.
    let motion = solver::Config {
        gravity: 0.,
        ..solver::Config::default()
    };
    let proj = ProjectionConfig::default();
    for (chain, &style) in layout.chains.iter().zip(&layout.chain_styles) {
        let rest = chain
            .iter()
            .map(|&i| {
                let [x, y, z] = g.positions[i as usize];
                Vec3::new(x, -z, y)
            })
            .collect::<Vec<_>>();
        let length = rest.windows(2).map(|p| (p[1] - p[0]).length()).sum::<f32>();
        if style == ProfileStyle::CoherentPonytail {
            result.tail_length = result.tail_length.max(length);
        }
        let Some(mut guide) = DrivenGuide::new_styled(rest.clone(), 0, style.solver_kind()) else {
            result.failed += 1;
            continue;
        };
        let mut old = rest.clone();
        let mut new = rest.clone();
        let params = style.parameters().solver;
        for step in 1..=240 {
            let t = (step as f32 / 12.).min(1.);
            let dx = 0.010 * t * t * (3. - 2. * t);
            for (v, p) in new.iter_mut().zip(&rest) {
                v.x = p.x + dx;
            }
            if guide
                .step_posed(
                    &old,
                    &new,
                    Vec3::ZERO,
                    &[],
                    &motion,
                    &params,
                    &proj,
                    |_, _, _, _| true,
                    |_, _, _, _, _, _| true,
                )
                .is_err()
            {
                result.failed += 1;
                break;
            }
            result.root_error = result
                .root_error
                .max((guide.positions()[0] - new[0]).length());
            let last = chain.len() - 1;
            let d = (guide.positions()[last] - new[last]).length();
            if style == ProfileStyle::CoherentPonytail {
                result.tail_peak = result.tail_peak.max(d);
                result.tail_checks += 1;
            }
            result.peak = result.peak.max(d);
            if step == 12 {
                deltas.extend(guide.positions().iter().zip(&new).map(|(&p, &n)| p - n));
            }
            if step == 240 {
                result.residual = result.residual.max(d);
            }
            result.checks += 1;
            std::mem::swap(&mut old, &mut new);
        }
    }
    if result.failed>0 {result.strand_status="ChainRejected".into();return result;}
    result.strand_status = "NoVerifiedUv".into();
    if let Some(tex) = uv {
        measure_strands(g, tex, pins, layout, &deltas, &mut result, mask);
    }
    result
}
impl Scene {
    fn read(&mut self, tag: &[u8], data: &[u8]) -> Result<String, &'static str> {
        let cfg = Config::default();
        let key = ResourceKey {
            kind: u32::from_le_bytes(data[0..4].try_into().unwrap()),
            group: u32::from_le_bytes(data[4..8].try_into().unwrap()),
            instance: u64::from_le_bytes(data[8..16].try_into().unwrap()),
        };
        let bytes = &data[16..];
        match tag {
            b"RIG " if key.kind == 0x8eaf13de && self.rigs.len() < 64 => {
                self.rigs
                    .push(profile::decode_rig(bytes).map_err(|_| "rig")?);
            }
            b"HEAD" | b"CASP" if key.kind == 0x034aeecb => {
                let head = tag == b"HEAD";
                self.hair = None;
                self.mask = None;
                if head {
                    self.head = None;
                    self.pts.clear();
                    self.faces.clear();
                }
                let part = profile::decode_casp(bytes).map_err(|_| "casp")?;
                if head && part.body_type == 3 {
                    self.head = Some(part);
                } else if !head && part.body_type == 2 {
                    self.hair = Some(part);
                } else {
                    return Err("role");
                }
            }
            b"SCAL" => {
                if !self
                    .head
                    .as_ref()
                    .and_then(|h| h.lods.get(&0))
                    .is_some_and(|v| v.contains(&key))
                {
                    return Err("head_link");
                }
                let g = profile::decode_geom_resource(bytes, &cfg).map_err(|_| "scalp_geom")?;
                if self.pts.len() + g.positions.len() > 250000
                    || self.faces.len() + g.triangles.len() > 100000
                {
                    return Err("head_limit");
                }
                let offset = self.pts.len() as u32;
                self.faces
                    .extend(g.triangles.iter().map(|t| t.map(|i| i + offset)));
                self.pts.extend(g.positions);
            }
            b"MASK" => {
                if self.mask.is_some()
                    || !self
                        .hair
                        .as_ref()
                        .is_some_and(|part| part.links_hair(0, key))
                {
                    self.hair = None;
                    self.mask = None;
                    return Err("mask_link");
                }
                match Mask::new(key, bytes) {
                    Ok(m) => self.mask = Some(m),
                    Err(err) => {
                        self.hair = None;
                        return Err(err);
                    }
                }
            }
            b"GEOM" => {
                let mask = self.mask.take();
                let part = self.hair.take().ok_or("missing_hair")?;
                if !part.links_hair(0, key) {
                    return Err("hair_link");
                }
                let (g, uv) = profile::decode_surface(bytes, &cfg).map_err(|_| "hair_geom")?;
                if mask
                    .as_ref()
                    .is_some_and(|m| m.mesh != key || m.shader != g.shader_hash)
                {
                    return Err("mask_identity");
                }
                let rigs: Vec<_> = self
                    .rigs
                    .iter()
                    .filter(|r| r.bind_palette(&g).is_ok())
                    .collect();
                let rig = rigs.first().ok_or("missing_rig")?;
                let roles = |r: &DecodedRig| {
                    g.palette_hashes
                        .iter()
                        .map(|hash| r.roles().iter().find(|b| b.hash == *hash).map(|b| b.role))
                        .collect::<Vec<_>>()
                };
                let mapped = roles(rig);
                if rigs.iter().any(|r| roles(r) != mapped) {
                    return Err("conflicting_rig_roles");
                }
                let distances =
                    profile::scalp_distances(&g.positions, &self.pts, &self.faces, true)
                        .map_err(|_| "scalp")?;
                let p = profile::generate_profile(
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
                let tie = p
                    .components
                    .iter()
                    .any(|c| c.style == ProfileStyle::CoherentPonytail);
                let style = if tie {
                    ProfileStyle::CoherentPonytail
                } else {
                    p.components
                        .iter()
                        .max_by_key(|c| c.mobile_vertices)
                        .ok_or("profile")?
                        .style
                };
                let mobile = p.mobility.iter().filter(|&&w| w > 0.).count();
                let anchors = p.anchors.iter().filter(|&&a| a != 0).count();
                let limits = derived_limits(&g, style).ok_or("edge_scale")?;
                let layout = ts4_hair_physics::seams::bindings(&g, &p, limits);
                let (guides, fallback, m) = match layout {
                    Ok(l) => (
                        l.chains.len(),
                        l.native_mobile_fallback,
                        measure(&g, &l, uv.as_deref(), &p.anchors, mask.as_ref()),
                    ),
                    Err(_) => (0, mobile, Metrics {
                        strand_status: "NoGuideLayout".into(),
                        ..Metrics::default()
                    }),
                };
                return Ok(format!(
                    r#"{{"ok":true,"vertices":{},"triangles":{},"compatible_rigs":{},"anchors":{},"mobile":{},"guides":{},"native_fallback":{},"detected_style":"{:?}","tie":{},"tail_length":{},"tail_peak_displacement":{},"tail_checks":{},"chain_checks":{},"chain_failures":{},"peak_displacement":{},"residual":{},"root_error":{},"opaque_test_strands":{},"masked_test_strands":{},"source_mask":{},"moving_strands":{},"rejected_paths":{},"strand_status":"{}","live_verified":false}}"#,
                    g.positions.len(),
                    g.triangles.len(),
                    rigs.len(),
                    anchors,
                    mobile,
                    guides,
                    fallback,
                    style,
                    tie,
                    m.tail_length,
                    m.tail_peak,
                    m.tail_checks,
                    m.checks,
                    m.failed,
                    m.peak,
                    m.residual,
                    m.root_error,
                    if mask.is_none() { m.strands } else { 0 },
                    if mask.is_some() { m.strands } else { 0 },
                    mask.is_some(),
                    m.moving_strands,
                    m.rejected,
                    m.strand_status
                ));
            }
            _ => return Err("unexpected_frame"),
        }
        Ok(r#"{"ok":true,"live_verified":false}"#.into())
    }
}
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene::default();
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    loop {
        let mut header = [0; 8];
        if input.read(&mut header[..1])? == 0 {
            break;
        }
        input.read_exact(&mut header[1..])?;
        let size = u32::from_le_bytes(header[4..].try_into()?) as usize;
        if !(17..=128 * 1024 * 1024).contains(&size) {
            return Err("invalid length".into());
        }
        let mut data = vec![0; size];
        input.read_exact(&mut data)?;
        let line = scene.read(&header[..4], &data).unwrap_or_else(|why| {
            // A rejected input must never inherit an earlier part or source mask.
            scene.hair = None;
            scene.mask = None;
            if matches!(&header[..4], b"HEAD" | b"SCAL" | b"RIG ") {
                scene = Scene::default();
            }
            format!(r#"{{"ok":false,"error":"{why}","live_verified":false}}"#)
        });
        writeln!(out, "{line}")?;
        out.flush()?;
    }
    Ok(())
}

/// Geometric feasibility test on an isolated fixture surface. It borrows
/// actual GEOM topology and UVs and has no game actor, material or draw ticket.
fn measure_strands(
    g: &DecodedGeometry,
    uv: &[[f32; 2]],
    pins: &[u8],
    layout: &GuideLayout,
    deltas: &[Vec3],
    m: &mut Metrics,
    mask: Option<&Mask>,
) {
    use ts4_hair_physics::{
        material::{MaterialEvidence, MaterialRole},
        runtime::HairIdentity,
        strands::{Chart, Coverage, StrandKey, StrandPlan, StrandSource},
    };
    let vertices: Vec<_> = g
        .positions
        .iter()
        .map(|&[x, y, z]| Vec3::new(x, -z, y))
        .collect();
    if uv.len() != vertices.len()
        || deltas.len() != layout.chains.iter().map(Vec::len).sum::<usize>()
    {
        return;
    }
    let charts: Vec<_> = g
        .triangles
        .iter()
        .map(|t| Chart {
            island: 1,
            uv: Some(t.map(|i| uv[i as usize])),
        })
        .collect();
    // Local test surface uses the verified source mip or a plain opaque control.
    // Edge traversal also requires same-index UV continuity and winding.
    let key = StrandKey {
        hair: HairIdentity {
            sim: 1,
            mesh: 1,
            rig: 1,
            material: 1,
            outfit: 0,
            occult_form: 0,
            lot_generation: 1,
            device_generation: 1,
            instance_generation: 1,
            lod: 0,
        },
        topology_generation: 1,
        material_revision: 1,
    };
    let src = StrandSource {
        key,
        vertices: &vertices,
        triangles: &g.triangles,
        guides: layout,
        anchors: pins,
        charts: &charts,
        coverage: match mask {
            Some(m) => Coverage::VerifiedMask {
                width: m.width,
                height: m.height,
                cells: &m.cells,
            },
            None if g.shader_hash == 0x5eda9cde => Coverage::Unverified,
            None => Coverage::VerifiedOpaque,
        },
        material: MaterialEvidence {
            role: MaterialRole::HairOnly,
            exact_identity: true,
            role_verified: true,
            trusted_hair_semantic: true,
            isolated_hair_geometry: true,
            hair_only_mask_verified: mask.is_some(),
            ..MaterialEvidence::default()
        },
    };
    let plan = match StrandPlan::build(src, 42, 8) {
        Ok(p) => p,
        Err(e) => {
            m.strand_status = format!("{e:?}");
            return;
        }
    };
    let realized: Vec<_> = vertices
        .iter()
        .zip(&layout.vertex_bindings)
        .map(|(&p, b)| {
            if b.rigid || b.mobility == 0. {
                p
            } else {
                p + (deltas[b.guide_a] * (1. - b.blend) + deltas[b.guide_b] * b.blend) * b.mobility
            }
        })
        .collect();
    let mut a = vec![Vec3::ZERO; plan.point_count()];
    let mut b = a.clone();
    if plan.sample(key, &vertices, &vertices, &mut a).is_err()
        || plan.sample(key, &vertices, &realized, &mut b).is_err()
    {
        m.strand_status = "SampleFailure".into();
        return;
    }
    for line in plan.strands() {
        let i = line.points.start;
        if a[i] != b[i] {
            m.strand_status = "AnchorDrift".into();
            return;
        }
        if line.points.clone().any(|i| (a[i] - b[i]).length() > 1.0e-7) {
            m.moving_strands += 1;
        }
    }
    m.strands = plan.strands().len();
    m.rejected = plan.rejected_paths();
    m.strand_status = "Sampled".into();
}
