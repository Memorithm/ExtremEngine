//! Detailed humanoid skeleton fitted to body measurements.
//!
//! Joints are placed in world space from the measurements and every bind
//! orientation is the identity, so local translations are parent-to-child
//! offsets and inverse bind matrices are pure translations. Each joint carries
//! a rotation constraint (ball or hinge) expressed in that shared frame.

use crate::CharacterError;
use crate::silhouette::BodyMeasurements;
use extrem_animation::{Joint, JointId, Skeleton};
use extrem_math::{Mat4, Transform, Vec3};

/// Rotation freedom of a joint relative to its bind pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointConstraint {
    /// Free swing of the child bone inside a cone, plus twist around it.
    Ball { max_swing: f32, max_twist: f32 },
    /// Single-axis rotation with a positive angle meaning flexion.
    Hinge { axis: Vec3, min: f32, max: f32 },
}

/// Side of a paired body part. Left is the character's own left (+X).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    pub fn sign(self) -> f32 {
        match self {
            Side::Left => 1.0,
            Side::Right => -1.0,
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            Side::Left => "l",
            Side::Right => "r",
        }
    }
}

/// Fingers in hand order from the thumb.
pub const FINGERS: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];

/// Skeleton plus the per-joint data needed to build and export a character.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterRig {
    pub skeleton: Skeleton,
    /// Bind position of each joint in model space.
    pub world_positions: Vec<Vec3>,
    pub constraints: Vec<JointConstraint>,
    /// Where each leaf bone ends (fingertips, head top, toe tips). Interior
    /// joints map to their first child.
    pub bone_tips: Vec<Vec3>,
}

impl CharacterRig {
    pub fn joint(&self, name: &str) -> Option<JointId> {
        self.skeleton
            .joints()
            .iter()
            .position(|joint| joint.name == name)
            .map(JointId)
    }

    pub fn position(&self, name: &str) -> Option<Vec3> {
        self.joint(name).map(|id| self.world_positions[id.0])
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.skeleton.joints().iter().map(|j| j.name.as_str())
    }
}

/// Geometry of one hand derived from the arm, shared by the rig and mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandFrame {
    pub wrist: Vec3,
    /// Along the fingers.
    pub forward: Vec3,
    /// Out of the back of the hand.
    pub back: Vec3,
    /// Across the palm, towards the thumb.
    pub across: Vec3,
    pub palm_length: f32,
    pub palm_half_width: f32,
    pub finger_radius: f32,
}

/// Elbow, wrist and hand placement for `side`.
pub fn arm_layout(m: &BodyMeasurements, side: Side) -> (Vec3, Vec3, Vec3, HandFrame) {
    let s = side.sign();
    let shoulder = m.shoulder(s);
    let tip = m.hand_tip(s);
    let reach = tip - shoulder;
    let length = reach.length().max(1e-3);
    let forward = reach / length;
    let elbow = shoulder + forward * (0.42 * length);
    let wrist = shoulder + forward * (0.77 * length);
    // The palm faces the ground when the arm is raised, the thigh otherwise.
    let mut back = Vec3::Y - forward * forward.dot(Vec3::Y);
    if back.length() < 0.4 {
        back = Vec3::new(s, 0.0, 0.0) - forward * forward.dot(Vec3::new(s, 0.0, 0.0));
    }
    let back = back.normalized();
    let mut across = forward.cross(back).normalized();
    if across.z < 0.0 {
        across *= -1.0;
    }
    let hand = HandFrame {
        wrist,
        forward,
        back,
        across,
        palm_length: 0.13 * length,
        palm_half_width: 0.045 * length,
        finger_radius: 0.0105 * length,
    };
    let clavicle = Vec3::new(s * 0.025 * m.height, m.shoulder_y - 0.02 * m.height, 0.0);
    (clavicle, elbow, wrist, hand)
}

