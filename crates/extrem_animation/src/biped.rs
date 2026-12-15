//! Shared, immutable motion library and a per-character simulation clock.
//! Y is up, forward is -Z. The caller retains full authority over the body.
use super::ik::{align, two_bone};
use super::layers::{JointMask, Layer};
use super::{
    AnimationClip, AnimationError, InterpolationMode, Joint, JointId, Keyframe, LocalPose, Mat4,
    ModelPose, Quat, Skeleton, Track, Transform, Vec3, blend_poses, sample_clip,
};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Bone {
    Pelvis,
    Spine,
    Chest,
    Head,
    LeftArm,
    LeftForearm,
    LeftHand,
    RightArm,
    RightForearm,
    RightHand,
    LeftThigh,
    LeftShin,
    LeftFoot,
    RightThigh,
    RightShin,
    RightFoot,
}
use Bone::*;

impl Bone {
    pub fn id(self) -> JointId {
        JointId(self as usize)
    }
    pub fn transform(self, pose: &ModelPose) -> Option<Transform> {
        pose.transforms.get(self as usize).copied()
    }
}

const ARMS: [(Bone, Bone, Bone); 2] = [
    (LeftArm, LeftForearm, LeftHand),
    (RightArm, RightForearm, RightHand),
];
const LEGS: [(Bone, Bone, Bone); 2] = [
    (LeftThigh, LeftShin, LeftFoot),
    (RightThigh, RightShin, RightFoot),
];
const LENGTH: f32 = 0.305;
const ANKLE: f32 = 0.084;
const HIP: f32 = 0.69;

fn skeleton() -> Result<Skeleton, AnimationError> {
    let mut joints = Vec::new();
    let mut origins = Vec::new();
    let mut push = |bone: Bone, parent: Option<Bone>, p: Vec3| {
        debug_assert_eq!(joints.len(), bone as usize);
        let origin = parent.map_or(Vec3::ZERO, |b| origins[b as usize]);
        joints.push(Joint {
            name: format!("{bone:?}"),
            parent: parent.map(Bone::id),
            bind_pose: Transform::from_translation(p - origin),
            inverse_bind_matrix: Mat4::translation(p * -1.),
        });
        origins.push(p);
    };
    push(Pelvis, None, Vec3::Y * HIP);
    push(Spine, Some(Pelvis), Vec3::Y * 0.83);
    push(Chest, Some(Spine), Vec3::Y * 1.05);
    push(Head, Some(Chest), Vec3::Y * 1.265);
    for ((arm, forearm, hand), side) in ARMS.into_iter().zip([-1., 1.]) {
        push(arm, Some(Chest), Vec3::new(side * 0.32, 1.19, 0.));
        push(forearm, Some(arm), Vec3::new(side * 0.34, 0.925, 0.));
        push(hand, Some(forearm), Vec3::new(side * 0.35, 0.69, -0.045));
    }
    for ((thigh, shin, foot), side) in LEGS.into_iter().zip([-1., 1.]) {
        push(thigh, Some(Pelvis), Vec3::new(side * 0.13, HIP, 0.));
        push(shin, Some(thigh), Vec3::new(side * 0.13, HIP - LENGTH, 0.));
        push(
            foot,
            Some(shin),
            Vec3::new(side * 0.13, HIP - 2. * LENGTH, 0.),
        );
    }
    Skeleton::new(joints)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionInput {
    /// Actual horizontal speed after collisions, in world units per second.
    pub speed: f32,
    pub vertical_speed: f32,
    pub grounded: bool,
    pub swimming: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Walk,
    Run,
    Rising,
    Falling,
    Landing,
    Swim,
}

/// Local-space ankle target used by both the leg solver and contact effects.
/// Positive pitch is a rotation about local X. Support is a gait signal,
/// never a substitute for checking the physical surface at the foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootTarget {
    pub ankle: Vec3,
    pub pitch: f32,
    pub planted: bool,
}

