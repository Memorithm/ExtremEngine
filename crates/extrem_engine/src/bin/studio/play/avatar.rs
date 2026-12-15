use super::*;
use extrem_engine::MeshVertex;

// A shared bevelled cube, with analytic normals across all six patches.
pub(super) fn rounded() -> Result<Arc<MeshData>> {
    bevel(0.3)
}
pub(super) fn bevel(radius: f32) -> Result<Arc<MeshData>> {
    let inner = 0.5 - radius;
    let mut v = Vec::new();
    let mut n = Vec::new();
    let mut indices = Vec::new();
    let a = inner + radius * 0.34;
    let b = inner + radius * 0.7;
    let steps = [-0.5, -b, -a, -inner, 0., inner, a, b, 0.5];
    let row = steps.len() as u32;
    for (i, &axis) in AXIS.iter().enumerate() {
        for sign in [-1., 1.] {
            let base = v.len() as u32;
            for (y, &b) in steps.iter().enumerate() {
                for (x, &a) in steps.iter().enumerate() {
                    let p = axis * (sign * 0.5)
                        + AXIS[(i + 1) % 3] * (sign * a)
                        + AXIS[(i + 2) % 3] * b;
                    let near = Vec3::new(
                        p.x.clamp(-inner, inner),
                        p.y.clamp(-inner, inner),
                        p.z.clamp(-inner, inner),
                    );
                    let normal = (p - near).normalized();
                    v.push(MeshVertex {
                        position: xyz(near + normal * radius),
                        color: [1.; 3],
                    });
                    n.push(xyz(normal));
                    if x > 0 && y > 0 {
                        let k = base + y as u32 * row + x as u32;
                        indices.extend([k - row - 1, k - row, k, k - row - 1, k, k - 1]);
                    }
                }
            }
        }
    }
    Ok(MeshData::new_with_normals(v, n, indices)?)
}

#[derive(Clone)]
struct Part {
    id: Entity,
    local: Vec3,
    hinge: f32,
    swing: f32,
}
#[derive(Clone)]
pub(super) struct Pilot {
    parts: Vec<Part>,
    walk: f32,
    stride: f32,
    pub facing: f32,
}

impl Pilot {
    pub fn spawn(w: &mut World, mesh: &Arc<MeshData>) -> Result<Self> {
        let mut parts = Vec::new();
        let mut part = |p: [f32; 3], s: [f32; 3], color, hinge, swing| -> Result<()> {
            let id = prop(w, mesh, Vec3::ZERO, vec(s), color)?;
            parts.push(Part {
                id,
                local: vec(p),
                hinge,
                swing,
            });
            Ok(())
        };
        let pearl = 0xf0f1e8;
        let ink = 0x172b3b;
        let visor = 0x0b2637;
        let stripe = 0xff722c;
        let glint = 0x5ffaf9;
        // Pressure suit, articulated shoulder yoke, helmet and wraparound visor.
        part([0., 0.78, 0.], [0.40, 0.26, 0.33], ink, 0., 0.)?;
        part([0., 1.02, 0.], [0.52, 0.46, 0.39], pearl, 0., 0.)?;
        part([0., 1.24, 0.], [0.42, 0.09, 0.38], ink, 0., 0.)?;
        part([0., 1.48, 0.], [0.56, 0.46, 0.53], pearl, 0., 0.)?;
        part([0., 1.49, -0.13], [0.54, 0.29, 0.34], visor, 0., 0.)?;
        part([0., 1.50, -0.304], [0.23, 0.032, 0.018], glint, 0., 0.)?;
        part([0., 1.45, 0.257], [0.29, 0.04, 0.034], ink, 0., 0.)?;
        part([0., 1.46, 0.274], [0.16, 0.018, 0.02], glint, 0., 0.)?;
        part([0., 1.04, 0.205], [0.37, 0.39, 0.2], ink, 0., 0.)?;
        part([0., 1.07, 0.27], [0.30, 0.26, 0.11], stripe, 0., 0.)?;
        part([0., 1.1, 0.328], [0.18, 0.044, 0.019], pearl, 0., 0.)?;
        for d in [-1., 1.] {
            part([d * 0.27, 1.46, 0.], [0.07, 0.18, 0.18], stripe, 0., 0.)?;
            part([d * 0.32, 1.13, 0.], [0.19, 0.24, 0.25], stripe, 1.19, d)?;
            part([d * 0.34, 0.97, 0.], [0.16, 0.22, 0.21], ink, 1.19, d)?;
            part([d * 0.35, 0.82, -0.04], [0.18, 0.23, 0.22], pearl, 1.19, d)?;
            part([d * 0.35, 0.66, -0.08], [0.16, 0.17, 0.19], ink, 1.19, d)?;
            part([d * 0.13, 0.54, 0.], [0.214, 0.31, 0.26], pearl, 0.69, -d)?;
            part([d * 0.13, 0.37, 0.], [0.19, 0.19, 0.24], ink, 0.69, -d)?;
            part([d * 0.13, 0.245, 0.], [0.23, 0.25, 0.27], pearl, 0.69, -d)?;
            part([d * 0.13, 0.17, 0.], [0.23, 0.055, 0.27], stripe, 0.69, -d)?;
            part(
                [d * 0.13, 0.084, -0.041],
                [0.238, 0.155, 0.38],
                ink,
                0.69,
                -d,
            )?;
        }
        Ok(Self {
            parts,
            walk: 0.,
            stride: 0.,
            facing: 0.,
        })
    }

    pub fn advance(&mut self, velocity: Vec3, grounded: bool, swimming: bool) {
        let speed = velocity.length();
        self.walk += if swimming {
            STEP * (3.4 + speed * 1.6)
        } else {
            speed * STEP * 3.0
        };
        self.stride += (if swimming {
            0.64 * self.walk.sin()
        } else if grounded {
            (speed * 0.35).min(1.) * 0.58 * self.walk.sin()
        } else {
            0.4
        } - self.stride)
            * 0.17;
        if speed > 0.05 {
            let delta = (-velocity.x).atan2(-velocity.z) - self.facing;
            self.facing += delta.sin().atan2(delta.cos()) * 0.21;
        }
    }
    pub fn show(&self, w: &mut World, visible: bool) {
        for part in &self.parts {
            w.insert(part.id, Visibility(visible))
                .expect("live pilot part");
        }
    }
    pub(super) fn intact(&self, w: &World) -> bool {
        self.parts
            .iter()
            .all(|p| w.get::<Transform>(p.id).is_some() && w.get::<MeshInstance>(p.id).is_some())
    }
    pub fn pose(&self, w: &mut World, center: Vec3) {
        let yaw = Quat::from_axis_angle(Vec3::Y, self.facing);
        for p in &self.parts {
            let r = Quat::from_axis_angle(Vec3::X, self.stride * p.swing);
            let pivot = Vec3::Y * p.hinge;
            let position = pivot + r.rotate_vec3(p.local - pivot);
            let t = w.get_mut::<Transform>(p.id).unwrap();
            t.translation =
                center + Vec3::Y * (-HALF + 0.027 * self.stride.abs()) + yaw.rotate_vec3(position);
            t.rotation = yaw * r;
        }
    }
}