/// Base position, direction and length of a finger.
pub fn finger_layout(hand: &HandFrame, finger: usize) -> (Vec3, Vec3, f32) {
    let length = hand.palm_length * [0.85, 0.82, 0.9, 0.84, 0.66][finger];
    if finger == 0 {
        let base = hand.wrist
            + hand.forward * (0.3 * hand.palm_length)
            + hand.across * (0.9 * hand.palm_half_width);
        let dir = (hand.forward + hand.across * 0.8).normalized();
        return (base, dir, length);
    }
    let offset = [0.0, 0.75, 0.25, -0.25, -0.75][finger] * 2.0 * hand.palm_half_width * 0.9;
    let base = hand.wrist + hand.forward * hand.palm_length + hand.across * offset;
    (base, hand.forward, length)
}

/// Foot frame: ankle, ball and toe tip.
pub fn foot_layout(m: &BodyMeasurements, side: Side) -> (Vec3, Vec3, Vec3, Vec3) {
    let x = match side {
        Side::Left => m.left_foot_x,
        Side::Right => m.right_foot_x,
    };
    let hip = Vec3::new(side.sign() * m.hip_half_width * 0.55, m.hip_y, 0.0);
    let foot = 0.152 * m.height;
    let ankle = Vec3::new(x, m.ankle_y, 0.0);
    let ball = Vec3::new(x, 0.022 * m.height, 0.55 * foot);
    let toe = Vec3::new(x, 0.015 * m.height, 0.78 * foot);
    (hip, ankle, ball, toe)
}

struct Builder {
    joints: Vec<Joint>,
    positions: Vec<Vec3>,
    constraints: Vec<JointConstraint>,
    tips: Vec<Option<Vec3>>,
}

impl Builder {
    fn add(
        &mut self,
        name: String,
        parent: Option<usize>,
        position: Vec3,
        constraint: JointConstraint,
    ) -> usize {
        let local = match parent {
            Some(p) => position - self.positions[p],
            None => position,
        };
        self.joints.push(Joint {
            name,
            parent: parent.map(JointId),
            bind_pose: Transform::from_translation(local),
            inverse_bind_matrix: Mat4::translation(position * -1.0),
        });
        self.positions.push(position);
        self.constraints.push(constraint);
        self.tips.push(None);
        self.joints.len() - 1
    }
}

fn ball(swing_deg: f32, twist_deg: f32) -> JointConstraint {
    JointConstraint::Ball {
        max_swing: swing_deg.to_radians(),
        max_twist: twist_deg.to_radians(),
    }
}

fn hinge(axis: Vec3, min_deg: f32, max_deg: f32) -> JointConstraint {
    JointConstraint::Hinge {
        axis: axis.normalized(),
        min: min_deg.to_radians(),
        max: max_deg.to_radians(),
    }
}