/// Only this value must be copied for replay. Sampling never advances time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    state: State,
    phase: f32,
    breath: f32,
    stroke: f32,
    moving: f32,
    run: f32,
    air: f32,
    lift: f32,
    swim: f32,
    compression: f32,
    impact: f32,
    fall_speed: f32,
    touchdown: bool,
}

impl Motion {
    pub fn state(&self) -> State {
        self.state
    }
    pub fn phase(&self) -> f32 {
        self.phase
    }
    pub fn advance(&mut self, input: MotionInput, dt: f32) -> Result<(), AnimationError> {
        if !(0.0..=0.1).contains(&dt) {
            return Err(AnimationError::InvalidDeltaTime);
        }
        if !input.speed.is_finite() || input.speed < 0. || !input.vertical_speed.is_finite() {
            return Err(AnimationError::NonFiniteValue);
        }
        if dt == 0. {
            return Ok(());
        }
        let speed = input.speed.min(10.);
        let ground = input.grounded && !input.swimming;
        let airborne = !input.grounded && !input.swimming;
        let contact = ground && matches!(self.state, State::Rising | State::Falling);
        self.touchdown = contact;
        if contact {
            self.impact = (self.fall_speed / 5.).clamp(0., 1.);
        }
        self.compression += (self.impact - self.compression) * (1. - (-35. * dt).exp());
        self.impact *= (-12. * dt).exp();
        self.fall_speed = if airborne {
            (-input.vertical_speed).max(0.)
        } else {
            0.
        };
        self.state = if input.swimming {
            State::Swim
        } else if airborne {
            if input.vertical_speed > 0. {
                State::Rising
            } else {
                State::Falling
            }
        } else if self.compression.max(self.impact) > 0.2 {
            State::Landing
        } else if speed >= 4. {
            State::Run
        } else if speed > 0.05 {
            State::Walk
        } else {
            State::Idle
        };
        let smooth = |v: &mut f32, goal: f32, rate: f32| {
            *v += (goal - *v) * (1. - (-rate * dt).exp());
            if (*v - goal).abs() < 1e-5 {
                *v = goal;
            }
        };
        let activity = if ground && speed > 0.05 {
            (speed / 1.5).min(1.)
        } else {
            0.
        };
        smooth(&mut self.moving, activity, 16.);
        let run = if speed >= 4. {
            ((speed - 3.1) / 2.5).min(1.)
        } else {
            0.
        };
        smooth(&mut self.run, run, 12.);
        smooth(&mut self.swim, if input.swimming { 1. } else { 0. }, 9.);
        smooth(&mut self.air, if airborne { 1. } else { 0. }, 24.);
        smooth(
            &mut self.lift,
            (input.vertical_speed / 4.75).clamp(-1., 1.),
            18.,
        );
        if activity > 0. {
            // Short steps at low speed cover less distance per cycle. Scale
            // the phase denominator by the same factor as the foot travel.
            self.phase = (self.phase + speed * dt / (self.stride() * activity)).rem_euclid(1.);
        }
        self.breath = (self.breath + dt * 0.31).rem_euclid(1.);
        if input.swimming {
            self.stroke = (self.stroke + dt * (0.39 + 0.17 * speed)).rem_euclid(1.);
        }
        Ok(())
    }

    fn stride(&self) -> f32 {
        1.28 + 1.24 * self.run
    }

    /// Left then right. Can be queried on every physics step without
    /// allocating a pose or advancing the animation clock.
    pub fn feet(&self) -> [FootTarget; 2] {
        [
            self.foot(self.phase, -1.),
            self.foot((self.phase + 0.5).fract(), 1.),
        ]
    }

