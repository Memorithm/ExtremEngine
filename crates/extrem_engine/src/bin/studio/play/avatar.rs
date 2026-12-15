use super::*;
use extrem_engine::MeshVertex;
use extrem_engine::animation::ModelPose;
use extrem_engine::animation::biped::{BipedRig, Bone, Motion, MotionInput};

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
    bone: Bone,
    offset: Vec3,
}

// Shared by the boot geometry and the contact on the supporting surface.
pub(super) const SOLE_Z: f32 = -0.041;

#[derive(Clone)]
pub(super) struct Pilot {
    parts: Vec<Part>,
    rig: Arc<BipedRig>,
    model: ModelPose,
    pub(super) motion: Motion,
    pub facing: f32,
}

impl Pilot {
    pub fn spawn(w: &mut World, mesh: &Arc<MeshData>) -> Result<Self> {
        use Bone::*;
        let rig = Arc::new(BipedRig::new()?);
        let mut parts = Vec::new();
        // The suit consists of rigid shells. Offsets are measured in the
        // unrotated bind frame, independently of the size of each shell.
        let mut part = |p: [f32; 3], s: [f32; 3], color, bone: Bone| -> Result<()> {
            let origin = bone.transform(rig.bind()).ok_or("os absent")?.translation;
            let id = prop(w, mesh, Vec3::ZERO, vec(s), color)?;
            parts.push(Part {
                id,
                bone,
                offset: vec(p) - origin,
            });
            Ok(())
        };
        let pearl = 0xf0f1e8;
        let ink = 0x172b3b;
        let visor = 0x0b2637;
        let stripe = 0xff722c;
        let glint = 0x5ffaf9;
        // Pressure suit, articulated shoulder yoke, helmet and wraparound visor.
        part([0., 0.78, 0.], [0.40, 0.26, 0.33], ink, Pelvis)?;
        part([0., 1.02, 0.], [0.52, 0.46, 0.39], pearl, Spine)?;
        part([0., 1.24, 0.], [0.42, 0.09, 0.38], ink, Chest)?;
        part([0., 1.48, 0.], [0.56, 0.46, 0.53], pearl, Head)?;
        part([0., 1.49, -0.13], [0.54, 0.29, 0.34], visor, Head)?;
        part([0., 1.50, -0.304], [0.23, 0.032, 0.018], glint, Head)?;
        part([0., 1.45, 0.257], [0.29, 0.04, 0.034], ink, Head)?;
        part([0., 1.46, 0.274], [0.16, 0.018, 0.02], glint, Head)?;
        part([0., 1.04, 0.205], [0.37, 0.39, 0.2], ink, Chest)?;
        part([0., 1.07, 0.27], [0.30, 0.26, 0.11], stripe, Chest)?;
        part([0., 1.1, 0.328], [0.18, 0.044, 0.019], pearl, Chest)?;
        for (d, arm, forearm, hand, thigh, shin, foot) in [
            (
                -1.,
                LeftArm,
                LeftForearm,
                LeftHand,
                LeftThigh,
                LeftShin,
                LeftFoot,
            ),
            (
                1.,
                RightArm,
                RightForearm,
                RightHand,
                RightThigh,
                RightShin,
                RightFoot,
            ),
        ] {
            part([d * 0.27, 1.46, 0.], [0.07, 0.18, 0.18], stripe, Head)?;
            part([d * 0.32, 1.13, 0.], [0.19, 0.24, 0.25], stripe, arm)?;
            part([d * 0.34, 0.97, 0.], [0.16, 0.22, 0.21], ink, arm)?;
            part([d * 0.35, 0.82, -0.04], [0.18, 0.23, 0.22], pearl, forearm)?;
            part([d * 0.35, 0.66, -0.08], [0.16, 0.17, 0.19], ink, hand)?;
            part([d * 0.13, 0.54, 0.], [0.214, 0.31, 0.26], pearl, thigh)?;
            part([d * 0.13, 0.37, 0.], [0.19, 0.19, 0.24], ink, shin)?;
            part([d * 0.13, 0.245, 0.], [0.23, 0.25, 0.27], pearl, shin)?;
            part([d * 0.13, 0.17, 0.], [0.23, 0.055, 0.27], stripe, shin)?;
            part([d * 0.13, 0.084, SOLE_Z], [0.238, 0.155, 0.38], ink, foot)?;
        }
        Ok(Self {
            parts,
            model: rig.sample(&Motion::default())?,
            rig,
            motion: Motion::default(),
            facing: 0.,
        })
    }

