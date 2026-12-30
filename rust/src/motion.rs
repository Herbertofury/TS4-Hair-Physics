//! One simulation owner per qualified instance. Sample the game simulation
//! clock and post-skin world positions, never present timing or clip space.
//! Drawing additional passes of the same tick must not advance dynamics.
use crate::{
    instance::{FrameError, PosedInstance, StepInput},
    solver::Vec3,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    InvalidPose,
    InvalidClock,
    Stale,
    Unverified,
    Solve(FrameError),
}

fn unit(v: Vec3) -> Result<Vec3, Error> {
    let length = v.length();
    if !length.is_finite() || length <= 1e-7 {
        return Err(Error::InvalidPose);
    }
    Ok(v / length)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldRoot {
    pub position: Vec3,
    axes: [Vec3; 3],
}

impl WorldRoot {
    /// Exact local-to-world affine rows, matching skin::Scratch. The caller
    /// qualifies the transform source and space independently. Do not supply
    /// a view, view-projection, transposed or camera-relative transform.
    pub fn from_matrix(rows: [[f32; 4]; 4], local: Vec3) -> Result<Self, Error> {
        if rows[3] != [0., 0., 0., 1.] || !rows.iter().flatten().all(|x| x.is_finite()) {
            return Err(Error::InvalidPose);
        }
        let axis = |i: usize| Vec3::new(rows[0][i], rows[1][i], rows[2][i]);
        let axes = [unit(axis(0))?, unit(axis(1))?, unit(axis(2))?];
        // Positive per-axis scale is removed only from rotation measurement.
        // Reject a mirrored or sheared frame rather than inferring a rotation.
        if axes[0].dot(axes[1]).abs() > 1e-4
            || axes[1].dot(axes[2]).abs() > 1e-4
            || axes[0].dot(axes[2]).abs() > 1e-4
            || axes[0].cross(axes[1]).dot(axes[2]) < 0.9999
        {
            return Err(Error::InvalidPose);
        }
        let point = |i: usize| {
            let r = rows[i];
            Vec3::new(r[0], r[1], r[2]).dot(local) + r[3]
        };
        let position = Vec3::new(point(0), point(1), point(2));
        if !position.finite() {
            return Err(Error::InvalidPose);
        }
        Ok(Self { position, axes })
    }

    /// Three corresponding non-collinear scalp anchors in native world space.
    /// Use stable registered anchors, never solved hair tips or camera axes.
    pub fn from_anchors(position: Vec3, along: Vec3, in_plane: Vec3) -> Result<Self, Error> {
        let x = unit(along - position)?;
        let normal = x.cross(unit(in_plane - position)?);
        if normal.length() < 1e-3 {
            return Err(Error::InvalidPose);
        }
        let z = unit(normal)?;
        Ok(Self {
            position,
            axes: [x, unit(z.cross(x))?, z],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Confirmed simulation ticks per game second. Tick deltas account for
    /// speed changes. Do not multiply by a separate playback-speed factor.
    pub ticks_per_second: u32,
    /// In the same verified world units as the root.
    pub teleport_distance: f32,
    /// Radians, strictly below pi because a half-turn is ambiguous.
    pub maximum_turn: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kinematics {
    pub dt: f32,
    pub velocity: Vec3,
    /// Midpoint difference of successive interval velocities. None until
    /// there are two real intervals, avoiding a fictitious stationary start.
    pub acceleration: Option<Vec3>,
    pub angular_velocity: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    Disabled,
    PauseDiscontinuity,
    TimeGap,
    Teleport,
    Turn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Advanced(Kinematics),
    SamePose,
    Paused,
    /// Render native and create a new PosedInstance on the next fresh pose.
    Rebind(Reset),
}

pub struct MotionDriver {
    instance: PosedInstance,
    root_vertex: usize,
    root: WorldRoot,
    limits: Limits,
    last: Option<Kinematics>,
    last_style: Option<Option<u64>>,
    reset: Option<Reset>,
}

impl MotionDriver {
    /// Bind once off the render thread. The root index must be an exact
    /// verified guide anchor in the current order, not a nearest-neighbor hit.
    pub fn new(
        instance: PosedInstance,
        root_vertex: usize,
        root: WorldRoot,
        limits: Limits,
    ) -> Result<Self, Error> {
        if limits.ticks_per_second == 0
            || !limits.teleport_distance.is_finite()
            || limits.teleport_distance <= 0.
            || limits.maximum_turn <= 0.
            || !(0.0..std::f32::consts::PI).contains(&limits.maximum_turn)
        {
            return Err(Error::InvalidClock);
        }
        let (_, _, source, _, bindings) = instance.stream_data();
        if source.get(root_vertex) != Some(&root.position)
            || !bindings
                .get(root_vertex)
                .is_some_and(|b| b.rigid && b.mobility == 0.)
            || !instance
                .guides()
                .iter()
                .any(|g| g.positions().first() == Some(&root.position))
        {
            return Err(Error::InvalidPose);
        }
        Ok(Self {
            instance,
            root_vertex,
            root,
            limits,
            last: None,
            last_style: None,
            reset: None,
        })
    }

    /// Only consume the certified result on Advanced or a verified repeat of
    /// that tick. A rebind or error never licenses drawing the prior sample.
    pub fn instance(&self) -> &PosedInstance {
        &self.instance
    }
    pub fn last_motion(&self) -> Option<Kinematics> {
        self.last
    }

    fn rebind(&mut self, reason: Reset) -> Result<Outcome, Error> {
        self.reset = Some(reason);
        self.last = None;
        Ok(Outcome::Rebind(reason))
    }

    /// The binding and multi-pass checks in post_skin::Scratch remain
    /// mandatory. SamePose suppresses only the duplicate simulation work.
    /// input.inertia is reserved for independent external acceleration.
    /// step_posed already preserves world momentum relative to moving roots,
    /// so adding a second negative root acceleration would double the lag.
    pub fn step(
        &mut self,
        input: StepInput<'_>,
        root: WorldRoot,
        paused: bool,
        style_id: Option<u64>,
        game_wetness: f32,
    ) -> Result<Outcome, Error> {
        if let Some(reason) = self.reset {
            return Ok(Outcome::Rebind(reason));
        }
        let (owner, frame, previous, _, _) = self.instance.stream_data();
        let d = input.draw;
        if !input.proof.verified() || !d.valid() {
            return Err(Error::Unverified);
        }
        if style_id == Some(0)
            || self.last_style.is_some_and(|last| last != style_id)
            || d.hair != owner.hair
            || d.context_generation != owner.context_generation
            || d.topology_generation != owner.topology_generation
            || d.vertex_count != owner.vertex_count
            || d.args.index_count != owner.args.index_count
            || input.tick < frame.tick
            || d.pose_generation < frame.pose_generation
            || d.collider_generation < frame.collider_generation
        {
            return Err(Error::Stale);
        }
        if input.vertices.get(self.root_vertex) != Some(&root.position) {
            return Err(Error::InvalidPose);
        }
        let same_revision = d.pose_generation == frame.pose_generation;
        if same_revision && (previous != input.vertices || self.root != root) {
            return Err(Error::Stale);
        }
        // A paused game may repeat a pose indefinitely after a UI toggle.
        // Never reuse the cached response with simulation disabled.
        if input.tick == frame.tick {
            let controls = crate::settings::current(d.hair.sim, style_id.unwrap_or(0))
                .ok_or(Error::Solve(FrameError::Busy))?;
            if controls.enabled == 0 || controls.strength == 0. {
                return self.rebind(Reset::Disabled);
            }
        }
        if paused {
            if input.tick != frame.tick
                || !same_revision
                || d.collider_generation != frame.collider_generation
            {
                return self.rebind(Reset::PauseDiscontinuity);
            }
            return Ok(Outcome::Paused);
        }
        if input.tick == frame.tick {
            if !same_revision || d.collider_generation != frame.collider_generation {
                return Err(Error::Stale);
            }
            return Ok(Outcome::SamePose);
        }
        let ticks = input.tick - frame.tick;
        let dt = (ticks as f64 / self.limits.ticks_per_second as f64) as f32;
        if dt < 1e-6 {
            return Err(Error::InvalidClock);
        }
        if dt > 1. / 15. {
            return self.rebind(Reset::TimeGap);
        }
        let travel = root.position - self.root.position;
        if travel.length() > self.limits.teleport_distance {
            return self.rebind(Reset::Teleport);
        }

        // Axis-angle of R_current * R_previous^T, expressed in world axes.
        let mut trace = 0.;
        let mut axis = Vec3::ZERO;
        for (a, b) in self.root.axes.into_iter().zip(root.axes) {
            trace += a.dot(b);
            axis += a.cross(b);
        }
        axis = axis * 0.5;
        let sin = axis.length();
        let angle = sin.atan2((trace - 1.) * 0.5);
        if angle > self.limits.maximum_turn {
            return self.rebind(Reset::Turn);
        }
        let velocity = travel / dt;
        let motion = Kinematics {
            dt,
            velocity,
            acceleration: self
                .last
                .map(|old| (velocity - old.velocity) * (2. / (dt + old.dt))),
            angular_velocity: if sin > 1e-7 {
                axis * (angle / sin / dt)
            } else {
                axis / dt
            },
        };
        if !velocity.finite()
            || !motion.angular_velocity.finite()
            || motion.acceleration.is_some_and(|a| !a.finite())
        {
            return Err(Error::InvalidPose);
        }
        let cfg = crate::solver::Config { dt, ..*input.cfg };
        let result = self
            .instance
            .step_configured(StepInput { cfg: &cfg, ..input }, style_id, game_wetness)
            .map_err(Error::Solve)?;
        if result.is_none() {
            return self.rebind(Reset::Disabled);
        }
        // Commit the motion cursor only after solver, contacts and the final
        // realized mesh proof have all succeeded. Failed samples are retryable.
        self.root = root;
        self.last = Some(motion);
        self.last_style = Some(style_id);
        Ok(Outcome::Advanced(motion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capsule::Capsule, instance::fixture::Fixture, profile::SkinWeights, skin};

    fn matrix(x: f32, turn: f32) -> [[f32; 4]; 4] {
        let (s, c) = turn.sin_cos();
        [
            [c, -s, 0., x],
            [s, c, 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ]
    }
    fn root(x: f32, turn: f32) -> WorldRoot {
        WorldRoot::from_matrix(matrix(x, turn), Vec3::ZERO).unwrap()
    }
    fn driver(f: &Fixture) -> MotionDriver {
        MotionDriver::new(
            f.instance(),
            0,
            root(0., 0.),
            Limits {
                ticks_per_second: 120,
                teleport_distance: 0.25,
                maximum_turn: 2.5,
            },
        )
        .unwrap()
    }
    fn step(
        driver: &mut MotionDriver,
        f: &Fixture,
        tick: u64,
        x: f32,
        angle: f32,
        max: f32,
    ) -> Result<Outcome, Error> {
        let mut input = f.input();
        let (s, c) = angle.sin_cos();
        let vertices = f
            .vertices
            .map(|p| Vec3::new(p.x * c - p.y * s + x, p.x * s + p.y * c, p.z));
        let point = Vec3::new(1., 0., 0.);
        let caps = [Capsule {
            previous_a: point,
            previous_b: point,
            current_a: point,
            current_b: point,
            radius: 0.1,
        }];
        input.vertices = &vertices;
        input.tick = tick;
        input.max_displacement = max;
        input.surfaces = &[];
        input.capsules = &caps;
        input.draw.pose_generation = tick + 4;
        input.draw.collider_generation = tick + 6;
        input.evidence.mesh.previous_collider_generation =
            driver.instance().frame().collider_generation;
        input.evidence.mesh.current_collider_generation = tick + 6;
        driver.step(input, root(x, angle), false, None, 0.)
    }

    #[test]
    fn nonuniform_step_acceleration_rotation_and_transactional_retry() {
        let f = Fixture::new();
        let mut d = driver(&f);
        let dt = 1. / 120.;
        // x(t) = 3t² -> a=6. Pose intervals are one and then two ticks.
        let Outcome::Advanced(first) = step(&mut d, &f, 2, 3. * dt * dt, dt, 0.1).unwrap() else {
            panic!()
        };
        assert_eq!(first.dt, dt);
        assert_eq!(first.acceleration, None);
        assert!((first.angular_velocity.z - 1.).abs() < 1e-5);
        let previous = d.instance().frame().positions.clone();
        assert!(matches!(
            step(&mut d, &f, 4, 27. * dt * dt, 3. * dt, 0.),
            Err(Error::Solve(_))
        ));
        assert_eq!(d.last_motion(), Some(first));
        assert_eq!(d.instance().frame().positions, previous);
        let Outcome::Advanced(second) = step(&mut d, &f, 4, 27. * dt * dt, 3. * dt, 0.1).unwrap()
        else {
            panic!()
        };
        assert!((second.acceleration.unwrap().x - 6.).abs() < 1e-4);
        assert!((second.angular_velocity.z - 1.).abs() < 1e-5);
        assert_eq!(d.instance().frame().positions[0].x, 27. * dt * dt);
        assert!(d.instance().frame().positions[2].x < 27. * dt * dt);
        assert_eq!(step(&mut d, &f, 3, 0., 0., 0.1), Err(Error::Stale));
        assert_eq!(d.last_motion(), Some(second));
    }

    #[test]
    fn pause_teleport_pose_reuse_and_identity_boundaries() {
        let f = Fixture::new();
        let mut d = driver(&f);
        let mut other = driver(&f);
        let pose = root(0., 0.);
        let result = d.step(f.input(), pose, false, None, 0.).unwrap();
        assert!(matches!(result, Outcome::Advanced(_)));
        assert_eq!(other.instance().frame().tick, 1);
        // One actual solver call for two different pass generations.
        let mut pass = f.input();
        pass.draw.pass_generation += 1;
        assert_eq!(d.step(pass, pose, false, None, 0.), Ok(Outcome::SamePose));
        assert_eq!(d.step(pass, pose, true, None, 0.), Ok(Outcome::Paused));
        let mut wrong = pass;
        wrong.draw.hair.sim += 1;
        assert_eq!(d.step(wrong, pose, false, None, 0.), Err(Error::Stale));
        let mut stale = f.vertices;
        stale[3].x += 0.01;
        wrong = pass;
        wrong.vertices = &stale;
        assert_eq!(d.step(wrong, pose, false, None, 0.), Err(Error::Stale));
        assert_eq!(
            step(&mut d, &f, 3, 1., 0., 0.1),
            Ok(Outcome::Rebind(Reset::Teleport))
        );
        assert_eq!(d.last_motion(), None);
        assert_eq!(
            step(&mut other, &f, 2, 0., std::f32::consts::PI, 0.1),
            Ok(Outcome::Rebind(Reset::Turn))
        );
        assert_eq!(
            step(&mut driver(&f), &f, 10, 0., 0., 0.1),
            Ok(Outcome::Rebind(Reset::TimeGap))
        );
        assert_eq!(
            driver(&f).step(pass, pose, true, None, 0.),
            Ok(Outcome::Rebind(Reset::PauseDiscontinuity))
        );
    }
    fn decoded(camera: [[f32; 4]; 4]) -> [Vec3; 4] {
        let mut v = [0u8; skin::STRIDE * 4];
        let mut cb0 = [0u8; 3024];
        let mut cb1 = [0u8; 16];
        let weights = [SkinWeights {
            palette_indices: [0; 4],
            weights: [1., 0., 0., 0.],
        }; 4];
        let put = |buf: &mut [u8], i: usize, x: f32| {
            buf[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes())
        };
        for (i, row) in v.chunks_exact_mut(skin::STRIDE).enumerate() {
            let z = [0i16, -819, -1638, -1638][i];
            row[4..6].copy_from_slice(&z.to_le_bytes());
            if i == 3 {
                row[2..4].copy_from_slice(&328i16.to_le_bytes());
            }
            row[8..12].copy_from_slice(&[128, 128, 255, 0]);
            row[28] = 255;
            row[32..36].copy_from_slice(&[255, 128, 128, 128]);
        }
        for i in 0..4 {
            put(&mut cb0, i * 5, 1.);
            put(&mut cb1, i, [32767., 1., 1., 32767.][i]);
            if i < 3 {
                put(&mut cb0, 32 + i * 5, 1.);
            }
        }
        for (i, c) in camera.into_iter().flatten().enumerate() {
            put(&mut cb0, 16 + i, c);
        }
        put(&mut cb0, 754, 1.);
        put(&mut cb0, 755, 1.);
        let mut scratch = skin::Scratch::new(4).unwrap();
        scratch
            .decode(skin::Input {
                shader_sha256: skin::VS924,
                shader_bytes: 3268,
                stride: 36,
                layout: &skin::LAYOUT,
                vertex_count: 4,
                vertices: &v,
                cb0: &cb0,
                cb1: &cb1,
                source_skin: &weights,
                palette: &[0],
            })
            .unwrap()
            .positions
            .try_into()
            .unwrap()
    }
    #[test]
    fn different_camera_constants_identical_decoded_motion_and_contact() {
        let mut a = Fixture::new();
        let mut b = Fixture::new();
        let camera_a = matrix(0., 0.);
        let camera_b = matrix(4., 1.2);
        a.vertices = decoded(camera_a);
        b.vertices = decoded(camera_b);
        assert_eq!(a.vertices, b.vertices);
        let mut first = driver(&a);
        let mut second = driver(&b);
        let root = root(0., 0.);
        first.step(a.input(), root, false, None, 0.).unwrap();
        second.step(b.input(), root, false, None, 0.).unwrap();
        let out = &first.instance().frame().positions;
        let other = &second.instance().frame().positions;
        assert_eq!(out, other);
        let motion = (out[2] - a.vertices[2]).length();
        assert!(motion > 0.003);
        let delta = out
            .iter()
            .zip(other.iter())
            .map(|(&p, &q)| (p - q).length())
            .fold(0., f32::max);
        eprintln!("Camera transform x=4 yaw=1.2 rad: max world delta {delta}, matched contact movement {motion}");
        assert_eq!(delta, 0.);
        let mut idle = driver(&a);
        for tick in 2..=60 {
            let f = if tick % 2 == 0 { &a } else { &b };
            let Outcome::Advanced(m) = step(&mut idle, f, tick, 0., 0., 0.1).unwrap() else {
                panic!();
            };
            assert_eq!(m.velocity, Vec3::ZERO);
            assert_eq!(m.angular_velocity, Vec3::ZERO);
            assert_eq!(&*idle.instance().frame().positions, &a.vertices);
        }
    }

    #[test]
    fn homogeneous_orientation_and_scaling_require_valid_basis() {
        let mut world = matrix(2., 0.);
        world[0][0] = 3.;
        let posed = WorldRoot::from_matrix(world, Vec3::new(1., 0., 0.)).unwrap();
        assert_eq!(
            posed,
            WorldRoot::from_anchors(
                Vec3::new(5., 0., 0.),
                Vec3::new(6., 0., 0.),
                Vec3::new(5., 1., 0.)
            )
            .unwrap()
        );
        for (row, col, value) in [
            (3, 2, 1.),
            (0, 0, -1.),
            (1, 1, 0.),
            (1, 0, 0.5),
            (2, 3, f32::NAN),
        ] {
            let mut invalid = world;
            invalid[row][col] = value;
            assert_eq!(
                WorldRoot::from_matrix(invalid, Vec3::ZERO),
                Err(Error::InvalidPose)
            );
        }
        assert_eq!(
            WorldRoot::from_anchors(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO),
            Err(Error::InvalidPose)
        );
    }
}
