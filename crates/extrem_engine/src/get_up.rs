//! Getting up from the ground, starting from any ragdoll pose.
//!
//! [`GetUp`] goes from the pose a ragdoll came to rest in to a standing character. A
//! character with two legs pushes on their hands and knees when they lie face down, and
//! sits up then crouches when they lie on their back; any other one straightens at once.
//! Bones keep their length, the lowest part touches the ground and the supporting foot
//! stays in place.

use extrem_animation::ik::align;
use extrem_animation::rig::{BodyPart, JointRole, Side};
use extrem_math::{Quat, Vec3};
use extrem_physics::rigid::{RagdollJoint, RagdollSettings, Shape};

/// Share of the trunk's direction under which a pose counts as upright.
const UPRIGHT: f32 = 0.35;

/// Pose of a character on the way up, in their own frame: +Z forward, +X to the left.
/// Limb directions are written for the left side, where a positive x points outwards.
struct Stage {
    /// When it is reached, as a share of the whole movement.
    at: f32,
    /// Forward pitch of the pelvis, of the chest and of the head, in radians.
    pitch: [f32; 3],
    /// Directions of the left then right thigh and shin.
    thigh: [Vec3; 2],
    shin: [Vec3; 2],
    upper_arm: Vec3,
    forearm: Vec3,
    /// Whether the left then right foot lies flat.
    flat: [bool; 2],
}

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

const HANGING: Vec3 = v(0.15, -1., 0.05);

/// From face down: hands and knees, one knee, a crouch.
const FACE_DOWN: [Stage; 3] = [
    Stage {
        at: 0.36,
        pitch: [1.25, 1.35, 0.9],
        thigh: [v(0.1, -1., 0.15); 2],
        shin: [v(0.05, -0.1, -1.); 2],
        upper_arm: v(0.25, -0.8, 0.55),
        forearm: v(0.05, -1., 0.2),
        flat: [false; 2],
    },
    Stage {
        at: 0.64,
        pitch: [0.4, 0.6, 0.35],
        thigh: [v(0.12, -0.15, 1.), v(0.1, -1., 0.05)],
        shin: [v(0.03, -1., 0.05), v(0.05, -0.15, -1.)],
        upper_arm: v(0.25, -0.9, 0.35),
        forearm: v(-0.1, -0.45, 1.),
        flat: [true, false],
    },
    Stage {
        at: 0.82,
        pitch: [0.45, 0.6, 0.3],
        thigh: [v(0.1, -0.8, 0.7), v(0.1, -0.95, 0.35)],
        shin: [v(0.03, -1., -0.3), v(0.03, -0.9, -0.55)],
        upper_arm: v(0.25, -0.95, 0.1),
        forearm: v(0., -0.85, 0.5),
        flat: [true, false],
    },
];

/// From the back: sitting with the feet drawn in, weight over the feet, a crouch.
const FACE_UP: [Stage; 3] = [
    Stage {
        at: 0.38,
        pitch: [-0.1, 0.25, 0.3],
        thigh: [v(0.15, 0.55, 0.85); 2],
        shin: [v(0.03, -1., 0.15); 2],
        upper_arm: v(0.3, -0.8, -0.5),
        forearm: v(0.1, -1., -0.2),
        flat: [true; 2],
    },
    Stage {
        at: 0.64,
        pitch: [0.75, 1., 0.45],
        thigh: [v(0.18, 0.05, 1.); 2],
        shin: [v(0.03, -0.85, -0.5); 2],
        upper_arm: v(0.2, -0.6, 0.8),
        forearm: v(0., -0.3, 1.),
        flat: [true; 2],
    },
    Stage {
        at: 0.82,
        pitch: [0.55, 0.7, 0.35],
        thigh: [v(0.12, -0.75, 0.75); 2],
        shin: [v(0.03, -0.9, -0.45); 2],
        upper_arm: v(0.22, -0.95, 0.25),
        forearm: v(0., -0.75, 0.6),
        flat: [true; 2],
    },
];

