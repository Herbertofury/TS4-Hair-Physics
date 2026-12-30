//! Independent rigid ornament attachment. Only use a positively identified
//! rigid part: hair geometry alone cannot establish ornament semantics.
//! The native mesh is never edited here, and every failure means "use native".

pub use crate::solver::Vec3;

const MAX_VERTICES: usize = 65_536;
const AXIS_TOLERANCE: f64 = 1.0e-4;
const MIN_HINT_SINE: f64 = 1.0e-4;
const MIN_HINT_LENGTH: f64 = 1.0e-7;
// A transformed vertex must retain its intended displacement within 0.01% of
// the ornament diameter after f32 conversion. Large absolute coordinates may
// therefore fail closed instead of silently collapsing detail. Prefer local
// mesh coordinates, not large world coordinates.
const OUTPUT_RELATIVE_TOLERANCE: f64 = 1.0e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: Vec3,
    pub tangent: Vec3,
    pub normal: Vec3,
    pub binormal: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentEvidence {
    /// Independently established rigid ornament/accessory semantics.
    ExplicitRigid,
    /// Inferred from geometry, missing metadata, fused unknown, or ambiguous.
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigidError {
    AmbiguousAttachment,
    EmptyGeometry,
    GeometryLimit,
    NonFiniteVertex,
    NonFiniteFrame,
    DegenerateAxis,
    NonOrthonormalFrame,
    LeftHandedFrame,
    AmbiguousNormalHint,
    OutputLength,
    OutputPrecisionLoss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryAssessment {
    InvalidGeometry,
    FusedUnknownUseNative,
    DisconnectedUnknownUseNative,
    UnknownUseNative,
    ExplicitRigidNeedsCheckedFrame,
}

/// Advisory geometry confidence: never turns an untrusted guess into permission
/// to deform an ornament. A fused component may contain genuine flexible hair
/// and rigid decorations, which topology/size alone cannot reliably distinguish.
pub fn assess_geometry(
    evidence: AttachmentEvidence,
    vertex_count: usize,
    connected_components: usize,
    fused_unknown: bool,
) -> GeometryAssessment {
    if vertex_count == 0 || vertex_count > MAX_VERTICES || connected_components == 0
        || connected_components > vertex_count
    {
        GeometryAssessment::InvalidGeometry
    } else if fused_unknown {
        GeometryAssessment::FusedUnknownUseNative
    } else if evidence == AttachmentEvidence::ExplicitRigid {
        GeometryAssessment::ExplicitRigidNeedsCheckedFrame
    } else if connected_components > 1 {
        GeometryAssessment::DisconnectedUnknownUseNative
    } else {
        GeometryAssessment::UnknownUseNative
    }
}

#[derive(Clone, Copy, Debug)]
struct DVec {
    x: f64,
    y: f64,
    z: f64,
}

impl DVec {
    fn from_v(v: Vec3) -> Self {
        Self { x: f64::from(v.x), y: f64::from(v.y), z: f64::from(v.z) }
    }
    fn to_v(self) -> Vec3 {
        Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }
    fn add(self, b: Self) -> Self {
        Self { x: self.x + b.x, y: self.y + b.y, z: self.z + b.z }
    }
    fn sub(self, b: Self) -> Self {
        Self { x: self.x - b.x, y: self.y - b.y, z: self.z - b.z }
    }
    fn mul(self, k: f64) -> Self {
        Self { x: self.x * k, y: self.y * k, z: self.z * k }
    }
    fn dot(self, b: Self) -> f64 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }
    fn cross(self, b: Self) -> Self {
        Self {
            x: self.y * b.z - self.z * b.y,
            y: self.z * b.x - self.x * b.z,
            z: self.x * b.y - self.y * b.x,
        }
    }
    fn length(self) -> f64 {
        self.x.hypot(self.y).hypot(self.z)
    }
    fn normalized(self) -> Option<Self> {
        let len = self.length();
        if len.is_finite() && len > f64::MIN_POSITIVE {
            Some(self.mul(1.0 / len))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct Basis {
    origin: DVec,
    tangent: DVec,
    normal: DVec,
    binormal: DVec,
}
impl Basis {
    fn local(self, absolute: DVec) -> DVec {
        let d = absolute.sub(self.origin);
        DVec { x: d.dot(self.tangent), y: d.dot(self.normal), z: d.dot(self.binormal) }
    }
    fn rotated(self, local: DVec) -> DVec {
        self.tangent.mul(local.x)
            .add(self.normal.mul(local.y))
            .add(self.binormal.mul(local.z))
    }
}

impl Frame {
    pub fn identity(origin: Vec3) -> Self {
        Self {
            origin,
            tangent: Vec3::new(1.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 1.0, 0.0),
            binormal: Vec3::new(0.0, 0.0, 1.0),
        }
    }

    /// Construct a right-handed frame from a tangent and a non-collinear
    /// reference normal. For animation supply a transported prior normal or a
    /// verified native orientation. A conflicting or nearly collinear hint is
    /// ambiguous; do not invent a replacement axis that could cause sudden twist.
    pub fn from_tangent_hint(origin: Vec3, tangent: Vec3, normal_hint: Vec3) -> Result<Self, RigidError> {
        if !origin.finite() || !tangent.finite() || !normal_hint.finite() {
            return Err(RigidError::NonFiniteFrame);
        }
        let raw_t = DVec::from_v(tangent);
        let raw_n = DVec::from_v(normal_hint);
        if raw_t.length() < MIN_HINT_LENGTH || raw_n.length() < MIN_HINT_LENGTH {
            return Err(RigidError::DegenerateAxis);
        }
        let t = raw_t.normalized().ok_or(RigidError::DegenerateAxis)?;
        let nh = raw_n.normalized().ok_or(RigidError::DegenerateAxis)?;
        let n = nh.sub(t.mul(nh.dot(t)));
        if n.length() < MIN_HINT_SINE {
            return Err(RigidError::AmbiguousNormalHint);
        }
        let n = n.normalized().ok_or(RigidError::AmbiguousNormalHint)?;
        let b = t.cross(n).normalized().ok_or(RigidError::AmbiguousNormalHint)?;
        let frame = Self { origin, tangent: t.to_v(), normal: n.to_v(), binormal: b.to_v() };
        frame.validate()?;
        Ok(frame)
    }

    /// Validate a caller-supplied frame. Scale, shear, reflection, degenerate
    /// and nonfinite axes are unacceptable for rigid ornaments.
    pub fn validate(self) -> Result<(), RigidError> {
        self.basis().map(|_| ())
    }

    fn basis(self) -> Result<Basis, RigidError> {
        if !self.origin.finite() || !self.tangent.finite() || !self.normal.finite() || !self.binormal.finite() {
            return Err(RigidError::NonFiniteFrame);
        }
        let origin = DVec::from_v(self.origin);
        let t = DVec::from_v(self.tangent);
        let n = DVec::from_v(self.normal);
        let b = DVec::from_v(self.binormal);
        let tl = t.length();
        let nl = n.length();
        let bl = b.length();
        if tl < MIN_HINT_SINE || nl < MIN_HINT_SINE || bl < MIN_HINT_SINE {
            return Err(RigidError::DegenerateAxis);
        }
        if (tl - 1.0).abs() > AXIS_TOLERANCE
            || (nl - 1.0).abs() > AXIS_TOLERANCE
            || (bl - 1.0).abs() > AXIS_TOLERANCE
            || t.dot(n).abs() > AXIS_TOLERANCE
            || t.dot(b).abs() > AXIS_TOLERANCE
            || n.dot(b).abs() > AXIS_TOLERANCE
        {
            return Err(RigidError::NonOrthonormalFrame);
        }
        let determinant = t.cross(n).dot(b);
        if determinant <= 0.0 {
            return Err(RigidError::LeftHandedFrame);
        }
        if (determinant - 1.0).abs() > 3.0 * AXIS_TOLERANCE {
            return Err(RigidError::NonOrthonormalFrame);
        }
        // Correct benign f32 rounding only *after* exact metric/handedness
        // validation. The internal basis is mathematically orthonormal, not an
        // approximately orthogonal matrix that could accumulate scale/shear.
        let t = t.normalized().ok_or(RigidError::DegenerateAxis)?;
        let n = n.sub(t.mul(n.dot(t))).normalized().ok_or(RigidError::DegenerateAxis)?;
        let b = t.cross(n).normalized().ok_or(RigidError::DegenerateAxis)?;
        Ok(Basis { origin, tangent: t, normal: n, binormal: b })
    }
}

#[derive(Clone, Debug)]
pub struct RigidAttachment {
    // Immutable rest-space coordinates; never integrate transformed positions.
    local: Vec<DVec>,
    precision_tolerance: f64,
}

impl RigidAttachment {
    pub fn bind(rest_vertices: &[Vec3], rest_frame: Frame, evidence: AttachmentEvidence) -> Result<Self, RigidError> {
        if evidence != AttachmentEvidence::ExplicitRigid {
            return Err(RigidError::AmbiguousAttachment);
        }
        if rest_vertices.is_empty() {
            return Err(RigidError::EmptyGeometry);
        }
        if rest_vertices.len() > MAX_VERTICES {
            return Err(RigidError::GeometryLimit);
        }
        if !rest_vertices.iter().all(|v| v.finite()) {
            return Err(RigidError::NonFiniteVertex);
        }
        let rest_basis = rest_frame.basis()?;
        let local: Vec<_> = rest_vertices.iter()
            .map(|&v| rest_basis.local(DVec::from_v(v)))
            .collect();
        let mut lo = local[0];
        let mut hi = local[0];
        for p in &local[1..] {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            lo.z = lo.z.min(p.z);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
            hi.z = hi.z.max(p.z);
        }
        let extent = hi.sub(lo).length();
        let precision_tolerance = if extent > 0.0 {
            extent * OUTPUT_RELATIVE_TOLERANCE
        } else {
            // A point/fully coincident cluster has no pairwise extent.
            // Allow tiny f32 uncertainty relative to its attachment radius.
            local[0].length().max(1.0) * OUTPUT_RELATIVE_TOLERANCE
        };
        let attachment = Self { local, precision_tolerance };
        for &p in &attachment.local {
            // Validate representability at bind as well as movement. This
            // catches extreme rest-frame coordinate offsets and overflow.
            attachment.checked_position(rest_basis, p)?;
        }
        Ok(attachment)
    }

    pub fn len(&self) -> usize { self.local.len() }

    pub fn is_empty(&self) -> bool { self.local.is_empty() }

    fn checked_position(&self, basis: Basis, local: DVec) -> Result<Vec3, RigidError> {
        let rotated = basis.rotated(local);
        let encoded = basis.origin.add(rotated).to_v();
        if !encoded.finite() {
            return Err(RigidError::OutputPrecisionLoss);
        }
        // Recover displacement from the representable f32 point, not just the
        // difference from an already-rounded f64 world sum. This detects e.g.
        // 10^30 origins where adding a 1 cm point collapses even in f64.
        let recovered = DVec::from_v(encoded).sub(basis.origin);
        let error = recovered.sub(rotated).length();
        if !error.is_finite() || error > self.precision_tolerance {
            return Err(RigidError::OutputPrecisionLoss);
        }
        Ok(encoded)
    }

    /// Allocation-free and transactional: first validate every candidate;
    /// only then write the entire ornament. On any error output is unchanged
    /// and the integration must use the native positions instead.
    pub fn transform_into(&self, moving_frame: Frame, out: &mut [Vec3]) -> Result<(), RigidError> {
        if out.len() != self.local.len() {
            return Err(RigidError::OutputLength);
        }
        let basis = moving_frame.basis()?;
        for &p in &self.local {
            self.checked_position(basis, p)?;
        }
        for (&p, dst) in self.local.iter().zip(out.iter_mut()) {
            // The same pure transform and immutable inputs passed validation
            // in the first pass. No fallible work remains after this point.
            *dst = basis.origin.add(basis.rotated(p)).to_v();
        }
        Ok(())
    }

    /// Convenience wrapper for offline tests/build-time use. Prefer
    /// transform_into with reusable output storage on render-critical paths.
    pub fn transform(&self, moving_frame: Frame) -> Result<Vec<Vec3>, RigidError> {
        let mut out = vec![Vec3::ZERO; self.local.len()];
        self.transform_into(moving_frame, &mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact_attachment() -> RigidAttachment {
        let rest = [
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(2.0, 2.0, 3.0),
            Vec3::new(1.0, 4.0, 3.0),
            Vec3::new(1.0, 2.0, 5.0),
        ];
        RigidAttachment::bind(
            &rest, Frame::identity(rest[0]), AttachmentEvidence::ExplicitRigid,
        ).unwrap()
    }

    fn assert_close(a: Vec3, b: Vec3) {
        assert!((a-b).length() < 1.0e-5, "{a:?} != {b:?}");
    }

    #[test]
    fn translation_rotation_preserve_all_pairwise_distances() {
        let a = exact_attachment();
        assert!(!a.is_empty());
        let old = a.transform(Frame::identity(Vec3::new(1.0, 2.0, 3.0))).unwrap();
        let frame = Frame::from_tangent_hint(
            Vec3::new(10.0, 20.0, 30.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ).unwrap();
        let next = a.transform(frame).unwrap();
        assert_close(next[0], Vec3::new(10.0, 20.0, 30.0));
        assert_close(next[1], Vec3::new(10.0, 21.0, 30.0));
        assert_close(next[2], Vec3::new(8.0, 20.0, 30.0));
        assert_close(next[3], Vec3::new(10.0, 20.0, 32.0));
        for i in 0..old.len() {
            for j in 0..old.len() {
                assert!(((old[i]-old[j]).length()-(next[i]-next[j]).length()).abs()<1.0e-5);
            }
        }
        // Independent repeated evaluation from the rest pose; no drift.
        let mut buffer = vec![Vec3::ZERO; a.len()];
        for _ in 0..100 {
            a.transform_into(frame, &mut buffer).unwrap();
        }
        assert_eq!(buffer, next);
    }

    #[test]
    fn ambiguity_never_authorizes_transform() {
        let v = [Vec3::ZERO];
        let f = Frame::identity(Vec3::ZERO);
        assert!(matches!(RigidAttachment::bind(&v, f, AttachmentEvidence::Ambiguous),
            Err(RigidError::AmbiguousAttachment)));
        assert_eq!(assess_geometry(AttachmentEvidence::Ambiguous,100,1,true),
            GeometryAssessment::FusedUnknownUseNative);
        assert_eq!(assess_geometry(AttachmentEvidence::Ambiguous,100,2,false),
            GeometryAssessment::DisconnectedUnknownUseNative);
        assert_eq!(assess_geometry(AttachmentEvidence::ExplicitRigid,100,1,true),
            GeometryAssessment::FusedUnknownUseNative);
    }

    #[test]
    fn invalid_frame_or_size_leaves_output_unchanged() {
        let a = exact_attachment();
        let expected = vec![Vec3::new(9.0,8.0,7.0);a.len()];
        let mut out = expected.clone();
        let mut f = Frame::identity(Vec3::ZERO);
        f.tangent = Vec3::new(2.0,0.0,0.0);
        assert_eq!(a.transform_into(f,&mut out),Err(RigidError::NonOrthonormalFrame));
        assert_eq!(out,expected);
        f=Frame::identity(Vec3::ZERO);
        f.binormal = Vec3::new(0.0,0.0,-1.0);
        assert_eq!(a.transform_into(f,&mut out),Err(RigidError::LeftHandedFrame));
        assert_eq!(out,expected);
        f=Frame::identity(Vec3::ZERO);
        f.normal = Vec3::new(f32::NAN,0.0,0.0);
        assert_eq!(a.transform_into(f,&mut out),Err(RigidError::NonFiniteFrame));
        assert_eq!(out,expected);
        assert_eq!(a.transform_into(Frame::identity(Vec3::ZERO),&mut out[..1]),Err(RigidError::OutputLength));
        assert_eq!(out,expected);
        let x=Vec3::new(1.0,0.0,0.0);
        assert_eq!(Frame::from_tangent_hint(Vec3::ZERO,x,x),Err(RigidError::AmbiguousNormalHint));
        assert_eq!(Frame::from_tangent_hint(Vec3::ZERO,Vec3::ZERO,x),Err(RigidError::DegenerateAxis));
        assert_eq!(Frame::from_tangent_hint(Vec3::ZERO,Vec3::new(1.0e-12,0.0,0.0),Vec3::new(0.0,1.0,0.0)),Err(RigidError::DegenerateAxis));
    }

    #[test]
    fn precision_loss_and_bad_bind_fail_closed() {
        let a = exact_attachment();
        let mut out=vec![Vec3::new(9.0,8.0,7.0);a.len()];
        let prior=out.clone();
        assert_eq!(a.transform_into(Frame::identity(Vec3::new(1.0e30,0.0,0.0)),&mut out),
            Err(RigidError::OutputPrecisionLoss));
        assert_eq!(out,prior);
        assert!(matches!(RigidAttachment::bind(&[],Frame::identity(Vec3::ZERO),AttachmentEvidence::ExplicitRigid),
            Err(RigidError::EmptyGeometry)));
        assert!(matches!(RigidAttachment::bind(&[Vec3::new(f32::INFINITY,0.0,0.0)],Frame::identity(Vec3::ZERO),AttachmentEvidence::ExplicitRigid),
            Err(RigidError::NonFiniteVertex)));
        let huge = vec![Vec3::ZERO;MAX_VERTICES+1];
        assert!(matches!(RigidAttachment::bind(&huge,Frame::identity(Vec3::ZERO),AttachmentEvidence::ExplicitRigid),
            Err(RigidError::GeometryLimit)));
    }

    #[test]
    fn slightly_rounded_orthonormal_frame_is_stable() {
        let a = exact_attachment();
        let d=0.70710677;
        let frame=Frame{
            origin:Vec3::new(0.1,0.2,0.3),
            tangent:Vec3::new(d,d,0.0),
            normal:Vec3::new(-d,d,0.0),
            binormal:Vec3::new(0.0,0.0,1.0),
        };
        let v=a.transform(frame).unwrap();
        assert!(((v[0]-v[1]).length()-1.0).abs()<1.0e-5);
        assert!(((v[0]-v[2]).length()-2.0).abs()<1.0e-5);
    }
}
