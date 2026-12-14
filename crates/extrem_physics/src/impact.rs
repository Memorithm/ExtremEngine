//! Optional descending-body impacts on fixed horizontal receivers.
//!
//! The AABB solver supplies the incoming normal speed. Coefficients here
//! are deliberately bounded, artistic game parameters, not measured data.
//! Distances use metres and masses use kilograms.
use super::{BodyType, ColliderPose, Entity, RigidBody, Vec3, World};

/// Attach this to participating dynamic objects and fixed platforms.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Material {
    Wood,
    Steel,
    Glass,
    Masonry,
    Soil,
}

impl Material {
    /// Effective density relative to water. A floating prop represents
    /// a hollow object, even if its visible surface is metallic.
    pub fn density(self, floating: bool) -> f32 {
        if floating {
            return 0.36;
        }
        match self {
            Self::Steel => 7.8,
            Self::Glass => 2.5,
            Self::Masonry => 2.4,
            Self::Soil => 1.6,
            Self::Wood => 1.15,
        }
    }

    fn restitution(self) -> f32 {
        match self {
            Self::Steel => 0.54,
            Self::Glass => 0.22,
            Self::Masonry => 0.32,
            Self::Soil => 0.025,
            Self::Wood => 0.29,
        }
    }

    fn hardness(self) -> f32 {
        match self {
            Self::Steel => 1.,
            Self::Glass => 0.68,
            Self::Masonry => 0.76,
            Self::Soil => 0.13,
            Self::Wood => 0.4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strike {
    pub material: Material,
    pub half: Vec3,
    pub mass: f32,
    pub normal_speed: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Response {
    /// Outgoing vertical speed on a solid, or initial wave speed on water.
    pub speed: f32,
    /// Relative visual intensity in `[0, 1]`.
    pub strength: f32,
    /// Physical radius of the affected patch.
    pub radius: f32,
}

impl Strike {
    fn energy(self) -> Option<f32> {
        if !self.half.is_finite()
            || self.half.x <= 0.
            || self.half.y <= 0.
            || self.half.z <= 0.
            || !self.mass.is_finite()
            || self.mass <= 0.
            || self.normal_speed <= 0.
        {
            return None;
        }
        let energy = 0.5 * self.mass * self.normal_speed * self.normal_speed;
        energy.is_finite().then_some(energy)
    }
    /// Combine the response of both surfaces. A wet patch damps the
    /// rebound. Suppress micro-bounces to let the support solver settle.
    pub fn solid(self, receiver: Material, film_mm: f32) -> Option<Response> {
        let energy = self.energy()?;
        if !(0.0..=1.0).contains(&film_mm) {
            return None;
        }
        let restitution =
            (self.material.restitution() * receiver.restitution()).sqrt() * (1. - 0.42 * film_mm);
        let outgoing = self.normal_speed * restitution;
        let lost = energy * (1. - restitution * restitution);
        let damage = lost * self.material.hardness() / (48. + receiver.hardness() * 240.);
        let strength = damage / (1. + damage);
        let radius =
            (self.half.x.max(self.half.z) * (1.55 + strength) + 0.08 * strength).clamp(0.055, 2.4);
        Some(Response {
            speed: if outgoing >= 0.65 { outgoing } else { 0. },
            strength,
            radius,
        })
    }
    /// Approximate surface coupling using the mass of water displaced by
    /// the lower part of the footprint. Denser bodies transfer a larger
    /// share of their normal momentum to this patch.
    pub fn water(self) -> Option<Response> {
        self.energy()?;
        let displaced = 4000. * self.half.x * self.half.z * self.half.y.min(0.2);
        let transfer = self.mass / (self.mass + displaced);
        let coupling = (0.6 + 0.4 * self.material.hardness()) * transfer;
        let speed = (self.normal_speed * coupling * 0.52).min(2.);
        let width = (self.half.x * self.half.z).sqrt();
        let strength = (speed * 0.46 * (0.6 + width * 1.6)).min(1.);
        Some(Response {
            speed,
            strength,
            radius: (width * 1.18 + 0.05 * strength).clamp(0.035, 1.25),
        })
    }
}

/// A downward crossing, reported once. An object already resting on a
/// platform does not qualify as an impact on each subsequent step.
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub body: Entity,
    pub center: Vec3,
    pub receiver: Material,
    pub strike: Strike,
}

/// Sweep the lower face to prevent fast drops skipping thin receivers.
/// Only top planes are supported here. Other axes retain AABB resolution.
pub(super) fn sweep(
    world: &World,
    poses: &[ColliderPose],
    body: Entity,
    from: Vec3,
    to: Vec3,
    strike: Strike,
) -> Option<Landing> {
    if strike.normal_speed < 0.7 || from.y <= to.y {
        return None;
    }
    let bottom = from.y - strike.half.y;
    let next = to.y - strike.half.y;
    let mut result = (next <= 0. && bottom > 0.).then_some(Landing {
        body,
        center: Vec3::new(to.x, 0., to.z),
        receiver: Material::Soil,
        strike,
    });
    for pose in poses {
        let top = pose.translation.y + pose.half_extents.y;
        if pose.entity == body
            || top < 0.
            || top >= bottom
            || top < next
            || result.is_some_and(|hit| hit.center.y > top)
            || world
                .get::<RigidBody>(pose.entity)
                .is_some_and(|rb| rb.body_type == BodyType::Dynamic)
        {
            continue;
        }
        let f = (bottom - top) / (from.y - to.y);
        let point = from + (to - from) * f;
        let d = point - pose.translation;
        let half = pose.half_extents;
        if d.x.abs() >= half.x + strike.half.x || d.z.abs() >= half.z + strike.half.z {
            continue;
        }
        let center = Vec3::new(
            pose.translation.x + d.x.clamp(-half.x, half.x),
            top,
            pose.translation.z + d.z.clamp(-half.z, half.z),
        );
        let receiver = world
            .get::<Material>(pose.entity)
            .copied()
            .unwrap_or(Material::Masonry);
        result = Some(Landing {
            body,
            center,
            receiver,
            strike,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxCollider, Time, Transform, Velocity, step_physics_with_landings};
    fn strike() -> Strike {
        Strike {
            material: Material::Steel,
            half: Vec3::ONE * 0.2,
            mass: 70.,
            normal_speed: 6.,
        }
    }
    #[test]
    fn response_is_dissipative_and_depends_on_both_materials_and_wetness() {
        let steel = strike();
        let bounce = steel.solid(Material::Steel, 0.).unwrap();
        assert!(bounce.speed < steel.normal_speed);
        assert!(bounce.speed > steel.solid(Material::Steel, 1.).unwrap().speed);
        assert!(bounce.speed > steel.solid(Material::Soil, 0.).unwrap().speed);
        let wood = Strike {
            material: Material::Wood,
            ..steel
        };
        assert!(bounce.speed > wood.solid(Material::Steel, 0.).unwrap().speed);
        assert!(bounce.strength > wood.solid(Material::Steel, 0.).unwrap().strength);
        assert!(steel.solid(Material::Glass, 1.01).is_none());
        for v in [f32::NAN, f32::INFINITY, 0., -1.] {
            assert!(
                Strike {
                    normal_speed: v,
                    ..steel
                }
                .water()
                .is_none()
            );
            assert!(
                Strike { mass: v, ..steel }
                    .solid(Material::Masonry, 0.)
                    .is_none()
            );
            assert!(
                Strike {
                    half: Vec3::ONE * v,
                    ..steel
                }
                .water()
                .is_none()
            );
        }
    }
    #[test]
    fn wave_depends_on_mass_speed_footprint_and_material() {
        let s = strike();
        let a = s.water().unwrap();
        for other in [
            Strike { mass: 15., ..s },
            Strike {
                normal_speed: 2.,
                ..s
            },
            Strike {
                material: Material::Wood,
                ..s
            },
        ] {
            assert!(other.water().unwrap().speed < a.speed);
        }
        let large = Strike {
            half: Vec3::ONE * 0.4,
            ..s
        }
        .water()
        .unwrap();
        assert!(large.radius > a.radius);
        assert!(a.speed <= 2. && a.strength <= 1.);
    }
    #[test]
    fn downward_sweep_stops_on_highest_thin_plate_without_repeating() {
        let mut world = World::new();
        for (height, material) in [(0.8, Material::Steel), (0.4, Material::Soil)] {
            let platform = world.spawn(Transform::from_translation(Vec3::Y * height));
            world.insert(platform, material).unwrap();
            world
                .insert(
                    platform,
                    BoxCollider {
                        half_extents: Vec3::new(1., 0.008, 1.),
                    },
                )
                .unwrap();
        }
        let body = world.spawn(Transform::from_translation(Vec3::Y));
        world
            .insert(
                body,
                BoxCollider {
                    half_extents: Vec3::ONE * 0.05,
                },
            )
            .unwrap();
        world.insert(body, RigidBody::default()).unwrap();
        world.insert(body, Material::Wood).unwrap();
        world.insert(body, Velocity(Vec3::Y * -30.)).unwrap();
        let time = Time {
            fixed_delta_seconds: 1. / 30.,
            ..Time::default()
        };
        let mut hits = Vec::new();
        step_physics_with_landings(&mut world, time, &mut hits);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].body, body);
        assert_eq!(hits[0].receiver, Material::Steel);
        assert_eq!(hits[0].strike.material, Material::Wood);
        assert!((world.get::<Transform>(body).unwrap().translation.y - 0.858).abs() < 0.00001);
        step_physics_with_landings(&mut world, time, &mut hits);
        assert!(hits.is_empty());
    }
}