#[derive(Clone, Debug)]
struct Part {
    parent: Option<usize>,
    shape: Shape,
    position: Vec3,
    rotation: Quat,
    pivot: Vec3,
    role: Option<JointRole>,
}

/// A pose as the rotation of each part since the standing one, relative to its parent;
/// the root's is relative to the character's heading.
#[derive(Clone, Debug)]
struct Key {
    at: f32,
    turns: Vec<Quat>,
}

#[derive(Clone, Debug)]
struct Path {
    keys: Vec<Key>,
    /// Shins whose far end stays in place from the time below on.
    support: Vec<usize>,
    planted: f32,
}

/// The movement of one kind of character. Shared by all those with the same ragdoll.
#[derive(Clone, Debug)]
pub struct GetUp {
    parts: Vec<Part>,
    /// Lowest point of the standing pose.
    low: f32,
    /// Part whose orientation tells the back from the front.
    chest: usize,
    face_down: Path,
    face_up: Path,
}

/// One character getting up.
#[derive(Clone, Debug)]
pub struct Rise {
    root: Vec3,
    turns: Vec<Quat>,
    face_up: bool,
    yaw: f32,
    place: Vec3,
}

impl Rise {
    /// Heading once standing, around +Y from +Z.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Whether the character starts from their back.
    pub fn from_back(&self) -> bool {
        self.face_up
    }

    /// Point of the ground where the character will stand.
    pub fn place(&self) -> Vec3 {
        self.place
    }

    pub fn set_place(&mut self, place: Vec3) {
        self.place = place;
    }
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    // Half way to a smooth step: a marked effort, without a full stop.
    0.5 * (t + t * t * (3. - 2. * t))
}

fn pitch(angle: f32) -> Quat {
    Quat::from_axis_angle(Vec3::X, angle)
}

/// Height of the lowest point of a part.
fn lowest(shape: &Shape, position: Vec3, rotation: Quat) -> f32 {
    let along = |axis: Vec3| rotation.rotate_vec3(axis).y.abs();
    position.y
        - match shape {
            Shape::Sphere { radius } => *radius,
            Shape::Capsule {
                half_height,
                radius,
            } => along(Vec3::Y) * half_height + radius,
            Shape::Box { half_extents, .. } => {
                along(Vec3::X) * half_extents.x
                    + along(Vec3::Y) * half_extents.y
                    + along(Vec3::Z) * half_extents.z
            }
            _ => 0.,
        }
}

fn humanoid_role(name: &str) -> Option<JointRole> {
    let (name, side) = match (name.strip_suffix("_l"), name.strip_suffix("_r")) {
        (Some(name), _) => (name, Side::Left),
        (_, Some(name)) => (name, Side::Right),
        _ => (name, Side::Center),
    };
    let part = match name {
        "pelvis" => BodyPart::Pelvis,
        "chest" => BodyPart::Chest,
        "head" => BodyPart::Head,
        "upper_arm" => BodyPart::UpperArm,
        "forearm" => BodyPart::Forearm,
        "thigh" => BodyPart::Thigh,
        "shin" => BodyPart::Shin,
        _ => return None,
    };
    Some(JointRole {
        part,
        side,
        limb: 0,
        segment: 0,
    })
}

