//! Matched solver trajectory; compare with tests/parity.cpp using the provided script.
use ts4_hair_physics::solver::*;
fn main() {
    for mode in 0..2 {
        let mut g = Guide::default();
        assert!(initialize(&mut g, vec![Vec3::ZERO, Vec3::new(0.,0.,-0.1), Vec3::new(0.,0.,-0.2), Vec3::new(0.,0.,-0.3)]));
        let c = Config::default();
        let mut spheres = vec![];
        if mode == 1 { spheres.push(Sphere { center: Vec3::new(0.02,0.,-0.18), radius: 0.035 }); }
        for i in 0..600 {
            let r = 0.02 * (i as f32 * 0.025).sin();
            assert!(step(&mut g, Vec3::new(r,0.,0.), Vec3::new(3.,0.,0.), &spheres, &c));
            for p in &g.position { println!("{mode},{i},{:.9},{:.9},{:.9}", p.x,p.y,p.z); }
        }
    }
}