/// Build the 55-joint humanoid rig for `m`.
pub fn build_rig(m: &BodyMeasurements) -> Result<CharacterRig, CharacterError> {
    let mut b = Builder {
        joints: Vec::new(),
        positions: Vec::new(),
        constraints: Vec::new(),
        tips: Vec::new(),
    };
    let h = m.height;
    let pelvis = b.add(
        "pelvis".into(),
        None,
        Vec3::new(0.0, m.hip_y, 0.0),
        ball(180.0, 180.0),
    );
    let spine_01 = b.add(
        "spine_01".into(),
        Some(pelvis),
        Vec3::new(0.0, m.waist_y, -0.01 * h),
        ball(30.0, 20.0),
    );
    let spine_02 = b.add(
        "spine_02".into(),
        Some(spine_01),
        Vec3::new(0.0, (m.waist_y + m.chest_y) * 0.5, -0.012 * h),
        ball(25.0, 20.0),
    );
    let spine_03 = b.add(
        "spine_03".into(),
        Some(spine_02),
        Vec3::new(0.0, m.chest_y, -0.01 * h),
        ball(20.0, 15.0),
    );
    let neck_01 = b.add(
        "neck_01".into(),
        Some(spine_03),
        Vec3::new(0.0, m.shoulder_y - 0.005 * h, -0.008 * h),
        ball(35.0, 40.0),
    );
    let neck_02 = b.add(
        "neck_02".into(),
        Some(neck_01),
        Vec3::new(0.0, (m.shoulder_y + m.neck_y) * 0.5, -0.004 * h),
        ball(25.0, 30.0),
    );
    let head = b.add(
        "head".into(),
        Some(neck_02),
        Vec3::new(0.0, m.neck_y + 0.01 * h, 0.0),
        ball(40.0, 50.0),
    );
    b.tips[head] = Some(Vec3::new(0.0, m.head_top_y, 0.0));
    let head_mid = (m.neck_y + m.head_top_y) * 0.5;
    for side in Side::BOTH {
        let eye = b.add(
            format!("eye_{}", side.suffix()),
            Some(head),
            Vec3::new(
                side.sign() * 0.33 * m.head_half_width,
                head_mid + 0.012 * h,
                0.85 * m.head_half_width,
            ),
            ball(35.0, 0.0),
        );
        b.tips[eye] = Some(b.positions[eye] + Vec3::Z * (0.01 * h));
    }

    for side in Side::BOTH {
        let sx = side.suffix();
        let (clavicle_pos, elbow, wrist, hand) = arm_layout(m, side);
        let shoulder = m.shoulder(side.sign());
        let clavicle = b.add(
            format!("clavicle_{sx}"),
            Some(spine_03),
            clavicle_pos,
            ball(20.0, 10.0),
        );
        let upper = b.add(
            format!("upperarm_{sx}"),
            Some(clavicle),
            shoulder,
            ball(120.0, 90.0),
        );
        let forward = Vec3::Z;
        let lower = b.add(
            format!("lowerarm_{sx}"),
            Some(upper),
            elbow,
            hinge((wrist - elbow).normalized().cross(forward), 0.0, 150.0),
        );
        let hand_joint = b.add(format!("hand_{sx}"), Some(lower), wrist, ball(70.0, 80.0));
        b.tips[hand_joint] = Some(wrist + hand.forward * hand.palm_length);
        for (finger, fname) in FINGERS.iter().enumerate() {
            let (base, dir, length) = finger_layout(&hand, finger);
            let curl = dir.cross(hand.back * -1.0);
            let mut parent = hand_joint;
            let mut along = 0.0;
            for (index, fraction) in [0.45f32, 0.3, 0.25].iter().enumerate() {
                let constraint = if index == 0 {
                    ball(if finger == 0 { 50.0 } else { 80.0 }, 10.0)
                } else {
                    hinge(curl, -5.0, 100.0)
                };
                parent = b.add(
                    format!("{fname}_0{}_{sx}", index + 1),
                    Some(parent),
                    base + dir * along,
                    constraint,
                );
                along += fraction * length;
            }
            b.tips[parent] = Some(base + dir * length);
        }
    }

    for side in Side::BOTH {
        let sx = side.suffix();
        let (hip, ankle, ball_pos, toe) = foot_layout(m, side);
        let knee = Vec3::new((hip.x + ankle.x) * 0.5, m.knee_y, 0.012 * h);
        let thigh = b.add(format!("thigh_{sx}"), Some(pelvis), hip, ball(110.0, 45.0));
        let calf = b.add(
            format!("calf_{sx}"),
            Some(thigh),
            knee,
            hinge(
                (ankle - knee).normalized().cross(Vec3::Z * -1.0),
                0.0,
                150.0,
            ),
        );
        let foot = b.add(format!("foot_{sx}"), Some(calf), ankle, ball(45.0, 25.0));
        let toes = b.add(
            format!("ball_{sx}"),
            Some(foot),
            ball_pos,
            hinge(Vec3::X, -40.0, 60.0),
        );
        b.tips[toes] = Some(toe);
    }

    // Interior joints point at their first child.
    let mut tips = vec![Vec3::ZERO; b.joints.len()];
    for (index, tip) in b.tips.iter().enumerate() {
        tips[index] = match tip {
            Some(t) => *t,
            None => b
                .joints
                .iter()
                .position(|j| j.parent == Some(JointId(index)))
                .map_or(b.positions[index] + Vec3::Y * (0.01 * h), |child| {
                    b.positions[child]
                }),
        };
    }
    let skeleton = Skeleton::new(b.joints).map_err(CharacterError::Skeleton)?;
    Ok(CharacterRig {
        skeleton,
        world_positions: b.positions,
        constraints: b.constraints,
        bone_tips: tips,
    })
}
