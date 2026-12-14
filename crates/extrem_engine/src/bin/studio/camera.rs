//! Both projections use the same logical pixels per unit at the orbit pivot.
//! size.xy is the logical window extent, size.z is that scale, including zoom.
use super::*;

const NEAR: f32 = 0.1;
const FAR: f32 = 1000.0;

pub struct Orbit {
    pub center: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub perspective: bool,
    pub fly: bool,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            center: Vec3::new(0.0, 0.65, 0.0),
            yaw: 0.46,
            pitch: 0.39,
            zoom: 0.91,
            perspective: true,
            fly: false,
        }
    }
}

impl Orbit {
    pub fn basis(&self) -> Quat {
        Quat::from_euler(-self.pitch, self.yaw, 0.0)
    }
    fn distance(&self) -> f32 {
        if self.perspective {
            21.0 / self.zoom
        } else {
            500.0
        }
    }
    pub fn transform(&self) -> Transform {
        let rotation = self.basis();
        Transform {
            rotation,
            translation: self.center + rotation.rotate_vec3(Vec3::Z * self.distance()),
            scale: Vec3::ONE,
        }
    }
    pub fn projection(&self, size: Vec3) -> Projection {
        if self.perspective {
            Projection::Perspective {
                fov_y_radians: 2.0 * (0.5 * size.y / (size.z * self.distance())).atan(),
                near: NEAR,
                far: FAR,
            }
        } else {
            Projection::Orthographic {
                width: size.x / size.z,
                height: size.y / size.z,
                near: NEAR,
                far: FAR,
            }
        }
    }

    fn local(&self, v: Vec3) -> Vec3 {
        self.basis().inverse().rotate_vec3(v - self.center)
    }
    pub fn depth(&self, v: Vec3) -> f32 {
        self.distance() - self.local(v).z
    }
    pub fn project(&self, v: Vec3, size: Vec3) -> Option<Vec3> {
        let local = self.local(v);
        let depth = self.distance() - local.z;
        if !(NEAR..=FAR).contains(&depth) {
            return None;
        }
        let scale = if self.perspective {
            size.z * self.distance() / depth
        } else {
            size.z
        };
        Some(Vec3::new(
            size.x * 0.5 + local.x * scale,
            size.y * 0.5 - local.y * scale,
            0.0,
        ))
    }

    // Screen displacement after moving t units along an axis is dir*t/(1-k*t).
    // Differentiating at the pivot avoids projecting a second point behind the eye.
    pub fn axis(&self, v: Vec3, axis: Vec3, size: Vec3) -> Option<(Vec3, f32)> {
        let p = self.project(v, size)?;
        let a = self.basis().inverse().rotate_vec3(axis);
        let (scale, k) = if self.perspective {
            let depth = self.depth(v);
            (size.z * self.distance() / depth, a.z / depth)
        } else {
            (size.z, 0.0)
        };
        let dir = Vec3::new(a.x, -a.y, 0.0) * scale
            + (p - Vec3::new(size.x * 0.5, size.y * 0.5, 0.0)) * k;
        (dir.length() > scale * 0.025).then_some((dir, k))
    }

    pub fn ray(&self, cursor: Vec3, size: Vec3) -> (Vec3, Vec3) {
        let offset = Vec3::new(
            (cursor.x - size.x * 0.5) / size.z,
            (size.y * 0.5 - cursor.y) / size.z,
            0.0,
        );
        let d = self.distance();
        // Keep ray parameter equal to camera depth, including off-centre rays.
        let (eye, ray) = if self.perspective {
            (Vec3::Z * d, offset * (1.0 / d) - Vec3::Z)
        } else {
            (offset + Vec3::Z * d, Vec3::Z * -1.0)
        };
        (
            self.center + self.basis().rotate_vec3(eye),
            self.basis().rotate_vec3(ray),
        )
    }

    pub fn ground(&self, cursor: Vec3, size: Vec3) -> Option<Vec3> {
        let (start, dir) = self.ray(cursor, size);
        let distance = -start.y / dir.y;
        (NEAR..=FAR)
            .contains(&distance)
            .then_some(start + dir * distance)
    }
    pub fn pick(&self, cursor: Vec3, size: Vec3, t: Transform) -> Option<f32> {
        let (eye, ray) = self.ray(cursor, size);
        let inv = t.rotation.inverse();
        let start = inv.rotate_vec3(eye - t.translation);
        let dir = inv.rotate_vec3(ray);
        let (mut lo, mut hi) = (NEAR, FAR);
        for (p, d, s) in [
            (start.x, dir.x, t.scale.x),
            (start.y, dir.y, t.scale.y),
            (start.z, dir.z, t.scale.z),
        ] {
            if d.abs() < 1e-6 {
                if p.abs() > s * 0.5 {
                    return None;
                }
            } else {
                let a = (-0.5 * s - p) / d;
                let b = (0.5 * s - p) / d;
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
            }
        }
        (lo <= hi).then_some(lo)
    }

