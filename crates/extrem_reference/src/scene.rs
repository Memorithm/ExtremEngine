//! Scene description: objects, pinhole camera, sun and uniform sky.
use crate::geometry::Object;
use crate::geometry::v3;
use extrem_math::{Mat4, Vec3};
use std::fmt;

/// Pinhole camera. The image plane maps exactly like the real-time
/// right-handed perspective projection, so both renderers frame alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    /// Vertical field of view in radians.
    pub fov_y: f32,
}

impl Camera {
    /// Orthonormal (right, up, forward) basis of the camera.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let position = v3(self.position);
        let forward = (v3(self.target) - position).normalized();
        let right = forward.cross(v3(self.up)).normalized();
        let up = right.cross(forward);
        (right, up, forward)
    }

    /// World-to-view matrix, column-major, looking down −Z.
    pub fn view(&self) -> Mat4 {
        let (r, u, f) = self.basis();
        let p = v3(self.position);
        Mat4 {
            data: [
                r.x,
                u.x,
                -f.x,
                0.0,
                r.y,
                u.y,
                -f.y,
                0.0,
                r.z,
                u.z,
                -f.z,
                0.0,
                -r.dot(p),
                -u.dot(p),
                f.dot(p),
                1.0,
            ],
        }
    }

    /// World-to-clip matrix with WebGPU depth mapping, for the real-time path.
    pub fn view_projection(&self, aspect: f32, near: f32, far: f32) -> Mat4 {
        Mat4::perspective(self.fov_y, aspect, near, far).multiply(self.view())
    }

    fn is_valid(&self) -> bool {
        let finite = self
            .position
            .iter()
            .chain(&self.target)
            .chain(&self.up)
            .all(|c| c.is_finite());
        if !finite || !(0.01..3.0).contains(&self.fov_y) {
            return false;
        }
        let forward = v3(self.target) - v3(self.position);
        forward.length_squared() > 1e-8 && forward.cross(v3(self.up)).length_squared() > 1e-8
    }
}

/// Distant directional light without angular extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    /// Points from the surface toward the sun; need not be normalised.
    pub direction_to_light: [f32; 3],
    pub color: [f32; 3],
    /// Irradiance on a surface facing the sun: a white Lambert surface
    /// facing it reflects radiance `intensity · color / π`.
    pub intensity: f32,
}

/// Uniform sky radiance seen by every ray that leaves the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    pub radiance: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub name: String,
    pub camera: Camera,
    pub sun: Sun,
    pub sky: Sky,
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneError {
    Camera,
    Sun,
    Sky,
    Empty,
    Shape(usize),
    Material(usize),
    Transform(usize),
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Camera => write!(f, "invalid camera"),
            Self::Sun => write!(f, "invalid sun"),
            Self::Sky => write!(f, "invalid sky"),
            Self::Empty => write!(f, "scene has no objects"),
            Self::Shape(i) => write!(f, "object {i}: invalid shape"),
            Self::Material(i) => write!(f, "object {i}: invalid material"),
            Self::Transform(i) => write!(f, "object {i}: invalid transform"),
        }
    }
}

impl std::error::Error for SceneError {}

impl Scene {
    /// Rejects anything the tracer cannot integrate deterministically.
    pub fn validate(&self) -> Result<(), SceneError> {
        if !self.camera.is_valid() {
            return Err(SceneError::Camera);
        }
        let sun = &self.sun;
        if !sun
            .direction_to_light
            .iter()
            .chain(&sun.color)
            .all(|c| c.is_finite())
            || v3(sun.direction_to_light).length_squared() <= 1e-12
            || !(0.0..=64.0).contains(&sun.intensity)
            || sun.color.iter().any(|c| !(0.0..=1.0).contains(c))
        {
            return Err(SceneError::Sun);
        }
        if self
            .sky
            .radiance
            .iter()
            .any(|c| !c.is_finite() || !(0.0..=64.0).contains(c))
        {
            return Err(SceneError::Sky);
        }
        if self.objects.is_empty() {
            return Err(SceneError::Empty);
        }
        for (index, object) in self.objects.iter().enumerate() {
            if !object.shape.is_valid() {
                return Err(SceneError::Shape(index));
            }
            if !object.material.is_valid() {
                return Err(SceneError::Material(index));
            }
            let m = &object.model.data;
            let det = Vec3::new(m[0], m[1], m[2])
                .dot(Vec3::new(m[4], m[5], m[6]).cross(Vec3::new(m[8], m[9], m[10])));
            if !m.iter().all(|c| c.is_finite())
                || det.abs() < 1e-9
                || m[3] != 0.0
                || m[7] != 0.0
                || m[11] != 0.0
                || m[15] != 1.0
            {
                return Err(SceneError::Transform(index));
            }
        }
        Ok(())
    }

    pub fn triangle_count(&self) -> usize {
        self.objects.iter().map(|o| o.shape.triangle_count()).sum()
    }
}
