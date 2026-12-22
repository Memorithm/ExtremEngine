//! Soft bodies: particles joined by compliant constraints.
//!
//! A [`SoftBody`] is a triangle mesh whose vertices are particles. Edges resist
//! stretching, pairs of vertices across shared edges resist bending, and a closed mesh
//! can keep its volume under a pressure factor. Constraints are solved by compliant
//! position projection over several substeps per frame. Particles collide as small
//! spheres with the bodies of a [`RigidWorld`] and push dynamic bodies back. Call
//! [`SoftBody::step`] once per frame, next to [`RigidWorld::step`].

use std::collections::BTreeMap;

use extrem_math::Vec3;

use super::{BodyId, MotionType, RigidError, RigidWorld, Shape};

/// Material and solver settings of a [`SoftBody`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftBodySettings {
    /// Inverse stiffness of edges (m/N); `0` is inextensible.
    pub edge_compliance: f32,
    /// Inverse stiffness against bending; larger is floppier.
    pub bend_compliance: f32,
    /// Target volume as a multiple of the rest volume, for closed meshes; `None` leaves
    /// the volume free.
    pub pressure: Option<f32>,
    pub volume_compliance: f32,
    /// Fraction of velocity lost per second.
    pub damping: f32,
    /// Friction against rigid bodies.
    pub friction: f32,
    /// Collision radius of each particle.
    pub particle_radius: f32,
    pub substeps: u32,
    /// Constraint passes per substep.
    pub iterations: u32,
    pub gravity_scale: f32,
    /// Layers of the rigid bodies the particles collide with.
    pub layer_mask: u32,
}

impl Default for SoftBodySettings {
    fn default() -> Self {
        Self {
            edge_compliance: 0.0,
            bend_compliance: 1.0e-3,
            pressure: None,
            volume_compliance: 0.0,
            damping: 0.1,
            friction: 0.5,
            particle_radius: 0.03,
            substeps: 8,
            iterations: 2,
            gravity_scale: 1.0,
            layer_mask: u32::MAX,
        }
    }
}

impl SoftBodySettings {
    fn validate(&self) -> Result<(), RigidError> {
        let values = [
            self.edge_compliance,
            self.bend_compliance,
            self.volume_compliance,
            self.damping,
            self.friction,
            self.particle_radius,
        ];
        if values.iter().any(|v| !v.is_finite() || *v < 0.0)
            || self.particle_radius <= 0.0
            || self.substeps == 0
            || self.substeps > 64
            || self.iterations == 0
            || self.iterations > 64
            || !self.gravity_scale.is_finite()
            || self.pressure.is_some_and(|p| !p.is_finite() || p <= 0.0)
        {
            return Err(RigidError::InvalidSettings);
        }
        Ok(())
    }
}