    pub fn advance(&mut self, velocity: Vec3, vertical_speed: f32, grounded: bool, swimming: bool) {
        let speed = velocity.length();
        if self
            .motion
            .advance(
                MotionInput {
                    speed,
                    vertical_speed,
                    grounded,
                    swimming,
                },
                STEP,
            )
            .is_err()
        {
            return;
        }
        if speed > 0.05 {
            let delta = (-velocity.x).atan2(-velocity.z) - self.facing;
            let facing = self.facing + delta.sin().atan2(delta.cos()) * 0.21;
            self.facing = facing.sin().atan2(facing.cos());
        }
    }
    pub fn show(&self, w: &mut World, visible: bool) {
        for part in &self.parts {
            if super::visible(w, part.id) != visible {
                w.insert(part.id, Visibility(visible))
                    .expect("live pilot part");
            }
        }
    }
    pub(super) fn intact(&self, w: &World) -> bool {
        self.parts
            .iter()
            .all(|p| w.get::<Transform>(p.id).is_some() && w.get::<MeshInstance>(p.id).is_some())
    }
    #[cfg(test)]
    pub(super) fn all_visible(&self, w: &World, expected: bool) -> bool {
        self.parts
            .iter()
            .all(|p| super::visible(w, p.id) == expected)
    }

    #[cfg(test)]
    pub(super) fn transforms(&self, w: &World) -> Vec<Transform> {
        self.parts
            .iter()
            .map(|p| *w.get::<Transform>(p.id).unwrap())
            .collect()
    }
    pub fn pose(&mut self, w: &mut World, center: Vec3) {
        let yaw = Quat::from_axis_angle(Vec3::Y, self.facing);
        self.model = self.rig.sample(&self.motion).expect("validated pilot rig");
        for p in &self.parts {
            let bone = self.model.transforms[p.bone as usize];
            let t = w.get_mut::<Transform>(p.id).expect("live pilot part");
            t.translation =
                center - Vec3::Y * HALF + yaw.rotate_vec3(bone.transform_point(p.offset));
            t.rotation = yaw * bone.rotation;
        }
    }
}

impl Session {
    pub(crate) fn movement(&self) -> &'static str {
        use extrem_engine::animation::biped::State;
        if self.diving {
            return "Plongée";
        }
        match self.avatar.motion.state() {
            State::Idle => "Repos",
            State::Walk => "Marche",
            State::Run => "Course",
            State::Rising => "Envol",
            State::Falling => "Descente",
            State::Landing => "Réception",
            State::Swim => "Nage",
        }
    }

    /// The inspector reads the same model pose as the suit. Projection uses
    /// logical pixels; the UI applies display scaling once.
    pub(crate) fn bone_lines(&self, world: &World, size: Vec3) -> Vec<(Vec3, Vec3)> {
        let mut lines = Vec::new();
        if !self.skeleton || !self.show_pilot() {
            return lines;
        }
        let (Some(camera), Some(eye), Some(player)) = (
            world.get::<Camera>(self.camera),
            world.get::<Transform>(self.camera),
            world.get::<Transform>(self.player),
        ) else {
            return lines;
        };
        let Projection::Perspective {
            fov_y_radians,
            near,
            far,
        } = &camera.projection
        else {
            return lines;
        };
        let focal = 0.5 * size.y / (0.5 * fov_y_radians).tan();
        let yaw = Quat::from_axis_angle(Vec3::Y, self.avatar.facing);
        let origin = player.translation - Vec3::Y * HALF;
        let project = |joint: usize| {
            let at = origin + yaw.rotate_vec3(self.avatar.model.transforms[joint].translation);
            let d = eye.rotation.inverse().rotate_vec3(at - eye.translation);
            let depth = -d.z;
            if !(*near..=*far).contains(&depth) {
                return None;
            }
            let point = Vec3::new(
                size.x * 0.5 + d.x * focal / depth,
                size.y * 0.5 - d.y * focal / depth,
                0.,
            );
            (point.x >= 0. && point.y >= 0. && point.x < size.x && point.y < size.y)
                .then_some(point)
        };
        for (index, joint) in self.avatar.rig.skeleton().joints().iter().enumerate() {
            let Some(parent) = joint.parent else {
                continue;
            };
            if let (Some(a), Some(b)) = (project(parent.0), project(index)) {
                lines.push((a, b));
            }
        }
        lines
    }
}