    fn foot(&self, phase: f32, side: f32) -> FootTarget {
        // Phase zero is heel strike. 0.68 / 1.28 > 0.5 guarantees
        // overlapping supports at a walk. A run has a flight interval.
        let span = 0.68 - 0.14 * self.run;
        let support = span / self.stride();
        let swing = ((phase - support) / (1. - support)).clamp(0., 1.);
        let arc = (PI * swing).sin().powi(2);
        let z = if phase < support {
            self.stride() * phase - span * 0.5
        } else {
            span * (0.5 - swing * swing * (3. - 2. * swing))
        };
        let step = Vec3::new(0., (0.113 + 0.125 * self.run) * arc, z) * self.moving;
        let jump = Vec3::new(0., 0.105 + side * self.lift * 0.055, side * 0.14 + 0.065);
        let kick = side * (self.stroke * TAU * 2.).sin();
        let swim = Vec3::new(0., 0.095 + 0.045 * kick, 0.19 + kick * 0.14);
        let foot = step.lerp(jump, self.air).lerp(swim, self.swim);
        let pitch = -0.36 * arc * self.moving - 0.16 * self.air - 0.24 * self.swim;
        let ground = matches!(
            self.state,
            State::Idle | State::Walk | State::Run | State::Landing
        );
        let planted = ground && (self.touchdown || self.moving == 0. || phase <= support);
        FootTarget {
            ankle: Vec3::new(
                side * 0.13,
                ANKLE + if planted { 0. } else { foot.y },
                foot.z,
            ),
            pitch: if planted { 0. } else { pitch },
            planted,
        }
    }
}

/// Normalized cycles. Keep recovery inside the shoulder's forward arc
/// so crossfading into a stroke never flips through the torso.
fn cycle(name: &str, run: f32, swim: bool) -> Result<AnimationClip, AnimationError> {
    let mut tracks = Vec::new();
    let mut channel = |bone: Bone, key: &dyn Fn(f32) -> Quat| {
        tracks.push(Track {
            joint: bone.id(),
            interpolation: InterpolationMode::Slerp,
            keyframes: (0..=16)
                .map(|i| Keyframe {
                    time: i as f32 / 16.,
                    value: key((i % 16) as f32 * TAU / 16.),
                })
                .collect(),
        });
    };
    channel(Chest, &|t| {
        Quat::from_euler(
            -0.035 - 0.085 * run,
            0.13 * (t + 0.45).cos(),
            0.045 * t.sin(),
        )
    });
    for ((upper, lower, hand), side) in ARMS.into_iter().zip([-1., 1.]) {
        channel(upper, &|t| {
            let wave = side * (t + 0.45).cos();
            if swim {
                Quat::from_euler(
                    0.61 + 0.93 * side * t.cos(),
                    -0.13 * t.sin(),
                    side * (0.54 + 0.31 * side * t.sin()),
                )
            } else {
                Quat::from_euler(
                    (0.55 + 0.24 * run) * wave - 0.23 - 0.22 * run,
                    0.,
                    side * 0.095,
                )
            }
        });
        channel(lower, &|t| {
            let bend = if swim {
                0.56 + 0.39 * side * t.cos()
            } else {
                0.52 + 0.62 * run + 0.18 * side * (t + 0.45).cos()
            };
            Quat::from_axis_angle(Vec3::X, bend)
        });
        channel(hand, &|t| {
            Quat::from_axis_angle(Vec3::X, -0.13 + 0.06 * side * t.sin())
        });
    }
    AnimationClip::new(name, 1., vec![], tracks, vec![])
}

#[derive(Debug)]
pub struct BipedRig {
    skeleton: Skeleton,
    bind: ModelPose,
    rest: LocalPose,
    walk: AnimationClip,
    run: AnimationClip,
    swim: AnimationClip,
    upper: JointMask,
}

impl BipedRig {
    pub fn new() -> Result<Self, AnimationError> {
        let skeleton = skeleton()?;
        let rest = LocalPose::from_bind_pose(&skeleton);
        let bind = ModelPose::from_local_pose(&rest, &skeleton)?;
        let upper = JointMask::subtree(&skeleton, Chest.id())?;
        Ok(Self {
            skeleton,
            bind,
            rest,
            upper,
            walk: cycle("Walk", 0., false)?,
            run: cycle("Run", 1., false)?,
            swim: cycle("Swim", 0., true)?,
        })
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }
    pub fn bind(&self) -> &ModelPose {
        &self.bind
    }

