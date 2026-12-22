//! Parametric rig templates for common body plans.
//!
//! Every template uses identity bind rotations, +Y up and a character facing
//! +Z, so its left side is +X. Limit axes are therefore expressed in model
//! axes. Left-side joints are authored once and mirrored across the YZ plane:
//! offsets flip X, rotation axes (pseudovectors) flip Y and Z.
use super::{
    Archetype, BodyPart, ChainDef, JointLimit, JointRole, RigDefinition, RigJointDef, Side,
};
use extrem_math::{Transform, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// Incremental rig builder used by the templates; also usable for custom rigs.
#[derive(Clone, Debug)]
pub struct RigBuilder {
    definition: RigDefinition,
}

fn mirror_offset(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}

fn mirror_axis(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.y, -v.z)
}

fn mirror_limit(limit: JointLimit) -> JointLimit {
    match limit {
        JointLimit::Free | JointLimit::Fixed => limit,
        JointLimit::Hinge { axis, min, max } => JointLimit::Hinge {
            axis: mirror_axis(axis),
            min,
            max,
        },
        JointLimit::BallSocket {
            twist_axis,
            swing_axis,
            swing_limit_1,
            swing_limit_2,
            twist_min,
            twist_max,
        } => JointLimit::BallSocket {
            // The twist axis is a direction along the bone, so it mirrors like
            // an offset. The swing basis mirrors as an axis so that the second
            // half-axis keeps its meaning.
            twist_axis: mirror_offset(twist_axis),
            swing_axis: mirror_offset(swing_axis),
            swing_limit_1,
            swing_limit_2,
            twist_min: -twist_max,
            twist_max: -twist_min,
        },
        // Reflection reverses the second axis of the mirrored basis, so the
        // reach along the first axis swaps sides.
        JointLimit::AsymmetricSocket {
            twist_axis,
            swing_axis,
            swing_positive_1,
            swing_negative_1,
            swing_positive_2,
            swing_negative_2,
            twist_min,
            twist_max,
        } => JointLimit::AsymmetricSocket {
            twist_axis: mirror_offset(twist_axis),
            swing_axis: mirror_offset(swing_axis),
            swing_positive_1: swing_negative_1,
            swing_negative_1: swing_positive_1,
            swing_positive_2,
            swing_negative_2,
            twist_min: -twist_max,
            twist_max: -twist_min,
        },
    }
}

fn suffix(side: Side) -> &'static str {
    match side {
        Side::Center => "",
        Side::Left => ".L",
        Side::Right => ".R",
    }
}

impl RigBuilder {
    pub fn new(name: impl Into<String>, archetype: Archetype) -> Self {
        Self {
            definition: RigDefinition::new(name, archetype),
        }
    }

    /// Adds a joint at `offset` from its parent with an identity bind rotation.
    pub fn joint(
        &mut self,
        name: impl Into<String>,
        parent: Option<&str>,
        offset: Vec3,
        limit: JointLimit,
        role: Option<JointRole>,
    ) -> &mut Self {
        self.definition.joints.push(RigJointDef {
            name: name.into(),
            parent: parent.map(str::to_owned),
            bind: Transform::from_translation(offset),
            limit,
            role,
            mirror: None,
        });
        self
    }

    /// Adds a left/right pair. `base` is the name without side suffix and
    /// `parent` is resolved per side when it is itself a sided base name
    /// (ending in `*`), or used as is otherwise. Values describe the left side.
    pub fn pair(
        &mut self,
        base: &str,
        parent: &str,
        left_offset: Vec3,
        left_limit: JointLimit,
        role: JointRole,
    ) -> &mut Self {
        for side in [Side::Left, Side::Right] {
            let name = format!("{base}{}", suffix(side));
            let parent_name = match parent.strip_suffix('*') {
                Some(p) => format!("{p}{}", suffix(side)),
                None => parent.to_owned(),
            };
            let left = side == Side::Left;
            self.definition.joints.push(RigJointDef {
                name,
                parent: Some(parent_name),
                bind: Transform::from_translation(if left {
                    left_offset
                } else {
                    mirror_offset(left_offset)
                }),
                limit: if left {
                    left_limit
                } else {
                    mirror_limit(left_limit)
                },
                role: Some(JointRole { side, ..role }),
                mirror: Some(format!("{base}{}", suffix(side.mirrored()))),
            });
        }
        self
    }

