//! Saving and restoring the moving state of a world as bytes.
//!
//! A state holds everything a step changes: poses, velocities, pending forces, sleep timers,
//! warm-start impulses, touching pairs, constraint impulses and motors. It does not hold
//! what the game builds: shapes, masses, materials, layers and world settings. Restoring
//! therefore needs a world built the same way, and is refused otherwise.

use super::super::RigidError;
use super::super::body::{BodyId, MotionType};
use super::super::joint::{ConstraintKind, Motor, MotorMode, Spring};
use super::{CachedPoint, PairKey, RigidWorld, StepStats};
use extrem_math::{Quat, Vec3};
use std::collections::BTreeMap;

const MAGIC: &[u8; 4] = b"XRWS";
const VERSION: u32 = 1;

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    fn vec3(&mut self, v: Vec3) {
        for x in [v.x, v.y, v.z] {
            self.f32(x);
        }
    }
    fn body_id(&mut self, id: BodyId) {
        self.u32(id.index);
        self.u32(id.generation);
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], RigidError> {
        let (head, tail) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(RigidError::InvalidState)?;
        self.0 = tail;
        Ok(*head)
    }
    fn u32(&mut self) -> Result<u32, RigidError> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64, RigidError> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    fn f32(&mut self) -> Result<f32, RigidError> {
        let v = f32::from_bits(self.u32()?);
        v.is_finite().then_some(v).ok_or(RigidError::InvalidState)
    }
    fn vec3(&mut self) -> Result<Vec3, RigidError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    fn bool(&mut self) -> Result<bool, RigidError> {
        match self.take::<1>()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(RigidError::InvalidState),
        }
    }
    fn expect_u32(&mut self, expected: u32) -> Result<(), RigidError> {
        self.expect(|r| r.u32(), expected)
    }
    fn expect<T: PartialEq>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, RigidError>,
        expected: T,
    ) -> Result<(), RigidError> {
        if read(self)? == expected {
            Ok(())
        } else {
            Err(RigidError::InvalidState)
        }
    }
    /// Handle to a slot of a world with `slots` slots. The body may have been removed.
    fn body_id(&mut self, slots: usize) -> Result<BodyId, RigidError> {
        let id = BodyId {
            index: self.u32()?,
            generation: self.u32()?,
        };
        if (id.index as usize) < slots {
            Ok(id)
        } else {
            Err(RigidError::InvalidState)
        }
    }
}

fn motion_tag(motion: MotionType) -> u8 {
    match motion {
        MotionType::Static => 0,
        MotionType::Kinematic => 1,
        MotionType::Dynamic => 2,
    }
}

fn kind_tag(kind: &ConstraintKind) -> u8 {
    match kind {
        ConstraintKind::Fixed { .. } => 0,
        ConstraintKind::Point { .. } => 1,
        ConstraintKind::Distance { .. } => 2,
        ConstraintKind::Hinge { .. } => 3,
        ConstraintKind::Slider { .. } => 4,
        ConstraintKind::Cone { .. } => 5,
        ConstraintKind::SwingTwist { .. } => 6,
    }
}

fn motor_of(kind: &mut ConstraintKind) -> Option<&mut Motor> {
    match kind {
        ConstraintKind::Hinge { motor, .. } | ConstraintKind::Slider { motor, .. } => Some(motor),
        _ => None,
    }
}

fn write_motor(w: &mut Writer, motor: &Motor) {
    let (tag, target) = match motor.mode {
        MotorMode::Off => (0, 0.0),
        MotorMode::Velocity(v) => (1, v),
        MotorMode::Position(v) => (2, v),
    };
    w.u8(tag);
    w.f32(target);
    // An unlimited motor is infinite: the bits are stored as they are.
    w.f32(motor.max_force);
    w.f32(motor.spring.frequency);
    w.f32(motor.spring.damping);
}

fn read_motor(r: &mut Reader<'_>) -> Result<Motor, RigidError> {
    let [tag] = r.take::<1>()?;
    let target = r.f32()?;
    let motor = Motor {
        mode: match tag {
            0 => MotorMode::Off,
            1 => MotorMode::Velocity(target),
            2 => MotorMode::Position(target),
            _ => return Err(RigidError::InvalidState),
        },
        max_force: f32::from_bits(r.u32()?),
        spring: Spring::new(r.f32()?, r.f32()?),
    };
    if motor.is_valid() {
        Ok(motor)
    } else {
        Err(RigidError::InvalidState)
    }
}