    pub fn movement(input: &Input) -> Vec3 {
        use KeyCode::*;
        let down = |a, b| i32::from(input.keys.pressed(a) || input.keys.pressed(b)) as f32;
        Vec3::new(
            down(D, ArrowRight) - down(A, ArrowLeft),
            down(E, Space) - down(Q, Control),
            down(S, ArrowDown) - down(W, ArrowUp),
        )
        .normalized()
    }
    pub fn travel(&mut self, input: &Input, seconds: f32) {
        let speed = if input.keys.pressed(KeyCode::Shift) {
            15.0
        } else {
            4.0
        };
        let m = Self::movement(input);
        let delta = self.basis().rotate_vec3(Vec3::new(m.x, 0.0, m.z)) + Vec3::Y * m.y;
        self.center += delta.normalized() * (seconds.clamp(0.0, 0.1) * speed);
    }
    pub fn navigate(&mut self, input: &Input, size: Vec3) {
        let (x, y) = input.mouse.delta;
        if input.mouse_buttons.pressed(MouseButton::Right) {
            let eye = self.transform().translation;
            self.yaw -= x * 0.006;
            self.pitch = (self.pitch + y * 0.006).clamp(-1.48, 1.48);
            if self.fly {
                self.center = eye - self.basis().rotate_vec3(Vec3::Z * self.distance())
            }
        }
        if input.mouse_buttons.pressed(MouseButton::Middle) {
            self.center += self.basis().rotate_vec3(Vec3::new(-x, y, 0.0)) * (1.0 / size.z);
        }
        if self.fly {
            self.center -= self
                .basis()
                .rotate_vec3(Vec3::Z * input.mouse.wheel.clamp(-10.0, 10.0) * 0.6);
        } else {
            self.zoom = (self.zoom * 1.12_f32.powf(input.mouse.wheel)).clamp(0.1, 10.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rendered_pixel_ray_and_drag_agree_at_different_depths() {
        for perspective in [true, false] {
            let orbit = Orbit {
                perspective,
                ..Default::default()
            };
            for size in [
                Vec3::new(1440.0, 900.0, 50.0),
                Vec3::new(1280.0, 960.0, 38.0),
            ] {
                let camera = Camera {
                    active: true,
                    projection: orbit.projection(size),
                };
                let matrix = camera.view_projection(orbit.transform(), size.x / size.y);
                for v in [Vec3::new(-2.0, 1.0, 4.0), Vec3::new(3.0, 2.0, -5.0)] {
                    let p = orbit.project(v, size).unwrap();
                    let ndc = matrix.transform_point3(v);
                    let gpu = Vec3::new(
                        (1.0 + ndc.x) * size.x * 0.5,
                        (1.0 - ndc.y) * size.y * 0.5,
                        0.0,
                    );
                    assert!((gpu - p).length() < 0.02);
                    let t = Transform {
                        translation: v,
                        rotation: Quat::from_euler(0.23, 0.38, 0.45),
                        scale: Vec3::new(0.2, 0.8, 0.4),
                    };
                    assert!(orbit.pick(gpu, size, t).is_some());
                    for axis in AXIS {
                        let (dir, k) = orbit.axis(v, axis, size).unwrap();
                        for t in [-2.0, 3.0] {
                            let target = orbit.project(v + axis * t, size).unwrap();
                            let shift = (target - p).dot(dir) / dir.length_squared();
                            assert!((shift / (1.0 + k * shift) - t).abs() < 0.001);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn free_look_preserves_eye_and_translation_is_time_based() {
        let mut orbit = Orbit {
            fly: true,
            ..Default::default()
        };
        let eye = orbit.transform().translation;
        let mut input = Input::default();
        input.mouse_buttons.press(MouseButton::Right);
        input.mouse.delta = (92.0, -26.0);
        orbit.navigate(&input, Vec3::new(1440.0, 900.0, 50.0));
        assert!((eye - orbit.transform().translation).length() < 0.001);
        input.keys.press(KeyCode::ArrowUp);
        input.keys.press(KeyCode::D);
        for _ in 0..10 {
            orbit.travel(&input, 0.05)
        }
        assert!(((eye - orbit.transform().translation).length() - 2.0).abs() < 0.001);
        let pos = orbit.center;
        orbit.travel(&Input::default(), 0.05);
        assert_eq!(orbit.center, pos);
    }
    #[test]
    fn no_handles_or_picks_behind_camera() {
        let orbit = Orbit::default();
        let behind = orbit.transform().translation + orbit.basis().rotate_vec3(Vec3::Z * 2.0);
        let size = Vec3::new(1440.0, 900.0, 50.0);
        assert!(orbit.project(behind, size).is_none());
        assert!(orbit.axis(behind, Vec3::Y, size).is_none());
        assert!(
            orbit
                .pick(
                    Vec3::new(720.0, 450.0, 0.0),
                    size,
                    Transform::from_translation(behind)
                )
                .is_none()
        );
    }
}