/// Whether every edge is shared by exactly two triangles that run it in opposite
/// directions: a closed, consistently wound surface.
fn is_closed(triangles: &[[u32; 3]]) -> bool {
    let mut directed: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for t in triangles {
        for k in 0..3 {
            *directed.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    directed
        .iter()
        .all(|(&(a, b), &count)| count == 1 && directed.get(&(b, a)) == Some(&1))
}

#[derive(Clone, Copy, Debug)]
struct Link {
    a: usize,
    b: usize,
    rest: f32,
}

/// A deformable triangle mesh simulated as particles.
#[derive(Clone, Debug)]
pub struct SoftBody {
    settings: SoftBodySettings,
    positions: Vec<Vec3>,
    previous: Vec<Vec3>,
    velocities: Vec<Vec3>,
    inv_mass: Vec<f32>,
    particle_mass: f32,
    triangles: Vec<[u32; 3]>,
    edges: Vec<Link>,
    bends: Vec<Link>,
    rest_volume: f32,
    contacts: Vec<Option<BodyId>>,
}

impl SoftBody {
    /// Builds a soft body from a triangle mesh whose vertices share `mass` equally.
    pub fn from_mesh(
        positions: &[Vec3],
        triangles: &[[u32; 3]],
        mass: f32,
        settings: SoftBodySettings,
    ) -> Result<Self, RigidError> {
        settings.validate()?;
        let n = positions.len();
        if n < 3
            || triangles.is_empty()
            || !mass.is_finite()
            || mass <= 0.0
            || positions.iter().any(|p| !p.is_finite())
            || triangles.iter().any(|t| {
                t.iter().any(|&i| i as usize >= n) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2]
            })
        {
            return Err(RigidError::InvalidShape);
        }
        // Edge -> vertices opposite to it in the triangles that share it.
        let mut opposite: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for t in triangles {
            for k in 0..3 {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                opposite.entry((a.min(b), a.max(b))).or_default().push(c);
            }
        }
        let link = |a: u32, b: u32| Link {
            a: a as usize,
            b: b as usize,
            rest: (positions[a as usize] - positions[b as usize]).length(),
        };
        let mut edges = Vec::with_capacity(opposite.len());
        let mut bends = Vec::new();
        for (&(a, b), others) in &opposite {
            edges.push(link(a, b));
            if let [c, d] = others[..] {
                if c != d {
                    bends.push(link(c, d));
                }
            }
        }
        let mut body = Self {
            settings,
            positions: positions.to_vec(),
            previous: positions.to_vec(),
            velocities: vec![Vec3::ZERO; n],
            inv_mass: vec![n as f32 / mass; n],
            particle_mass: mass / n as f32,
            triangles: triangles.to_vec(),
            edges,
            bends,
            rest_volume: 0.0,
            contacts: vec![None; n],
        };
        body.rest_volume = body.volume();
        if settings.pressure.is_some() && (!is_closed(triangles) || body.rest_volume <= 1.0e-9) {
            return Err(RigidError::InvalidShape);
        }
        Ok(body)
    }

    /// Rectangular cloth of `columns` × `rows` vertices in the XZ plane, starting at
    /// `origin` and spanning `width` along X and `depth` along Z.
    pub fn cloth(
        origin: Vec3,
        width: f32,
        depth: f32,
        columns: usize,
        rows: usize,
        mass: f32,
        settings: SoftBodySettings,
    ) -> Result<Self, RigidError> {
        if columns < 2 || rows < 2 || columns * rows > 65_536 || !(width > 0.0 && depth > 0.0) {
            return Err(RigidError::InvalidShape);
        }
        let mut positions = Vec::with_capacity(columns * rows);
        for z in 0..rows {
            for x in 0..columns {
                positions.push(
                    origin
                        + Vec3::new(
                            width * x as f32 / (columns - 1) as f32,
                            0.0,
                            depth * z as f32 / (rows - 1) as f32,
                        ),
                );
            }
        }
        let mut triangles = Vec::with_capacity((columns - 1) * (rows - 1) * 2);
        for z in 0..rows - 1 {
            for x in 0..columns - 1 {
                let i = (z * columns + x) as u32;
                let c = columns as u32;
                triangles.push([i, i + c, i + 1]);
                triangles.push([i + 1, i + c, i + c + 1]);
            }
        }
        Self::from_mesh(&positions, &triangles, mass, settings)
    }

    /// Closed sphere made by subdividing an icosahedron `subdivisions` times (0..=4).
    pub fn sphere(
        center: Vec3,
        radius: f32,
        subdivisions: u32,
        mass: f32,
        settings: SoftBodySettings,
    ) -> Result<Self, RigidError> {
        if !radius.is_finite() || radius <= 0.0 || subdivisions > 4 || !center.is_finite() {
            return Err(RigidError::InvalidShape);
        }
        let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
        let mut verts: Vec<Vec3> = [
            (-1.0, t, 0.0),
            (1.0, t, 0.0),
            (-1.0, -t, 0.0),
            (1.0, -t, 0.0),
            (0.0, -1.0, t),
            (0.0, 1.0, t),
            (0.0, -1.0, -t),
            (0.0, 1.0, -t),
            (t, 0.0, -1.0),
            (t, 0.0, 1.0),
            (-t, 0.0, -1.0),
            (-t, 0.0, 1.0),
        ]
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalized())
        .collect();
        let mut faces: Vec<[u32; 3]> = vec![
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ];
        for _ in 0..subdivisions {
            let mut middle: BTreeMap<(u32, u32), u32> = BTreeMap::new();
            let mut mid = |a: u32, b: u32, verts: &mut Vec<Vec3>| {
                *middle.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    verts.push(((verts[a as usize] + verts[b as usize]) * 0.5).normalized());
                    (verts.len() - 1) as u32
                })
            };
            let mut next = Vec::with_capacity(faces.len() * 4);
            for [a, b, c] in faces {
                let ab = mid(a, b, &mut verts);
                let bc = mid(b, c, &mut verts);
                let ca = mid(c, a, &mut verts);
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            faces = next;
        }
        let positions: Vec<Vec3> = verts.iter().map(|&v| center + v * radius).collect();
        Self::from_mesh(&positions, &faces, mass, settings)
    }

    pub fn settings(&self) -> &SoftBodySettings {
        &self.settings
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    pub fn velocities(&self) -> &[Vec3] {
        &self.velocities
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Rigid body each particle touched during the last step.
    pub fn contacts(&self) -> &[Option<BodyId>] {
        &self.contacts
    }

    pub fn particle_count(&self) -> usize {
        self.positions.len()
    }

    /// Enclosed volume (meaningful for closed, outward-wound meshes). Measured from the
    /// first particle so that it stays exact far from the world origin.
    pub fn volume(&self) -> f32 {
        let origin = self.positions[0];
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize] - origin);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    pub fn rest_volume(&self) -> f32 {
        self.rest_volume
    }

    /// Centre of the particles.
    pub fn center(&self) -> Vec3 {
        let sum = self.positions.iter().fold(Vec3::ZERO, |acc, &p| acc + p);
        sum / self.positions.len() as f32
    }

    /// Holds a particle in place (or releases it). A pinned particle can still be moved
    /// with [`Self::set_particle_position`].
    pub fn set_pinned(&mut self, index: usize, pinned: bool) -> Result<(), RigidError> {
        let slot = self
            .inv_mass
            .get_mut(index)
            .ok_or(RigidError::InvalidSettings)?;
        *slot = if pinned {
            0.0
        } else {
            1.0 / self.particle_mass
        };
        if pinned {
            self.velocities[index] = Vec3::ZERO;
        }
        Ok(())
    }

    pub fn is_pinned(&self, index: usize) -> bool {
        self.inv_mass.get(index).is_some_and(|&w| w == 0.0)
    }

    pub fn set_particle_position(
        &mut self,
        index: usize,
        position: Vec3,
    ) -> Result<(), RigidError> {
        if !position.is_finite() || index >= self.positions.len() {
            return Err(RigidError::InvalidTransform);
        }
        self.positions[index] = position;
        self.previous[index] = position;
        Ok(())
    }

    /// Adds `velocity` to every free particle.
    pub fn add_velocity(&mut self, velocity: Vec3) -> Result<(), RigidError> {
        if !velocity.is_finite() {
            return Err(RigidError::InvalidTransform);
        }
        for (v, &w) in self.velocities.iter_mut().zip(&self.inv_mass) {
            if w > 0.0 {
                *v += velocity;
            }
        }
        Ok(())
    }

    /// Advances the soft body by `dt`, colliding with `world` and pushing its dynamic
    /// bodies.
    pub fn step(&mut self, world: &mut RigidWorld, dt: f32) -> Result<(), RigidError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(RigidError::InvalidTimeStep);
        }
        let substeps = self.settings.substeps;
        let h = dt / substeps as f32;
        let gravity = world.settings().gravity * self.settings.gravity_scale;
        let probe = Shape::sphere(self.settings.particle_radius)?;
        let mask = self.settings.layer_mask;
        self.contacts.iter_mut().for_each(|c| *c = None);
        let mut pushes: Vec<(BodyId, Vec3, Vec3)> = Vec::new();
        let keep = (1.0 - self.settings.damping * h).max(0.0);
        for _ in 0..substeps {
            for i in 0..self.positions.len() {
                self.previous[i] = self.positions[i];
                if self.inv_mass[i] > 0.0 {
                    self.velocities[i] = (self.velocities[i] + gravity * h) * keep;
                    self.positions[i] += self.velocities[i] * h;
                }
            }
            let edge_alpha = self.settings.edge_compliance / (h * h);
            let bend_alpha = self.settings.bend_compliance / (h * h);
            for _ in 0..self.settings.iterations {
                for k in 0..self.edges.len() {
                    let link = self.edges[k];
                    self.solve_link(link, edge_alpha);
                }
                for k in 0..self.bends.len() {
                    let link = self.bends[k];
                    self.solve_link(link, bend_alpha);
                }
                if let Some(pressure) = self.settings.pressure {
                    self.solve_volume(pressure, self.settings.volume_compliance / (h * h));
                }
            }
            self.collide(world, &probe, mask, h, &mut pushes)?;
            for i in 0..self.positions.len() {
                self.velocities[i] = if self.inv_mass[i] > 0.0 {
                    (self.positions[i] - self.previous[i]) / h
                } else {
                    Vec3::ZERO
                };
            }
        }
        for (body, impulse, point) in pushes {
            world.add_impulse_at(body, impulse, point)?;
        }
        Ok(())
    }

    fn solve_link(&mut self, link: Link, alpha: f32) {
        let (wa, wb) = (self.inv_mass[link.a], self.inv_mass[link.b]);
        let total = wa + wb + alpha;
        if total <= 0.0 {
            return;
        }
        let delta = self.positions[link.b] - self.positions[link.a];
        let length = delta.length();
        if length <= 1.0e-9 {
            return;
        }
        let n = delta / length;
        let correction = n * ((length - link.rest) / total);
        self.positions[link.a] += correction * wa;
        self.positions[link.b] -= correction * wb;
    }

    fn solve_volume(&mut self, pressure: f32, alpha: f32) {
        let mut gradients = vec![Vec3::ZERO; self.positions.len()];
        let origin = self.positions[0];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| i as usize);
            let (pa, pb, pc) = (
                self.positions[a] - origin,
                self.positions[b] - origin,
                self.positions[c] - origin,
            );
            gradients[a] += pb.cross(pc) / 6.0;
            gradients[b] += pc.cross(pa) / 6.0;
            gradients[c] += pa.cross(pb) / 6.0;
        }
        let error = self.volume() - pressure * self.rest_volume;
        let denominator: f32 = gradients
            .iter()
            .zip(&self.inv_mass)
            .map(|(g, &w)| w * g.length_squared())
            .sum::<f32>()
            + alpha;
        if denominator <= 1.0e-12 {
            return;
        }
        let lambda = -error / denominator;
        for (i, g) in gradients.iter().enumerate() {
            self.positions[i] += *g * (lambda * self.inv_mass[i]);
        }
    }

    fn collide(
        &mut self,
        world: &RigidWorld,
        probe: &Shape,
        mask: u32,
        h: f32,
        pushes: &mut Vec<(BodyId, Vec3, Vec3)>,
    ) -> Result<(), RigidError> {
        let accept = |body: &super::Body| !body.is_sensor() && body.layer().bit() & mask != 0;
        for i in 0..self.positions.len() {
            if self.inv_mass[i] == 0.0 {
                continue;
            }
            let contacts = world.collide_shape(
                probe,
                self.positions[i],
                extrem_math::Quat::IDENTITY,
                &accept,
            )?;
            for contact in contacts {
                let Some(body) = world.body(contact.body) else {
                    continue;
                };
                let n = contact.normal;
                self.positions[i] += n * contact.depth;
                // Friction: cancel part of the sliding relative to the body's surface.
                let surface = if body.motion_type() == MotionType::Static {
                    Vec3::ZERO
                } else {
                    body.point_velocity(contact.point - body.center_of_mass()) * h
                };
                let moved = self.positions[i] - self.previous[i] - surface;
                let tangent = moved - n * moved.dot(n);
                let slide = tangent.length();
                if slide > 1.0e-9 {
                    let cut = (self.settings.friction * contact.depth / slide).min(1.0);
                    self.positions[i] -= tangent * cut;
                }
                if body.motion_type() == MotionType::Dynamic {
                    let impulse = n * (-contact.depth * self.particle_mass / h);
                    pushes.push((contact.body, impulse, contact.point));
                }
                self.contacts[i] = Some(contact.body);
            }
        }
        Ok(())
    }
}