    pub fn chain(&mut self, name: impl Into<String>, joints: &[String]) -> &mut Self {
        self.definition.chains.push(ChainDef {
            name: name.into(),
            joints: joints.to_vec(),
        });
        self
    }

    /// Adds the same chain for both sides from sided base names.
    pub fn chain_pair(&mut self, base: &str, joints: &[&str]) -> &mut Self {
        for side in [Side::Left, Side::Right] {
            let names: Vec<String> = joints
                .iter()
                .map(|j| format!("{j}{}", suffix(side)))
                .collect();
            self.chain(format!("{base}{}", suffix(side)), &names);
        }
        self
    }

    pub fn build(self) -> RigDefinition {
        self.definition
    }
}

fn role(part: BodyPart) -> JointRole {
    JointRole::new(part, Side::Center)
}

fn hinge(axis: Vec3, min: f32, max: f32) -> JointLimit {
    JointLimit::Hinge { axis, min, max }
}

fn socket(twist_axis: Vec3, swing_axis: Vec3, s1: f32, s2: f32, twist: f32) -> JointLimit {
    JointLimit::BallSocket {
        twist_axis,
        swing_axis,
        swing_limit_1: s1,
        swing_limit_2: s2,
        twist_min: -twist,
        twist_max: twist,
    }
}

/// Options of [`humanoid`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanoidOptions {
    /// Standing height in units, from the soles to the top of the head.
    pub height: f32,
    /// Spine joints between the pelvis and the chest (1 to 6).
    pub spine_segments: u8,
    /// Neck joints (1 to 4).
    pub neck_segments: u8,
    /// Three phalanges per finger and thumb.
    pub fingers: bool,
    /// Jaw, tongue, eyes, eyelids, brows and lip corners.
    pub face: bool,
    /// Twist helpers on the upper arm and forearm.
    pub twist_joints: bool,
}

impl Default for HumanoidOptions {
    fn default() -> Self {
        Self {
            height: 1.8,
            spine_segments: 3,
            neck_segments: 2,
            fingers: true,
            face: true,
            twist_joints: true,
        }
    }
}

