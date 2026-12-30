//! Test-only full indexed geometry. The actor, basis and separated floor
//! capsule are synthetic. No game ownership, draw or live contact evidence.
use crate::{
    capsule::Capsule,
    classifier::Config,
    guide_builder::derived_limits,
    instance::{fixture::Fixture, PosedInstance},
    post_skin::Scratch,
    profile::*,
    solver::Vec3,
};
use std::io::Read;

#[test]
#[ignore = "requires local streamed EA/CC neutral geometry"]
fn private_mesh_motion() {
    let mut stream = std::io::stdin().lock();
    let mut read = || {
        let mut bytes = [0; 4];
        stream.read_exact(&mut bytes).unwrap();
        let len = u32::from_le_bytes(bytes) as usize;
        assert!((1..=128 * 1024 * 1024).contains(&len));
        let mut data = vec![0; len];
        stream.read_exact(&mut data).unwrap();
        data
    };
    let cfg = Config::default();
    let rig = decode_rig(&read()).unwrap();
    let head = decode_geom_resource(&read(), &cfg).unwrap();
    let mut failures = 0;
    for ordinal in 0..12 {
        let g = decode_geom_resource(&read(), &cfg).unwrap();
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
        let layout = crate::seams::bindings(&g, &p, derived_limits(&g, style).unwrap()).unwrap();
        assert_eq!(layout.native_mobile_fallback, 0);
        let mut f = Fixture::new();
        let native: Vec<_> = g
            .positions
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, -z, y))
            .collect();
        let n = native.len();
        f.draw.stride = 36;
        f.draw.vertex_count = n as u32;
        f.draw.args.index_count = 3 * g.triangles.len() as u32;
        f.cfg.dt = 1. / 120.;
        let mut actor =
            PosedInstance::new(f.draw, 1, &native, layout, g.triangles.clone(), 1).unwrap();
        let normals = vec![Vec3::new(1., 0., 0.); n];
        let tangents = vec![Vec3::new(0., 1., 0.); n];
        let mut scratch = Scratch::new(n).unwrap();
        let a = Vec3::new(-0.5, 0., 0.);
        let b = Vec3::new(0.5, 0., 0.);
        let floor = [Capsule {
            previous_a: a,
            current_a: a,
            previous_b: b,
            current_b: b,
            radius: 0.01,
        }];
        let mut moved = native.clone();
        let mut peak = 0f32;
        let mut failed = 0;
        let mut max_vertices = 0;
        for tick in 1..=240 {
            let t = (tick as f32 / 12.).min(1.);
            for (v, orig) in moved.iter_mut().zip(&native) {
                v.x = orig.x + 0.01 * t * t * (3. - 2. * t);
            }
            let mut input = f.input();
            input.surfaces = &[];
            input.capsules = &floor;
            input.vertices = &moved;
            input.tick = 1 + tick;
            input.draw.pose_generation = 5 + tick;
            input.draw.collider_generation = 7 + tick;
            input.evidence.mesh.previous_collider_generation = 6 + tick;
            input.evidence.mesh.current_collider_generation = 7 + tick;
            if let Err(e) = actor.step(input) {
                println!("{ordinal} step {tick}: {e:?}");
                failed += 1;
                break;
            }
            let packet = match scratch.prepare(&actor, input.draw, input.tick, &normals, &tangents)
            {
                Ok(packet) => packet,
                Err(e) => {
                    if failed == 0 {
                        println!("{ordinal} packet {tick}: {e:?}");
                    }
                    failed += 1;
                    continue;
                }
            };
            max_vertices = max_vertices.max(actor.changed_vertices());
            for (i, delta) in packet.changes().iter().enumerate() {
                if p.anchors[i] != 0 {
                    assert_eq!(*delta, Default::default())
                }
                peak = peak.max(delta.position[0].abs());
            }
        }
        println!(
            "case={ordinal} {style:?} n={n} changed={max_vertices} peak={peak} failed={failed}"
        );
        if peak <= 0. || failed != 0 {
            failures += 1;
        }
    }
    assert_eq!(failures, 0);
}