    pub fn sample(&self, motion: &Motion) -> Result<ModelPose, AnimationError> {
        let m = motion;
        let sample = |clip, time| sample_clip(clip, &self.skeleton, time, true);
        let mut pose = self.rest.clone();
        let breath = (m.breath * TAU).sin();
        pose.transforms[Spine as usize].rotation = Quat::from_euler(
            -0.014 * breath - 0.18 * m.compression - 0.44 * m.swim,
            0.,
            0.,
        );
        for ((arm, forearm, _), side) in ARMS.into_iter().zip([-1., 1.]) {
            pose.transforms[arm as usize].rotation = Quat::from_euler(-0.07, 0., side * 0.035);
            pose.transforms[forearm as usize].rotation = Quat::from_axis_angle(Vec3::X, 0.10);
        }
        if m.moving > 0. {
            let walk = sample(&self.walk, m.phase)?;
            let gait = if m.run == 0. {
                walk
            } else {
                blend_poses(&walk, &sample(&self.run, m.phase)?, m.run)?
            };
            pose = pose.layered(&gait, &self.upper, m.moving, Layer::Override)?;
        }
        if m.air > 0. {
            let mut jump = self.rest.clone();
            for ((arm, forearm, _), side) in ARMS.into_iter().zip([-1., 1.]) {
                jump.transforms[arm as usize].rotation = Quat::from_euler(
                    0.3 + side * 0.48 * m.lift,
                    0.,
                    side * (0.72 - 0.25 * m.lift),
                );
                jump.transforms[forearm as usize].rotation = Quat::from_axis_angle(Vec3::X, 0.55);
            }
            pose = pose.layered(&jump, &self.upper, m.air, Layer::Override)?;
        }
        if m.swim > 0. {
            pose = pose.layered(
                &sample(&self.swim, m.stroke)?,
                &self.upper,
                m.swim,
                Layer::Override,
            )?;
        }
        let local = &mut pose.transforms;
        let torso = local[Spine as usize].rotation * local[Chest as usize].rotation;
        local[Head as usize].rotation = torso.inverse().slerp(Quat::IDENTITY, 0.22);
        let feet = m.feet();
        let sway = -0.026 * (TAU * m.phase).cos() * m.moving;
        let mut height = HIP - 0.012 - 0.105 * m.compression + 0.004 * breath;
        for FootTarget { ankle: target, .. } in feet {
            let dx = sway;
            let reach = (2. * LENGTH - 0.003).powi(2) - target.z.powi(2) - dx * dx;
            height = height.min(target.y + reach.max(0.).sqrt());
        }
        local[Pelvis as usize].translation = Vec3::new(sway, height, 0.);
        for (
            (hip, knee, ankle),
            FootTarget {
                ankle: target,
                pitch,
                ..
            },
        ) in LEGS.into_iter().zip(feet)
        {
            let root = local[Pelvis as usize].translation + local[hip as usize].translation;
            let pole = root - Vec3::Z;
            let reach = two_bone(root, target, pole, LENGTH, LENGTH)
                .map_err(|_| AnimationError::InvalidTransform)?;
            let rotation =
                |v| align(Vec3::Y * -1., v).map_err(|_| AnimationError::InvalidTransform);
            let thigh = rotation(reach.bend - root)?;
            let shin = rotation(reach.end - reach.bend)?;
            local[hip as usize].rotation = thigh;
            local[knee as usize].rotation = thigh.inverse() * shin;
            local[ankle as usize].rotation = shin.inverse() * Quat::from_axis_angle(Vec3::X, pitch);
        }
        ModelPose::from_local_pose(&pose, &self.skeleton)
    }
}