/// Biped with articulated spine, neck, hands, feet and face.
///
/// With default options the rig has 72 joints. Chains: `spine`, `arm.L/R`
/// (upper arm, forearm, hand), `leg.L/R` (thigh, shin, foot, toes) and one
/// chain per finger (`thumb.L`, `index.L`…).
pub fn humanoid(options: HumanoidOptions) -> RigDefinition {
    let h = if options.height.is_finite() && options.height > 0. {
        options.height
    } else {
        1.8
    };
    let spine_n = options.spine_segments.clamp(1, 6);
    let neck_n = options.neck_segments.clamp(1, 4);
    let mut b = RigBuilder::new("humanoid", Archetype::Humanoid);
    let v = |x: f32, y: f32, z: f32| Vec3::new(x * h, y * h, z * h);

    b.joint(
        "root",
        None,
        Vec3::ZERO,
        JointLimit::Free,
        Some(role(BodyPart::Root)),
    );
    b.joint(
        "pelvis",
        Some("root"),
        v(0., 0.56, 0.),
        JointLimit::Free,
        Some(role(BodyPart::Pelvis)),
    );

    // Spine from the pelvis to the chest, then neck to head.
    let mut spine_chain = vec!["pelvis".to_owned()];
    let torso = 0.19 / f32::from(spine_n + 1);
    let mut parent = "pelvis".to_owned();
    for i in 0..spine_n {
        let name = format!("spine.{i}");
        b.joint(
            &name,
            Some(&parent),
            v(0., torso, 0.),
            socket(Vec3::Y, Vec3::Z, 0.3, 0.35, 0.35),
            Some(role(BodyPart::Spine).segment(i)),
        );
        spine_chain.push(name.clone());
        parent = name;
    }
    b.joint(
        "chest",
        Some(&parent),
        v(0., torso, 0.),
        socket(Vec3::Y, Vec3::Z, 0.25, 0.3, 0.3),
        Some(role(BodyPart::Chest)),
    );
    spine_chain.push("chest".to_owned());
    parent = "chest".to_owned();
    let neck = 0.07 / f32::from(neck_n);
    let mut neck_offset = v(0., 0.1, 0.);
    for i in 0..neck_n {
        let name = format!("neck.{i}");
        b.joint(
            &name,
            Some(&parent),
            neck_offset,
            socket(Vec3::Y, Vec3::Z, 0.45, 0.5, 0.6),
            Some(role(BodyPart::Neck).segment(i)),
        );
        spine_chain.push(name.clone());
        parent = name;
        neck_offset = v(0., neck, 0.);
    }
    b.joint(
        "head",
        Some(&parent),
        neck_offset,
        socket(Vec3::Y, Vec3::Z, 0.5, 0.6, 0.9),
        Some(role(BodyPart::Head)),
    );
    spine_chain.push("head".to_owned());
    b.chain("spine", &spine_chain);

    if options.face {
        b.joint(
            "jaw",
            Some("head"),
            v(0., -0.01, 0.02),
            hinge(Vec3::X, -0.05, 0.5),
            Some(role(BodyPart::Jaw)),
        );
        b.joint(
            "tongue.0",
            Some("jaw"),
            v(0., -0.005, 0.03),
            socket(Vec3::Z, Vec3::X, 0.4, 0.4, 0.3),
            Some(role(BodyPart::Tongue)),
        );
        b.joint(
            "tongue.1",
            Some("tongue.0"),
            v(0., 0., 0.025),
            socket(Vec3::Z, Vec3::X, 0.6, 0.6, 0.4),
            Some(role(BodyPart::Tongue).segment(1)),
        );
        b.pair(
            "eye",
            "head",
            v(0.017, 0.045, 0.05),
            socket(Vec3::Z, Vec3::X, 0.45, 0.6, 0.),
            role(BodyPart::Eye),
        );
        b.pair(
            "eyelid_upper",
            "head",
            v(0.017, 0.05, 0.055),
            hinge(Vec3::X, -0.3, 1.2),
            role(BodyPart::Eyelid),
        );
        b.pair(
            "eyelid_lower",
            "head",
            v(0.017, 0.04, 0.055),
            hinge(Vec3::X, -0.6, 0.3),
            role(BodyPart::Eyelid).segment(1),
        );
        b.pair(
            "brow",
            "head",
            v(0.02, 0.06, 0.055),
            JointLimit::Free,
            role(BodyPart::Brow),
        );
        b.pair(
            "lip_corner",
            "jaw",
            v(0.012, 0.005, 0.035),
            JointLimit::Free,
            role(BodyPart::Lip),
        );
    }

    // Arms, left side along +X with the palm facing down.
    b.pair(
        "clavicle",
        "chest",
        v(0.02, 0.08, 0.01),
        socket(Vec3::X, Vec3::Z, 0.25, 0.35, 0.2),
        role(BodyPart::Clavicle),
    );
    b.pair(
        "upper_arm",
        "clavicle*",
        v(0.1, 0., -0.01),
        // Half-axis 1 rotates around Z (raise/lower), 2 around -Y (forward/back).
        socket(Vec3::X, Vec3::Z, 1.6, 1.4, 1.4),
        role(BodyPart::UpperArm),
    );
    b.pair(
        "forearm",
        "upper_arm*",
        v(0.17, 0., 0.),
        // Forward bend of the left forearm is a negative turn around +Y.
        hinge(Vec3::Y * -1., 0., 2.6),
        role(BodyPart::Forearm),
    );
    b.pair(
        "hand",
        "forearm*",
        v(0.145, 0., 0.),
        socket(Vec3::X, Vec3::Z, 1.2, 0.45, 0.2),
        role(BodyPart::Hand),
    );
    if options.twist_joints {
        b.pair(
            "upper_arm_twist",
            "upper_arm*",
            v(0.085, 0., 0.),
            hinge(Vec3::X, -1.4, 1.4),
            role(BodyPart::UpperArmTwist),
        );
        b.pair(
            "forearm_twist",
            "forearm*",
            v(0.08, 0., 0.),
            hinge(Vec3::X, -1.5, 1.5),
            role(BodyPart::ForearmTwist),
        );
    }
    b.chain_pair("arm", &["upper_arm", "forearm", "hand"]);

    if options.fingers {
        // (name, part, base offset from the wrist, phalanx length)
        let fingers = [
            ("index", BodyPart::IndexFinger, v(0.05, 0., 0.018), 0.022),
            ("middle", BodyPart::MiddleFinger, v(0.052, 0., 0.005), 0.024),
            ("ring", BodyPart::RingFinger, v(0.05, 0., -0.008), 0.022),
            ("little", BodyPart::LittleFinger, v(0.045, 0., -0.02), 0.017),
        ];
        // Curling toward the palm (-Y) is a turn around -Z for the left hand.
        let curl = Vec3::Z * -1.;
        for (name, part, base, len) in fingers {
            let mut parent = "hand*".to_owned();
            let mut offset = base;
            let mut names = Vec::new();
            for s in 0..3u8 {
                let joint = format!("{name}.{s}");
                let limit = if s == 0 {
                    socket(Vec3::X, Vec3::Z, 1.6, 0.3, 0.15)
                } else {
                    hinge(curl, -0.1, 1.8)
                };
                b.pair(&joint, &parent, offset, limit, role(part).segment(s));
                parent = format!("{joint}*");
                offset = v(len, 0., 0.);
                names.push(joint);
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            b.chain_pair(name, &names);
        }
        let mut parent = "hand*".to_owned();
        let mut offset = v(0.02, -0.01, 0.025);
        let mut names = Vec::new();
        for s in 0..3u8 {
            let joint = format!("thumb.{s}");
            let limit = if s == 0 {
                socket(Vec3::new(1., 0., 1.), Vec3::Y, 0.8, 0.7, 0.6)
            } else {
                hinge(Vec3::new(-1., 0., 1.).normalized() * -1., -0.2, 1.3)
            };
            b.pair(
                &joint,
                &parent,
                offset,
                limit,
                role(BodyPart::Thumb).segment(s),
            );
            parent = format!("{joint}*");
            offset = v(0.02, 0., 0.02) * FRAC_1_SQRT_2;
            names.push(joint);
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        b.chain_pair("thumb", &names);
    }

    // Legs along -Y.
    b.pair(
        "thigh",
        "pelvis",
        v(0.055, -0.03, 0.),
        // Axis 1 around Z: abduction 0.8, adduction 0.4. Axis 2 around -X:
        // flexion 1.9, extension 0.35.
        JointLimit::AsymmetricSocket {
            twist_axis: Vec3::Y * -1.,
            swing_axis: Vec3::Z,
            swing_positive_1: 0.8,
            swing_negative_1: 0.4,
            swing_positive_2: 1.9,
            swing_negative_2: 0.35,
            twist_min: -0.7,
            twist_max: 0.7,
        },
        role(BodyPart::Thigh),
    );
    b.pair(
        "shin",
        "thigh*",
        v(0., -0.245, 0.),
        hinge(Vec3::X, 0., 2.5),
        role(BodyPart::Shin),
    );
    b.pair(
        "foot",
        "shin*",
        v(0., -0.245, 0.),
        socket(Vec3::Z, Vec3::X, 0.8, 0.35, 0.3),
        role(BodyPart::Foot),
    );
    b.pair(
        "toes",
        "foot*",
        v(0., -0.04, 0.08),
        hinge(Vec3::X, -0.8, 0.6),
        role(BodyPart::Toes),
    );
    b.chain_pair("leg", &["thigh", "shin", "foot", "toes"]);
    b.build()
}

const FRAC_1_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Options of [`quadruped`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadrupedOptions {
    /// Height of the withers above the ground.
    pub shoulder_height: f32,
    /// Distance between the hips and the shoulders.
    pub body_length: f32,
    /// Spine joints between hips and chest (1 to 8).
    pub spine_segments: u8,
    /// Neck joints (1 to 8).
    pub neck_segments: u8,
    /// Tail joints (0 to 32).
    pub tail_segments: u8,
}

impl Default for QuadrupedOptions {
    fn default() -> Self {
        Self {
            shoulder_height: 0.6,
            body_length: 0.7,
            spine_segments: 3,
            neck_segments: 3,
            tail_segments: 6,
        }
    }
}

/// Four-legged body with digitigrade legs, articulated neck, jaw, ears and tail.
pub fn quadruped(options: QuadrupedOptions) -> RigDefinition {
    let h = positive(options.shoulder_height, 0.6);
    let l = positive(options.body_length, 0.7);
    let spine_n = options.spine_segments.clamp(1, 8);
    let neck_n = options.neck_segments.clamp(1, 8);
    let tail_n = options.tail_segments.min(32);
    let mut b = RigBuilder::new("quadruped", Archetype::Quadruped);

    b.joint(
        "root",
        None,
        Vec3::ZERO,
        JointLimit::Free,
        Some(role(BodyPart::Root)),
    );
    b.joint(
        "pelvis",
        Some("root"),
        Vec3::new(0., h * 0.97, -l * 0.5),
        JointLimit::Free,
        Some(role(BodyPart::Pelvis)),
    );
    let mut spine = vec!["pelvis".to_owned()];
    let step = l / f32::from(spine_n + 1);
    let mut parent = "pelvis".to_owned();
    for i in 0..spine_n {
        let name = format!("spine.{i}");
        b.joint(
            &name,
            Some(&parent),
            Vec3::new(0., 0., step),
            socket(Vec3::Z, Vec3::Y, 0.25, 0.3, 0.2),
            Some(role(BodyPart::Spine).segment(i)),
        );
        spine.push(name.clone());
        parent = name;
    }
    b.joint(
        "chest",
        Some(&parent),
        Vec3::new(0., 0., step),
        socket(Vec3::Z, Vec3::Y, 0.25, 0.3, 0.2),
        Some(role(BodyPart::Chest)),
    );
    spine.push("chest".to_owned());
    parent = "chest".to_owned();
    let neck = h * 0.45 / f32::from(neck_n);
    let up_forward = Vec3::new(0., 0.6, 0.8);
    for i in 0..neck_n {
        let name = format!("neck.{i}");
        b.joint(
            &name,
            Some(&parent),
            up_forward * neck,
            socket(up_forward, Vec3::X, 0.4, 0.45, 0.3),
            Some(role(BodyPart::Neck).segment(i)),
        );
        spine.push(name.clone());
        parent = name;
    }
    b.joint(
        "head",
        Some(&parent),
        up_forward * neck,
        socket(Vec3::Z, Vec3::Y, 0.6, 0.6, 0.5),
        Some(role(BodyPart::Head)),
    );
    spine.push("head".to_owned());
    b.chain("spine", &spine);
    b.joint(
        "jaw",
        Some("head"),
        Vec3::new(0., -h * 0.05, h * 0.05),
        hinge(Vec3::X, -0.05, 0.7),
        Some(role(BodyPart::Jaw)),
    );
    b.pair(
        "ear",
        "head",
        Vec3::new(h * 0.06, h * 0.08, -h * 0.02),
        socket(Vec3::Y, Vec3::Z, 0.8, 0.8, 0.6),
        role(BodyPart::Ear),
    );
    b.pair(
        "eye",
        "head",
        Vec3::new(h * 0.04, h * 0.04, h * 0.08),
        socket(Vec3::Z, Vec3::X, 0.4, 0.5, 0.),
        role(BodyPart::Eye),
    );

    // Front legs: shoulder blade, upper arm, forearm, wrist, toes.
    let leg = h * 0.3;
    let front = [
        (
            "scapula",
            BodyPart::Clavicle,
            Vec3::new(h * 0.12, -h * 0.05, 0.),
            socket(Vec3::Y * -1., Vec3::Z, 0.15, 0.5, 0.1),
        ),
        (
            "upper_arm",
            BodyPart::UpperArm,
            Vec3::new(0., -h * 0.2, 0.),
            socket(Vec3::Y * -1., Vec3::Z, 0.3, 1.2, 0.3),
        ),
        (
            "forearm",
            BodyPart::Forearm,
            Vec3::new(0., -leg, 0.),
            hinge(Vec3::X, -2.4, 0.1),
        ),
        (
            "hand",
            BodyPart::Hand,
            Vec3::new(0., -leg, 0.),
            hinge(Vec3::X, -0.2, 2.0),
        ),
        (
            "front_toes",
            BodyPart::Toes,
            Vec3::new(0., -h * 0.12, h * 0.04),
            hinge(Vec3::X, -0.6, 0.8),
        ),
    ];
    leg_pair(&mut b, "chest", &front, 0, "front_leg");
    let hind = [
        (
            "thigh",
            BodyPart::Thigh,
            Vec3::new(h * 0.11, -h * 0.05, 0.),
            socket(Vec3::Y * -1., Vec3::Z, 0.4, 1.3, 0.3),
        ),
        (
            "shin",
            BodyPart::Shin,
            Vec3::new(0., -leg, h * 0.08),
            hinge(Vec3::X, 0., 2.4),
        ),
        (
            "foot",
            BodyPart::Foot,
            Vec3::new(0., -leg, -h * 0.1),
            hinge(Vec3::X, -2.2, 0.1),
        ),
        (
            "hind_toes",
            BodyPart::Toes,
            Vec3::new(0., -h * 0.18, h * 0.04),
            hinge(Vec3::X, -0.6, 0.8),
        ),
    ];
    leg_pair(&mut b, "pelvis", &hind, 0, "hind_leg");

    if tail_n > 0 {
        let names = segmented_chain(
            &mut b,
            "tail",
            "pelvis",
            tail_n,
            Vec3::new(0., -0.3, -1.).normalized() * (l * 0.7 / f32::from(tail_n)),
            role(BodyPart::Tail),
            0.45,
            0.3,
        );
        b.chain("tail", &names);
    }
    b.build()
}

fn positive(v: f32, default: f32) -> f32 {
    if v.is_finite() && v > 0. { v } else { default }
}

type LegSegment = (&'static str, BodyPart, Vec3, JointLimit);

fn leg_pair(b: &mut RigBuilder, root: &str, segments: &[LegSegment], limb: u8, chain: &str) {
    let mut parent = root.to_owned();
    let mut names = Vec::new();
    for &(name, part, offset, limit) in segments {
        b.pair(
            name,
            &parent,
            offset,
            limit,
            JointRole::new(part, Side::Left).limb(limb),
        );
        parent = format!("{name}*");
        names.push(name);
    }
    b.chain_pair(chain, &names);
}

#[allow(clippy::too_many_arguments)]
fn segmented_chain(
    b: &mut RigBuilder,
    prefix: &str,
    parent: &str,
    segments: u8,
    step: Vec3,
    base_role: JointRole,
    swing: f32,
    twist: f32,
) -> Vec<String> {
    let mut parent = parent.to_owned();
    let mut names = Vec::with_capacity(usize::from(segments));
    for i in 0..segments {
        let name = format!("{prefix}.{i}");
        b.joint(
            &name,
            Some(&parent),
            step,
            JointLimit::cone(step, swing, twist),
            Some(base_role.segment(i)),
        );
        parent = name.clone();
        names.push(name);
    }
    names
}

/// Options of [`multiped`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultipedOptions {
    /// Pairs of legs, one body segment per pair (1 to 32).
    pub leg_pairs: u8,
    /// Length of one body segment.
    pub segment_length: f32,
    /// Distance from the body axis to a leg tip at rest.
    pub leg_span: f32,
    /// Pairs of antennae on the head (0 to 2).
    pub antennae: u8,
}

impl Default for MultipedOptions {
    fn default() -> Self {
        Self {
            leg_pairs: 4,
            segment_length: 0.15,
            leg_span: 0.35,
            antennae: 1,
        }
    }
}

/// Segmented body with any number of leg pairs (insects, spiders, myriapods).
/// Each leg has a base socket and three hinges (`leg.<pair>.<segment>.L/R`).
pub fn multiped(options: MultipedOptions) -> RigDefinition {
    let pairs = options.leg_pairs.clamp(1, 32);
    let seg = positive(options.segment_length, 0.15);
    let span = positive(options.leg_span, 0.35);
    let mut b = RigBuilder::new("multiped", Archetype::Multiped);
    b.joint(
        "root",
        None,
        Vec3::ZERO,
        JointLimit::Free,
        Some(role(BodyPart::Root)),
    );
    b.joint(
        "head",
        Some("root"),
        Vec3::new(0., span * 0.5, seg * f32::from(pairs) * 0.5),
        JointLimit::Free,
        Some(role(BodyPart::Head)),
    );
    b.joint(
        "jaw",
        Some("head"),
        Vec3::new(0., 0., seg * 0.4),
        hinge(Vec3::X, -0.1, 0.6),
        Some(role(BodyPart::Jaw)),
    );
    for a in 0..options.antennae.min(2) {
        let base = format!("antenna.{a}");
        let mut parent = "head".to_owned();
        let mut names = Vec::new();
        for s in 0..3u8 {
            let joint = format!("{base}.{s}");
            let offset = if s == 0 {
                Vec3::new(seg * 0.15 * f32::from(a + 1), seg * 0.2, seg * 0.3)
            } else {
                Vec3::new(seg * 0.1, seg * 0.15, seg * 0.4)
            };
            b.pair(
                &joint,
                &parent,
                offset,
                JointLimit::cone(Vec3::new(0.2, 0.3, 1.), 0.8, 0.3),
                JointRole::new(BodyPart::Antenna, Side::Left)
                    .limb(a)
                    .segment(s),
            );
            parent = format!("{joint}*");
            names.push(joint);
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        b.chain_pair(&base, &names);
    }
    let mut parent = "head".to_owned();
    let mut body = vec!["head".to_owned()];
    for p in 0..pairs {
        let name = format!("body.{p}");
        b.joint(
            &name,
            Some(&parent),
            Vec3::new(0., 0., -seg),
            socket(Vec3::Z * -1., Vec3::Y, 0.3, 0.25, 0.15),
            Some(role(BodyPart::Spine).segment(p)),
        );
        body.push(name.clone());
        let fan = (f32::from(p) / f32::from(pairs.max(2) - 1) - 0.5) * 0.8;
        let out = Vec3::new(fan.cos(), 0., -fan.sin());
        let leg = [
            (
                "base",
                BodyPart::LegBase,
                out * (span * 0.12),
                socket(out, Vec3::Y, 0.6, 0.5, 0.3),
            ),
            (
                "upper",
                BodyPart::Thigh,
                out * (span * 0.3) + Vec3::Y * (span * 0.25),
                hinge(Vec3::new(-out.z, 0., out.x), -1.2, 1.2),
            ),
            (
                "lower",
                BodyPart::Shin,
                out * (span * 0.35) - Vec3::Y * (span * 0.45),
                hinge(Vec3::new(-out.z, 0., out.x), -1.6, 0.8),
            ),
            (
                "tip",
                BodyPart::Foot,
                out * (span * 0.23) - Vec3::Y * (span * 0.3),
                hinge(Vec3::new(-out.z, 0., out.x), -0.8, 0.8),
            ),
        ];
        let mut leg_parent = name.clone();
        let mut leg_names = Vec::new();
        for (part_name, part, offset, limit) in leg {
            let joint = format!("leg.{p}.{part_name}");
            b.pair(
                &joint,
                &leg_parent,
                offset,
                limit,
                JointRole::new(part, Side::Left).limb(p),
            );
            leg_parent = format!("{joint}*");
            leg_names.push(joint);
        }
        let leg_names: Vec<&str> = leg_names.iter().map(String::as_str).collect();
        b.chain_pair(&format!("leg.{p}"), &leg_names);
        parent = name;
    }
    b.chain("body", &body);
    b.build()
}

/// Options of [`serpentine`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SerpentineOptions {
    /// Joints along the body (2 to 256).
    pub segments: u16,
    pub length: f32,
    /// Maximum bend per joint, in radians.
    pub bend: f32,
}

impl Default for SerpentineOptions {
    fn default() -> Self {
        Self {
            segments: 24,
            length: 2.,
            bend: 0.5,
        }
    }
}

/// Limbless chain (snake, eel, tentacle, worm) laid along -Z with a head and jaw at +Z.
pub fn serpentine(options: SerpentineOptions) -> RigDefinition {
    let n = options.segments.clamp(2, 256);
    let len = positive(options.length, 2.);
    let bend = if options.bend.is_finite() {
        options.bend.clamp(0., PI)
    } else {
        0.5
    };
    let step = len / f32::from(n);
    let mut b = RigBuilder::new("serpentine", Archetype::Serpentine);
    b.joint(
        "root",
        None,
        Vec3::ZERO,
        JointLimit::Free,
        Some(role(BodyPart::Root)),
    );
    b.joint(
        "head",
        Some("root"),
        Vec3::new(0., step * 0.5, len * 0.5),
        JointLimit::Free,
        Some(role(BodyPart::Head)),
    );
    b.joint(
        "jaw",
        Some("head"),
        Vec3::new(0., -step * 0.1, step * 0.6),
        hinge(Vec3::X, -0.05, 1.4),
        Some(role(BodyPart::Jaw)),
    );
    let mut parent = "head".to_owned();
    let mut names = vec!["head".to_owned()];
    for i in 0..n {
        let name = format!("body.{i}");
        let segment = u8::try_from(i).unwrap_or(u8::MAX);
        b.joint(
            &name,
            Some(&parent),
            Vec3::new(0., 0., -step),
            socket(
                Vec3::Z * -1.,
                Vec3::Y,
                bend,
                bend * 0.6,
                (bend * 0.3).min(FRAC_PI_2),
            ),
            Some(role(BodyPart::Spine).segment(segment)),
        );
        names.push(name.clone());
        parent = name;
    }
    b.chain("body", &names);
    b.build()
}