impl RigidWorld {
    /// Serializes the moving state. Two worlds built and stepped identically produce the same
    /// bytes, so the result also serves to compare replays.
    ///
    /// Shapes, masses, materials, layers and settings are not part of the state.
    pub fn save_state(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.0.extend_from_slice(MAGIC);
        w.u32(VERSION);
        w.u32(self.slots.len() as u32);
        for slot in &self.slots {
            w.u32(slot.generation);
            w.u8(u8::from(slot.body.is_some()));
            let Some(b) = &slot.body else { continue };
            w.u8(motion_tag(b.motion_type));
            w.f32(b.inv_mass);
            w.vec3(b.position);
            for x in [b.rotation.x, b.rotation.y, b.rotation.z, b.rotation.w] {
                w.f32(x);
            }
            for v in [b.linear_velocity, b.angular_velocity, b.force, b.torque] {
                w.vec3(v);
            }
            w.u8(u8::from(b.sleeping));
            w.f32(b.sleep_timer);
        }
        w.u32(self.free.len() as u32);
        for &index in &self.free {
            w.u32(index);
        }
        w.u32(self.joints.len() as u32);
        for slot in &self.joints {
            w.u32(slot.generation);
            w.u8(u8::from(slot.constraint.is_some()));
            let Some(c) = &slot.constraint else { continue };
            let mut kind = c.settings.kind;
            w.u8(kind_tag(&kind));
            if let Some(motor) = motor_of(&mut kind) {
                write_motor(&mut w, motor);
            }
            for impulse in c.impulses {
                w.f32(impulse);
            }
            w.u8(u8::from(c.enabled));
            w.u8(u8::from(c.broken));
        }
        w.u32(self.free_joints.len() as u32);
        for &index in &self.free_joints {
            w.u32(index);
        }
        w.u32(self.cache.len() as u32);
        for (&(a, b, sub), points) in &self.cache {
            w.body_id(a);
            w.body_id(b);
            w.u64(sub);
            w.u32(points.len() as u32);
            for p in points {
                w.vec3(p.local_a);
                w.f32(p.normal_impulse);
                w.f32(p.tangent_impulse[0]);
                w.f32(p.tangent_impulse[1]);
            }
        }
        w.u32(self.touching.len() as u32);
        for (&(a, b), &sensor) in &self.touching {
            w.body_id(a);
            w.body_id(b);
            w.u8(u8::from(sensor));
        }
        let sum = checksum(&w.0);
        w.u64(sum);
        w.0
    }

    /// Restores a state saved by [`Self::save_state`]. The following steps are bit-identical
    /// to those that followed the save.
    ///
    /// The world must hold the same bodies and constraints as when the state was saved, or be
    /// rebuilt by the same calls. On error the world is left untouched. Contacts, events and
    /// statistics describe the last step only and are cleared.
    pub fn restore_state(&mut self, state: &[u8]) -> Result<(), RigidError> {
        let (content, sum) = state
            .split_last_chunk::<8>()
            .ok_or(RigidError::InvalidState)?;
        if checksum(content) != u64::from_le_bytes(*sum) {
            return Err(RigidError::InvalidState);
        }
        let mut r = Reader(content);
        if r.take::<4>()? != *MAGIC {
            return Err(RigidError::InvalidState);
        }
        r.expect_u32(VERSION)?;

        let count = self.slots.len();
        r.expect_u32(count as u32)?;
        let mut slots = self.slots.clone();
        for slot in &mut slots {
            r.expect_u32(slot.generation)?;
            r.expect(Reader::bool, slot.body.is_some())?;
            let Some(b) = slot.body.as_mut() else {
                continue;
            };
            if r.take::<1>()? != [motion_tag(b.motion_type)] {
                return Err(RigidError::InvalidState);
            }
            r.expect_u32(b.inv_mass.to_bits())?;
            b.position = r.vec3()?;
            b.rotation = Quat::new(r.f32()?, r.f32()?, r.f32()?, r.f32()?);
            if !b.rotation.is_normalized(1.0e-3) {
                return Err(RigidError::InvalidState);
            }
            b.linear_velocity = r.vec3()?;
            b.angular_velocity = r.vec3()?;
            b.force = r.vec3()?;
            b.torque = r.vec3()?;
            b.sleeping = r.bool()?;
            b.sleep_timer = r.f32()?;
        }
        r.expect_u32(self.free.len() as u32)?;
        for &index in &self.free {
            r.expect_u32(index)?;
        }

        r.expect_u32(self.joints.len() as u32)?;
        let mut joints = self.joints.clone();
        for slot in &mut joints {
            r.expect_u32(slot.generation)?;
            r.expect(Reader::bool, slot.constraint.is_some())?;
            let Some(c) = slot.constraint.as_mut() else {
                continue;
            };
            if r.take::<1>()? != [kind_tag(&c.settings.kind)] {
                return Err(RigidError::InvalidState);
            }
            if let Some(motor) = motor_of(&mut c.settings.kind) {
                *motor = read_motor(&mut r)?;
            }
            for impulse in &mut c.impulses {
                *impulse = r.f32()?;
            }
            c.enabled = r.bool()?;
            c.broken = r.bool()?;
        }
        r.expect_u32(self.free_joints.len() as u32)?;
        for &index in &self.free_joints {
            r.expect_u32(index)?;
        }

        let mut cache: BTreeMap<PairKey, Vec<CachedPoint>> = BTreeMap::new();
        for _ in 0..r.u32()? {
            let key = (r.body_id(count)?, r.body_id(count)?, r.u64()?);
            let mut points = Vec::new();
            for _ in 0..r.u32()? {
                points.push(CachedPoint {
                    local_a: r.vec3()?,
                    normal_impulse: r.f32()?,
                    tangent_impulse: [r.f32()?, r.f32()?],
                });
            }
            cache.insert(key, points);
        }
        let mut touching = BTreeMap::new();
        for _ in 0..r.u32()? {
            let key = (r.body_id(count)?, r.body_id(count)?);
            touching.insert(key, r.bool()?);
        }
        if !r.0.is_empty() {
            return Err(RigidError::InvalidState);
        }

        self.slots = slots;
        self.joints = joints;
        self.cache = cache;
        self.touching = touching;
        self.contacts.clear();
        self.events.clear();
        self.stats = StepStats::default();
        Ok(())
    }
}