impl GetUp {
    /// Movement of a ragdoll standing on its origin and facing +Z, ending in the pose of
    /// its settings. `roles` gives the role of each part, in order.
    pub fn new(settings: &RagdollSettings, roles: &[Option<JointRole>]) -> Self {
        let parts: Vec<Part> = settings
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| Part {
                parent: p.parent.filter(|&parent| parent < i),
                shape: p.shape.clone(),
                position: p.position,
                rotation: p.rotation.normalized(),
                pivot: match &p.joint {
                    Some(
                        RagdollJoint::SwingTwist { pivot, .. }
                        | RagdollJoint::Hinge { pivot, .. }
                        | RagdollJoint::Fixed { pivot },
                    ) => *pivot,
                    None => p.position,
                },
                role: roles.get(i).copied().flatten(),
            })
            .collect();
        let low = parts
            .iter()
            .map(|p| lowest(&p.shape, p.position, p.rotation))
            .fold(f32::INFINITY, f32::min);
        let find = |part| {
            parts
                .iter()
                .rposition(|p| p.role.is_some_and(|r| r.part == part))
        };
        let chest = find(BodyPart::Chest)
            .or_else(|| find(BodyPart::Spine))
            .unwrap_or(0);
        let standing = Key {
            at: 1.,
            turns: vec![Quat::IDENTITY; parts.len()],
        };
        let direct = Path {
            keys: vec![standing.clone()],
            support: Vec::new(),
            planted: 1.,
        };
        let mut result = Self {
            parts,
            low,
            chest,
            face_down: direct.clone(),
            face_up: direct,
        };
        if let Some(shins) = result.legs() {
            let path = |stages: &[Stage; 3], support: Vec<usize>, planted: f32| Path {
                keys: stages
                    .iter()
                    .map(|s| result.key(s))
                    .chain([standing.clone()])
                    .collect(),
                support,
                planted,
            };
            let face_down = path(&FACE_DOWN, vec![shins[0]], FACE_DOWN[1].at);
            let face_up = path(&FACE_UP, shins.to_vec(), FACE_UP[0].at);
            result.face_down = face_down;
            result.face_up = face_up;
        }
        result
    }

    /// Movement of [`RagdollSettings::humanoid`], or of another ragdoll with the same part
    /// names. The arms hang at the end instead of returning to the settings' T pose.
    pub fn humanoid(settings: &RagdollSettings) -> Self {
        let roles: Vec<_> = settings
            .parts
            .iter()
            .map(|p| humanoid_role(&p.name))
            .collect();
        let mut result = Self::new(settings, &roles);
        if result.legs().is_some() {
            let stance = result.key(&Stage {
                at: 1.,
                pitch: [0.; 3],
                thigh: [v(0., -1., 0.); 2],
                shin: [v(0., -1., 0.); 2],
                upper_arm: HANGING,
                forearm: HANGING,
                flat: [true; 2],
            });
            for path in [&mut result.face_down, &mut result.face_up] {
                if let Some(last) = path.keys.last_mut() {
                    *last = stance.clone();
                }
            }
        }
        result
    }

    /// Ends the movement in another standing pose: `rotations` gives the orientation of
    /// each part, in the frame of the settings' parts (for instance arms along the body
    /// for a character whose settings hold them out). Ignored unless there is one
    /// finite rotation per part.
    pub fn ending_in(mut self, rotations: &[Quat]) -> Self {
        if rotations.len() != self.parts.len() || rotations.iter().any(|q| !q.is_finite()) {
            return self;
        }
        let turned: Vec<Quat> = rotations
            .iter()
            .zip(&self.parts)
            .map(|(q, p)| (q.normalized() * p.rotation.inverse()).normalized())
            .collect();
        let turns: Vec<Quat> = self
            .parts
            .iter()
            .zip(&turned)
            .map(|(p, &own)| match p.parent {
                Some(k) => (turned[k].inverse() * own).normalized(),
                None => own,
            })
            .collect();
        for path in [&mut self.face_down, &mut self.face_up] {
            if let Some(last) = path.keys.last_mut() {
                last.turns = turns.clone();
            }
        }
        self
    }

    /// Left and right shins of an upright character with two legs.
    fn legs(&self) -> Option<[usize; 2]> {
        let mut shins = [None; 2];
        let mut thighs = 0;
        for (i, p) in self.parts.iter().enumerate() {
            let Some(role) = p.role else { continue };
            let side = usize::from(role.side == Side::Right);
            match role.part {
                BodyPart::Thigh => thighs += 1,
                BodyPart::Shin if role.side != Side::Center && shins[side].is_none() => {
                    let parent = self.parts[p.parent?].role?;
                    if parent.part != BodyPart::Thigh || parent.side != role.side {
                        return None;
                    }
                    shins[side] = Some(i);
                }
                BodyPart::Shin => return None,
                _ => (),
            }
        }
        let up = self.parts[self.chest].position - self.parts.first()?.position;
        let upright = self.chest != 0 && up.y > 0.8 * up.length();
        (thighs == 2 && upright)
            .then_some(shins)
            .and_then(|[left, right]| Some([left?, right?]))
    }

    /// Rest direction of a bone, from its joint outwards.
    fn bone(&self, part: usize) -> Vec3 {
        self.parts[part].position - self.parts[part].pivot
    }

    fn key(&self, stage: &Stage) -> Key {
        // Rotation of each part in the character's frame.
        let mut turned: Vec<Quat> = Vec::with_capacity(self.parts.len());
        let mut turns = Vec::with_capacity(self.parts.len());
        for (i, p) in self.parts.iter().enumerate() {
            let parent = p.parent.map_or(Quat::IDENTITY, |k| turned[k]);
            let side = usize::from(p.role.is_some_and(|r| r.side == Side::Right));
            // The least turn from the parent that points the bone that way.
            let towards = |d: Vec3| {
                let wanted = Vec3::new(if side == 1 { -d.x } else { d.x }, d.y, d.z);
                align(parent.rotate_vec3(self.bone(i)), wanted).map_or(parent, |turn| turn * parent)
            };
            let own = match p.role.map(|r| r.part) {
                Some(BodyPart::Pelvis) => pitch(stage.pitch[0]),
                Some(BodyPart::Spine) => pitch(0.5 * (stage.pitch[0] + stage.pitch[1])),
                Some(BodyPart::Chest) => pitch(stage.pitch[1]),
                Some(BodyPart::Neck) => pitch(0.5 * (stage.pitch[1] + stage.pitch[2])),
                Some(BodyPart::Head) => pitch(stage.pitch[2]),
                Some(BodyPart::Thigh) => towards(stage.thigh[side]),
                Some(BodyPart::Shin) => towards(stage.shin[side]),
                Some(BodyPart::UpperArm) => towards(stage.upper_arm),
                Some(BodyPart::Forearm) => towards(stage.forearm),
                Some(BodyPart::Foot) if stage.flat[side] => Quat::IDENTITY,
                _ => parent,
            };
            turned.push(own);
            turns.push((parent.inverse() * own).normalized());
        }
        Key {
            at: stage.at,
            turns,
        }
    }

    /// Poses of the parts for the given turns, the root being at its standing position.
    fn assemble(&self, turns: &[Quat]) -> Vec<(Vec3, Quat)> {
        let mut placed: Vec<(Vec3, Quat)> = Vec::with_capacity(self.parts.len());
        for (p, &turn) in self.parts.iter().zip(turns) {
            placed.push(match p.parent {
                None => (p.position, turn),
                Some(k) => {
                    let (at, parent) = placed[k];
                    let own = (parent * turn).normalized();
                    let pivot = at + parent.rotate_vec3(p.pivot - self.parts[k].position);
                    (pivot + own.rotate_vec3(p.position - p.pivot), own)
                }
            });
        }
        placed
    }

    /// Middle of the far ends of the supporting shins.
    fn support(&self, path: &Path, placed: &[(Vec3, Quat)]) -> Vec3 {
        let sum = path.support.iter().fold(Vec3::ZERO, |sum, &i| {
            let (at, turn) = placed[i];
            sum + at + turn.rotate_vec3(self.bone(i))
        });
        sum * (1. / path.support.len().max(1) as f32)
    }

    fn path(&self, rise: &Rise) -> &Path {
        if rise.face_up {
            &self.face_up
        } else {
            &self.face_down
        }
    }

    fn end(path: &Path) -> &[Quat] {
        path.keys.last().map_or(&[], |k| k.turns.as_slice())
    }

    /// Starts from the world poses of the ragdoll's bodies. [`Rise::place`] is then the
    /// most natural place to stand, at the height of the root; correct it with
    /// [`Rise::set_place`]. `None` if the pose is not one of this ragdoll.
    pub fn begin(&self, pose: &[(Vec3, Quat)]) -> Option<Rise> {
        if pose.is_empty()
            || pose.len() != self.parts.len()
            || pose.iter().any(|(p, q)| !p.is_finite() || !q.is_finite())
        {
            return None;
        }
        let turned: Vec<Quat> = pose
            .iter()
            .zip(&self.parts)
            .map(|((_, q), p)| (q.normalized() * p.rotation.inverse()).normalized())
            .collect();
        let turns = self
            .parts
            .iter()
            .zip(&turned)
            .map(|(p, &own)| match p.parent {
                Some(k) => (turned[k].inverse() * own).normalized(),
                None => own,
            })
            .collect();
        let both = |axis| turned[0].rotate_vec3(axis) + turned[self.chest].rotate_vec3(axis);
        let (up, forward) = (both(Vec3::Y) * 0.5, both(Vec3::Z) * 0.5);
        let face_up = forward.y > -0.2;
        let heading = match flat(up) {
            up if up.length() < UPRIGHT => flat(forward),
            up if face_up => up * -1.,
            up => up,
        };
        let yaw = if heading.length() > 1e-3 {
            heading.x.atan2(heading.z)
        } else {
            0.
        };
        let root = pose[0].0;
        let mut rise = Rise {
            root,
            turns,
            face_up,
            yaw,
            place: root,
        };
        // Where the feet land without moving the pelvis.
        let path = self.path(&rise);
        if let Some(key) = path.keys.iter().find(|k| k.at >= path.planted) {
            let turn = Quat::from_axis_angle(Vec3::Y, yaw);
            let origin = self.parts[0].position;
            let offset = if path.support.is_empty() {
                Vec3::ZERO - origin
            } else {
                self.support(path, &self.assemble(&key.turns))
                    - origin
                    - self.support(path, &self.assemble(Self::end(path)))
            };
            rise.place = root + turn.rotate_vec3(flat(offset));
        }
        Some(rise)
    }

    /// World poses of the parts after a share `progress` of the movement, from 0 to 1.
    pub fn pose(&self, rise: &Rise, progress: f32) -> Vec<(Vec3, Quat)> {
        let progress = if progress.is_finite() {
            progress.clamp(0., 1.)
        } else {
            1.
        };
        let path = self.path(rise);
        let heading = Quat::from_axis_angle(Vec3::Y, rise.yaw);
        // The heading only concerns the root.
        let turn = |key: &Key, i: usize| {
            if self.parts[i].parent.is_none() {
                heading * key.turns[i]
            } else {
                key.turns[i]
            }
        };
        let next = path
            .keys
            .iter()
            .position(|k| k.at >= progress)
            .unwrap_or(path.keys.len() - 1);
        let to = &path.keys[next];
        let since = next.checked_sub(1).map(|k| &path.keys[k]);
        let start = since.map_or(0., |k| k.at);
        let share = ease((progress - start) / (to.at - start).max(1e-6));
        let turns: Vec<Quat> = (0..self.parts.len())
            .map(|i| {
                let from = since.map_or(rise.turns[i], |k| turn(k, i));
                from.slerp(turn(to, i), share).normalized()
            })
            .collect();
        let mut placed = self.assemble(&turns);

        let root = placed[0].0;
        let mut target = if path.support.is_empty() {
            rise.place + heading.rotate_vec3(self.parts[0].position)
        } else {
            let foot = self.support(path, &self.assemble(Self::end(path)));
            rise.place + heading.rotate_vec3(foot) - (self.support(path, &placed) - root)
        };
        let low = placed
            .iter()
            .zip(&self.parts)
            .map(|(&(at, turn), p)| lowest(&p.shape, at, turn * p.rotation))
            .fold(f32::INFINITY, f32::min);
        target.y = rise.place.y + self.low + root.y - low;
        // Leave the resting pose without a jump.
        let settle = ease(progress / path.keys[0].at);
        let slide = ease(progress / path.planted);
        let at = Vec3::new(
            rise.root.x + (target.x - rise.root.x) * slide,
            rise.root.y + (target.y - rise.root.y) * settle,
            rise.root.z + (target.z - rise.root.z) * slide,
        );
        for ((position, rotation), p) in placed.iter_mut().zip(&self.parts) {
            *position += at - root;
            *rotation = (*rotation * p.rotation).normalized();
        }
        placed
    }
}

#[cfg(test)]
mod tests;
