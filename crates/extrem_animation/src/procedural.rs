//! Procedural motion: stepping gaits for any number of legs, spring
//! dynamics for tails and tentacles, and travelling waves for limbless bodies.
use crate::ik::solver::{
    CcdOptions, SolveError, model_transform, orient_chain_to_points, solve_chain,
};
use crate::rig::Rig;
use crate::rig::limits::angle_between;
use crate::{AnimationError, JointId, LocalPose};
use extrem_math::{Quat, Transform, Vec3};

/// One leg of a procedural gait.
#[derive(Clone, Debug, PartialEq)]
pub struct GaitLeg {
    /// Joints from the leg root to the foot.
    pub chain: Vec<JointId>,
    /// Rest position of the foot in the body (model) frame, on the ground.
    pub rest: Vec3,
    /// Legs of the same group step together; groups take turns.
    pub group: u8,
}

/// Settings of a [`Gait`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaitSettings {
    /// A planted foot farther than this from its target starts a step.
    pub step_threshold: f32,
    /// Duration of one swing, in seconds.
    pub step_duration: f32,
    /// Peak height of the swing arc.
    pub step_height: f32,
    /// How far ahead of the rest point the foot lands, in seconds of body motion.
    pub lead: f32,
}

impl Default for GaitSettings {
    fn default() -> Self {
        Self {
            step_threshold: 0.12,
            step_duration: 0.25,
            step_height: 0.06,
            lead: 0.12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Swing {
    from: Vec3,
    to: Vec3,
    elapsed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Foot {
    planted: Vec3,
    swing: Option<Swing>,
}

/// Errors of procedural motion.
#[derive(Clone, Debug, PartialEq)]
pub enum ProceduralError {
    InvalidSettings,
    Solve(SolveError),
    Animation(AnimationError),
}

impl From<SolveError> for ProceduralError {
    fn from(e: SolveError) -> Self {
        Self::Solve(e)
    }
}

impl From<AnimationError> for ProceduralError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl std::fmt::Display for ProceduralError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ProceduralError {}

/// Stepping gait: feet stay planted in the world until they lag too far
/// behind their target, then swing along an arc to a point ahead of it. Only
/// one group swings at a time, and a group may only lift off once every
/// other group is planted, so a body always keeps support.
#[derive(Clone, Debug, PartialEq)]
pub struct Gait {
    legs: Vec<GaitLeg>,
    settings: GaitSettings,
    feet: Vec<Foot>,
    /// Group allowed to swing next.
    turn: u8,
    groups: u8,
    steps: u64,
}

/// Ground probe: height under a world-space point, or `None` for no ground.
pub type GroundProbe<'a> = &'a dyn Fn(Vec3) -> Option<f32>;

impl Gait {
    /// Plants every foot at its rest point under the body placed at `body`.
    pub fn new(
        legs: Vec<GaitLeg>,
        settings: GaitSettings,
        body: Transform,
        ground: GroundProbe<'_>,
    ) -> Result<Self, ProceduralError> {
        let ok = |v: f32| v.is_finite() && v > 0.;
        if legs.is_empty()
            || !ok(settings.step_threshold)
            || !ok(settings.step_duration)
            || !(settings.step_height.is_finite() && settings.step_height >= 0.)
            || !(settings.lead.is_finite() && settings.lead >= 0.)
            || legs
                .iter()
                .any(|l| !l.rest.is_finite() || l.chain.is_empty())
        {
            return Err(ProceduralError::InvalidSettings);
        }
        let groups = legs.iter().map(|l| l.group).max().unwrap_or(0) + 1;
        let feet = legs
            .iter()
            .map(|l| Foot {
                planted: on_ground(body.transform_point(l.rest), ground),
                swing: None,
            })
            .collect();
        Ok(Self {
            legs,
            settings,
            feet,
            turn: 0,
            groups,
            steps: 0,
        })
    }

    pub fn legs(&self) -> &[GaitLeg] {
        &self.legs
    }

    /// Steps started since creation.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Whether each foot is planted.
    pub fn planted(&self) -> Vec<bool> {
        self.feet.iter().map(|f| f.swing.is_none()).collect()
    }

    /// Advances by `dt` for a body at `body` moving at `velocity` (world).
    /// Returns the world foot targets, one per leg.
    pub fn update(
        &mut self,
        dt: f32,
        body: Transform,
        velocity: Vec3,
        ground: GroundProbe<'_>,
    ) -> Result<Vec<Vec3>, ProceduralError> {
        if !(dt.is_finite() && dt >= 0.) || !velocity.is_finite() {
            return Err(ProceduralError::InvalidSettings);
        }
        let s = self.settings;
        // Advance swings.
        for foot in &mut self.feet {
            if let Some(mut swing) = foot.swing {
                swing.elapsed += dt;
                if swing.elapsed >= s.step_duration {
                    foot.planted = swing.to;
                    foot.swing = None;
                } else {
                    foot.swing = Some(swing);
                }
            }
        }
        // Start the group whose turn it is when everyone is planted.
        if self.feet.iter().all(|f| f.swing.is_none()) {
            for offset in 0..self.groups {
                let group = (self.turn + offset) % self.groups;
                let mut started = false;
                for (leg, foot) in self.legs.iter().zip(&mut self.feet) {
                    if leg.group != group {
                        continue;
                    }
                    let target = body.transform_point(leg.rest);
                    let lag = Vec3::new(foot.planted.x - target.x, 0., foot.planted.z - target.z);
                    if lag.length() > s.step_threshold {
                        started = true;
                    }
                }
                if started {
                    for (leg, foot) in self.legs.iter().zip(&mut self.feet) {
                        if leg.group != group {
                            continue;
                        }
                        let ahead =
                            body.transform_point(leg.rest) + velocity * (s.step_duration + s.lead);
                        foot.swing = Some(Swing {
                            from: foot.planted,
                            to: on_ground(ahead, ground),
                            elapsed: 0.,
                        });
                        self.steps += 1;
                    }
                    self.turn = (group + 1) % self.groups;
                    break;
                }
            }
        }
        Ok(self
            .feet
            .iter()
            .map(|f| match f.swing {
                None => f.planted,
                Some(sw) => {
                    let t = (sw.elapsed / s.step_duration).clamp(0., 1.);
                    let smooth = t * t * (3. - 2. * t);
                    sw.from.lerp(sw.to, smooth) + Vec3::Y * (s.step_height * 4. * t * (1. - t))
                }
            })
            .collect())
    }

    /// Solves every leg toward its world target for a body at `body`.
    /// Returns the largest remaining foot error.
    pub fn apply(
        &self,
        rig: &Rig,
        pose: &mut LocalPose,
        body: Transform,
        targets: &[Vec3],
        options: CcdOptions,
    ) -> Result<f32, ProceduralError> {
        if targets.len() != self.legs.len() {
            return Err(ProceduralError::InvalidSettings);
        }
        let inv = body.rotation.inverse();
        let mut worst = 0f32;
        for (leg, target) in self.legs.iter().zip(targets) {
            let local = inv.rotate_vec3(*target - body.translation);
            let s = body.scale;
            let model = Vec3::new(local.x / s.x, local.y / s.y, local.z / s.z);
            let report = solve_chain(rig, pose, &leg.chain, model, options)?;
            worst = worst.max(report.error);
        }
        Ok(worst)
    }
}

fn on_ground(p: Vec3, ground: GroundProbe<'_>) -> Vec3 {
    match ground(p).filter(|h| h.is_finite()) {
        Some(h) => Vec3::new(p.x, h, p.z),
        None => p,
    }
}

/// Settings of [`ChainDynamics`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicsSettings {
    /// Pull toward the animated shape, per second (0 = free, large = stiff).
    pub stiffness: f32,
    /// Fraction of velocity kept per second, in `[0, 1]`.
    pub damping: f32,
    /// World gravity applied to the chain points.
    pub gravity: Vec3,
}

impl Default for DynamicsSettings {
    fn default() -> Self {
        Self {
            stiffness: 30.,
            damping: 0.05,
            gravity: Vec3::new(0., -2., 0.),
        }
    }
}

/// Secondary motion of a chain (tail, tentacle, antenna, ear): chain points
/// follow their animated positions through damped springs with inertia, keep
/// their bone lengths and are written back as joint rotations within limits.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainDynamics {
    chain: Vec<JointId>,
    settings: DynamicsSettings,
    points: Vec<Vec3>,
    previous: Vec<Vec3>,
}

impl ChainDynamics {
    /// Starts at rest on the chain's current world positions.
    pub fn new(
        rig: &Rig,
        pose: &LocalPose,
        chain: Vec<JointId>,
        body: Transform,
        settings: DynamicsSettings,
    ) -> Result<Self, ProceduralError> {
        if chain.len() < 2
            || !(settings.stiffness.is_finite() && settings.stiffness >= 0.)
            || !(0.0..=1.0).contains(&settings.damping)
            || !settings.gravity.is_finite()
        {
            return Err(ProceduralError::InvalidSettings);
        }
        let points = world_points(rig, pose, &chain, body)?;
        Ok(Self {
            chain,
            settings,
            previous: points.clone(),
            points,
        })
    }

    /// World positions of the simulated points.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Advances by `dt` with the body at `body` and the animated `pose`,
    /// then bends the chain of `pose` toward the simulated points.
    pub fn step(
        &mut self,
        rig: &Rig,
        pose: &mut LocalPose,
        body: Transform,
        dt: f32,
    ) -> Result<(), ProceduralError> {
        if !(dt.is_finite() && dt >= 0.) {
            return Err(ProceduralError::InvalidSettings);
        }
        let animated = world_points(rig, pose, &self.chain, body)?;
        let lengths: Vec<f32> = animated
            .windows(2)
            .map(|w| (w[1] - w[0]).length())
            .collect();
        let keep = self.settings.damping.powf(dt);
        let pull = 1. - (-self.settings.stiffness * dt).exp();
        self.points[0] = animated[0];
        self.previous[0] = animated[0];
        let gravity = self.settings.gravity * (dt * dt);
        for ((point, previous), target) in self
            .points
            .iter_mut()
            .zip(self.previous.iter_mut())
            .zip(&animated)
            .skip(1)
        {
            let p = *point;
            let next = (p + (p - *previous) * keep + gravity).lerp(*target, pull);
            *previous = p;
            *point = next;
        }
        // Restore bone lengths from the root outward.
        for i in 1..self.points.len() {
            let d = self.points[i] - self.points[i - 1];
            let l = d.length();
            self.points[i] = if l > 1e-9 {
                self.points[i - 1] + d * (lengths[i - 1] / l)
            } else {
                animated[i] - animated[i - 1] + self.points[i - 1]
            };
        }
        let inv = body.rotation.inverse();
        let s = body.scale;
        let model: Vec<Vec3> = self
            .points
            .iter()
            .map(|p| {
                let l = inv.rotate_vec3(*p - body.translation);
                Vec3::new(l.x / s.x, l.y / s.y, l.z / s.z)
            })
            .collect();
        orient_chain_to_points(rig, pose, &self.chain, &model, true)?;
        // Keep the simulation on what the limits allowed.
        self.points = world_points(rig, pose, &self.chain, body)?;
        Ok(())
    }
}

fn world_points(
    rig: &Rig,
    pose: &LocalPose,
    chain: &[JointId],
    body: Transform,
) -> Result<Vec<Vec3>, AnimationError> {
    chain
        .iter()
        .map(|j| {
            model_transform(rig.skeleton(), pose, *j).map(|m| body.transform_point(m.translation))
        })
        .collect()
}

/// Travelling wave along a chain (snake, eel, tentacle). Each joint turns
/// around `axis` (in its bind frame) by
/// `amplitude · sin(2π (phase − i / wavelength))`, where `i` counts joints from
/// the chain root and `phase` usually grows with time. Joints are clamped to
/// their limits. Returns the largest angle applied.
pub fn travelling_wave(
    rig: &Rig,
    pose: &mut LocalPose,
    chain: &[JointId],
    axis: Vec3,
    amplitude: f32,
    wavelength: f32,
    phase: f32,
) -> Result<f32, ProceduralError> {
    if !axis.is_finite()
        || axis.length_squared() < 1e-12
        || !amplitude.is_finite()
        || !(wavelength.is_finite() && wavelength > 0.)
        || !phase.is_finite()
    {
        return Err(ProceduralError::InvalidSettings);
    }
    pose.validate_for_skeleton(rig.skeleton())?;
    let axis = axis.normalized();
    let mut largest = 0f32;
    for (i, joint) in chain.iter().enumerate() {
        let bind = rig
            .skeleton()
            .joints()
            .get(joint.0)
            .ok_or(AnimationError::JointOutOfRange {
                joint: joint.0,
                skeleton_len: rig.len(),
            })?
            .bind_pose
            .rotation;
        let angle = amplitude * (std::f32::consts::TAU * (phase - i as f32 / wavelength)).sin();
        let mut q = (bind * Quat::from_axis_angle(axis, angle)).normalized();
        if let Some(limit) = rig.limit(*joint) {
            q = limit.clamp(bind, q);
        }
        largest = largest.max(angle_between(bind, q));
        pose.transforms[joint.0].rotation = q;
    }
    Ok(largest)
}
