//! One shared tree per scene. Continuous fluted wood, leaf sprays and undergrowth.
//! Vertex colours separate the bark from the green seasonal foliage.
use super::*;
use extrem_engine::MeshVertex;
use std::f32::consts::TAU;

pub const INDEX: usize = 7;
pub const SIZE: Vec3 = Vec3::new(3.1, 3.8, 3.1);

struct Tree {
    seed: u32,
    vertices: Vec<MeshVertex>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}
fn xyz(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}
fn radial(theta: f32) -> Vec3 {
    Vec3::new(theta.cos(), 0., theta.sin())
}
impl Tree {
    fn rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }
    fn vertex(&mut self, p: Vec3, n: Vec3, color: [f32; 3]) {
        self.vertices.push(MeshVertex {
            position: xyz(p),
            color,
        });
        self.normals.push(xyz(n));
    }
    // Carry a radial frame along the centreline. Adjacent spans share
    // their rings, including the longitudinal grooves in the bark.
    fn wood(&mut self, path: &[(Vec3, f32)], sides: u32) {
        let phase = self.rand() * TAU;
        let mut u = Vec3::X;
        let mut start = self.vertices.len() as u32;
        for (i, &(p, r)) in path.iter().enumerate() {
            let prev = path[i.saturating_sub(1)].0;
            let next = path[(i + 1).min(path.len() - 1)].0;
            let axis = if p.y == -0.5 {
                // All sides of the root ring must meet the ground plane.
                Vec3::Y
            } else {
                (next - prev).normalized()
            };
            if u.dot(axis).abs() > 0.98 {
                u = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
            }
            let v = axis.cross(u).normalized();
            u = v.cross(axis);
            let spine = i as f32 / (path.len() - 1) as f32;
            for k in 0..sides {
                let t = TAU * k as f32 / sides as f32;
                let twist = t + spine * 0.68;
                let n = u * twist.cos() + v * twist.sin();
                let groove = (5. * t + phase).sin() * 0.16 + (9. * t + phase + spine).cos() * 0.09;
                let ridge = if sides >= 8 { groove } else { 0. };
                let offset = (u * twist.sin() - v * twist.cos()) * ((5. * t + phase).cos() * 0.6);
                let shade = (0.60 + 1.6 * ridge + 0.22 * self.rand()) * (0.66 + 0.34 * spine);
                let bark = [0.166 * shade, 0.135 * shade, 0.098 * shade];
                self.vertex(p + n * (r * (1. + ridge)), n + offset, bark);
                if i > 0 {
                    let a = start + k;
                    let b = start + (k + 1) % sides;
                    self.indices
                        .extend([a - sides, b - sides, b, a - sides, b, a]);
                }
            }
            start += sides;
        }
        // Keep the sawn end of the main stem closed from above.
        if sides >= 8 {
            let a = start - sides;
            let tip = path[path.len() - 1].0;
            self.vertex(tip, tip - path[path.len() - 2].0, [0.103, 0.07, 0.052]);
            for k in 0..sides {
                self.indices.extend([start, a + k, a + (k + 1) % sides]);
            }
        }
    }

    fn spray(&mut self, p: Vec3, az: f32) {
        let axis = radial(az);
        let side = Vec3::Y.cross(axis);
        let bend =
            p + axis * (0.038 + 0.026 * self.rand()) + Vec3::Y * (0.062 * self.rand() - 0.016);
        let end = bend
            + axis * 0.039
            + side * (self.rand() - 0.5) * 0.043
            + Vec3::Y * (self.rand() * 0.102 - 0.037);
        self.wood(&[(p, 0.0045), (bend, 0.0026), (end, 0.0007)], 3);
        // Opposed leaves, with changing orientation along the twig. The
        // silvery undersides and tips catch more light than the inner buds.
        let exposure = (0.69 + p.y * 0.79 + 0.22 * self.rand()).clamp(0.44, 1.08);
        for i in 0..23 {
            let t = i as f32 / 23.;
            let root = if t < 0.5 {
                p.lerp(bend, t * 2.)
            } else {
                bend.lerp(end, t * 2. - 1.)
            };
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let dir = radial(az + sign * (0.3 + 1.6 * self.rand()));
            let across = Vec3::Y.cross(dir);
            let reach = 0.038 + 0.035 * self.rand();
            let along = (dir + Vec3::Y * (self.rand() * 1.69 - 0.91)) * reach;
            let roll = self.rand() * 1.36 - 0.68;
            let cross = (across + Vec3::Y * roll) * (0.0058 + 0.0044 * self.rand());
            let mid = root + along * 0.43 + Vec3::Y * 0.009;
            let n = along.cross(cross).normalized();
            let shade = exposure * (0.43 + 0.48 * self.rand());
            let c = if roll.abs() > 0.48 {
                [0.25, 0.335, 0.205]
            } else {
                [0.132, 0.225, 0.083]
            };
            let j = self.vertices.len() as u32;
            for (pos, normal, gain) in [
                (root, n - dir * 0.32, 0.49),
                (mid + cross, n + across * 0.48, 0.88),
                (root + along, n + dir * 0.71, 1.23),
                (mid - cross, n - across * 0.48, 1.02),
            ] {
                self.vertex(pos, normal, c.map(|v| v * shade * gain));
            }
            self.indices.extend([j, j + 2, j + 1, j, j + 3, j + 2]);
        }
    }

    fn crown(&mut self) {
        // Root flare, bent waist and the thickened bases of the forks.
        let trunk = [
            (Vec3::new(0., -0.50, 0.), 0.099),
            (Vec3::new(0.003, -0.477, 0.), 0.064),
            (Vec3::new(0.012, -0.453, 0.006), 0.048),
            (Vec3::new(0.026, -0.42, 0.003), 0.036),
            (Vec3::new(0.035, -0.38, -0.006), 0.036),
            (Vec3::new(0.031, -0.346, -0.008), 0.036),
            (Vec3::new(0.018, -0.308, -0.003), 0.032),
            (Vec3::new(0.014, -0.273, 0.008), 0.046),
            (Vec3::new(0.012, -0.241, 0.015), 0.038),
            (Vec3::new(-0.005, -0.216, 0.013), 0.032),
            (Vec3::new(-0.024, -0.184, 0.006), 0.018),
        ];
        self.wood(&trunk, 24);
        let mut shoots = Vec::new();
        for i in 0..7 {
            let az = i as f32 * 2.39996 + 0.22 * self.rand();
            let dir = radial(az);
            let side = Vec3::Y.cross(dir);
            let root = trunk[6 + i * 4 / 7].0;
            let elbow = root + dir * 0.081 + Vec3::Y * (0.028 + 0.068 * self.rand());
            let reach = if i == 6 {
                0.058
            } else {
                0.177 + 0.091 * self.rand()
            };
            let height = if i == 6 {
                0.232
            } else {
                -0.018 + 0.179 * self.rand()
            };
            let tip = dir * reach + Vec3::Y * height;
            let knee = elbow.lerp(tip, 0.42) + side * (self.rand() * 0.094 - 0.047);
            let wrist = knee.lerp(tip, 0.52) + dir * 0.025;
            if i != 2 && i != 6 {
                shoots.push((elbow.lerp(knee, 0.42), az));
            }
            self.wood(
                &[
                    (root, 0.026),
                    (root.lerp(elbow, 0.56) + side * 0.011, 0.022),
                    (elbow, 0.018),
                    (knee, 0.012),
                    (wrist, 0.009),
                    (tip, 0.005),
                ],
                8,
            );
            for k in 0..4 {
                let from = [knee, wrist, wrist, tip][k];
                let aim = az + [0.19, -1.43, 1.36, 2.77][k] + self.rand() * 0.42;
                let y = if k == 0 { -0.057 } else { 0.055 };
                let bud = tip
                    + radial(aim) * (0.056 + 0.059 * self.rand())
                    + Vec3::Y * (y + 0.11 * self.rand());
                let crook = from.lerp(bud, 0.44) + Vec3::Y * 0.024 + side * 0.019;
                self.wood(&[(from, 0.008), (crook, 0.0055), (bud, 0.003)], 5);
                for j in 0..4 {
                    let p = crook.lerp(bud, 0.24 + j as f32 * 0.25);
                    let angle = aim + j as f32 * 2.39996 + self.rand() * 0.46;
                    self.spray(p, angle);
                }
            }
        }
        // Young shoots break the exposed lower outline of the crown.
        for (root, az) in shoots {
            let angle = az + 1.6 * self.rand() - 0.8;
            let knee = root + radial(angle) * 0.064 + Vec3::Y * 0.04;
            let end = knee + radial(angle + 0.38) * 0.052 + Vec3::Y * (0.088 * self.rand() - 0.036);
            self.wood(&[(root, 0.007), (knee, 0.005), (end, 0.002)], 4);
            self.spray(end, angle);
        }
    }

    fn ground(&mut self) {
        for tuft in 0..23 {
            let az = tuft as f32 * 2.39996;
            let foot = radial(az) * (0.073 + self.rand() * 0.048) - Vec3::Y * 0.5;
            let h = 0.015 + self.rand() * 0.053;
            let dry = self.rand() < 0.34;
            for blade in 0..17 {
                let theta = blade as f32 * 2.39996 + self.rand() * 0.7;
                let dir = radial(theta);
                let across = dir.cross(Vec3::Y);
                let a = foot + dir * (self.rand() * 0.021);
                let length = h * (0.52 + 0.70 * self.rand());
                let tip = a + Vec3::Y * length + dir * (length * self.rand() * 1.08);
                let knee = a.lerp(tip, 0.53) + Vec3::Y * length * 0.19;
                let width = across * (0.0012 + 0.0019 * self.rand());
                let shade = 0.46 + 0.52 * self.rand();
                let color = if dry {
                    [0.46, 0.35, 0.139]
                } else {
                    [0.175, 0.269, 0.075]
                };
                let normal = (dir + Vec3::Y * 0.6).normalized();
                let i = self.vertices.len() as u32;
                for x in [-1., 1.] {
                    self.vertex(a + width * x, normal, [0.026, 0.036, 0.011]);
                }
                for x in [-1., 1.] {
                    self.vertex(
                        knee + width * x * 0.67,
                        normal + across * x * 0.41,
                        color.map(|v| v * shade * 0.64),
                    );
                }
                self.vertex(tip, Vec3::Y, color.map(|v| v * shade * 1.35));
                self.indices
                    .extend([i, i + 1, i + 2, i + 1, i + 3, i + 2, i + 2, i + 3, i + 4]);
            }
        }
        // Small bent leaves on the ground, above the root plane.
        for _ in 0..116 {
            let dir = radial(self.rand() * TAU);
            let p = dir * (0.071 + self.rand() * 0.038) - Vec3::Y * 0.4997;
            let u = radial(self.rand() * TAU);
            let side = Vec3::Y.cross(u) * 0.004;
            let tip = p + u * (0.017 + 0.021 * self.rand());
            let mid = p.lerp(tip, 0.48) + Vec3::Y * 0.0017;
            let tone = self.rand() * 0.44 + 0.51;
            let i = self.vertices.len() as u32;
            for pos in [p, mid + side, tip, mid - side] {
                self.vertex(pos, Vec3::Y, [0.26 * tone, 0.134 * tone, 0.044 * tone]);
            }
            self.indices.extend([i, i + 2, i + 1, i, i + 3, i + 2]);
        }
    }
}

fn point(v: MeshVertex) -> Vec3 {
    let [x, y, z] = v.position;
    Vec3::new(x, y, z)
}

fn midpoint(ring: &[MeshVertex]) -> Vec3 {
    let sum = ring.iter().fold(Vec3::ZERO, |p, v| p + point(*v));
    sum * (1. / ring.len() as f32)
}

// The first eleven 24-sided rings belong to the trunk. Split the front seam,
// sharing the two lips with the bark, and bridge them via a recessed heart.
// Rebuild only during extraction, always from the intact mesh.
pub(super) fn cleave(rest: &MeshData, gaps: &[u8; 32], yaw: Quat) -> Result<Arc<MeshData>> {
    const SIDES: usize = 24;
    const RINGS: usize = 11;
    // The local scar material faces world +Z. Rotate that direction back
    // into the model, independent of the current camera or mirror.
    let x = yaw.rotate_vec3(Vec3::X).z;
    let z = yaw.rotate_vec3(Vec3::Z).z;
    let outward = Vec3::new(x, 0., z).normalized();
    let across = Vec3::Y.cross(outward);
    let waist = &rest.vertices()[5 * SIDES..6 * SIDES];
    let center = midpoint(waist);
    let facing = |i: usize| {
        let v = point(waist[i]) - center;
        Vec3::new(v.x, 0., v.z).normalized().dot(outward)
    };
    let seam = (0..SIDES)
        .max_by(|&a, &b| facing(a).total_cmp(&facing(b)))
        .unwrap();
    let mut vertices = rest.vertices().to_vec();
    let mut normals = rest.normals().to_vec();
    let mut indices = rest.indices().to_vec();
    let extra = vertices.len() as u32;
    for ring in 0..RINGS {
        let k = ring * SIDES + seam;
        let mut right = vertices[k];
        let origin = point(right);
        let sample = ((origin.y + 0.5) * 31.).round().clamp(0., 31.) as usize;
        let taper = if ring == 0 || ring == RINGS - 1 {
            0.
        } else {
            1.
        };
        let width = f32::from(gaps[sample]) * taper / 255.;
        let jitter = [0.82, 1., 0.77, 0.94][ring % 4];
        let offset = across * (0.021 * width * jitter);
        // Keep both neighbours on this ring when the seam wraps through zero.
        for d in 1..=4 {
            let dx = offset * ((5 - d) as f32 * 0.2);
            let l = ring * SIDES + (seam + SIDES - d) % SIDES;
            let r = ring * SIDES + (seam + d) % SIDES;
            vertices[l].position = xyz(point(vertices[l]) - dx);
            vertices[r].position = xyz(point(vertices[r]) + dx);
        }
        vertices[k].position = xyz(origin - offset);
        right.position = xyz(origin + offset);
        let mut core = right;
        core.position = xyz(origin - outward * (width * 0.037));
        core.color = [0.026, 0.012, 0.005];
        let pale = [0.81 * jitter, 0.49 * jitter, 0.21 * jitter];
        let mut left_face = vertices[k];
        left_face.color = pale;
        let mut right_face = right;
        right_face.color = pale;
        vertices.extend([right, left_face, core, right_face]);
        normals.extend([
            normals[k],
            xyz(outward * 0.47 + across * 0.88),
            xyz(outward),
            xyz(outward * 0.47 - across * 0.88),
        ]);
        if ring == 0 {
            continue;
        }
        // Only the quad immediately to the right references the duplicated lip.
        let q = ((ring - 1) * SIDES + seam) * 6;
        let end = extra + 4 * ring as u32;
        indices[q] = end - 4;
        indices[q + 3] = end - 4;
        indices[q + 5] = end;
        for side in [1, 2] {
            let a = end + side;
            indices.extend([a - 4, a - 3, a + 1, a - 4, a + 1, a]);
        }
    }
    Ok(MeshData::new_with_normals(vertices, normals, indices)?)
}

pub fn mesh() -> Result<Arc<MeshData>> {
    let mut t = Tree {
        seed: 84361,
        vertices: Vec::new(),
        normals: Vec::new(),
        indices: Vec::new(),
    };
    t.crown();
    // Normalise the crown around the anchored root. Keep margin for wind.
    let mut radius = 0.01_f32;
    let mut top = 0.01_f32;
    for v in &t.vertices {
        let [x, y, z] = v.position;
        radius = radius.max(x.abs()).max(z.abs());
        top = top.max(y + 0.50);
    }
    for (v, n) in t.vertices.iter_mut().zip(&mut t.normals) {
        let [x, y, z] = v.position;
        v.position = [
            x * 0.46 / radius,
            (y + 0.50).max(0.) / top - 0.5,
            z * 0.46 / radius,
        ];
        *n = [n[0] * radius / 0.46, n[1] * top, n[2] * radius / 0.46];
    }
    t.ground();
    Ok(MeshData::new_with_normals(
        t.vertices, t.normals, t.indices,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roots_and_litter_fit_the_smallest_planter() -> Result<()> {
        let tree = mesh()?;
        // 1.14 m of soil under the tallest 4.65 m courtyard olive.
        let reach = 0.57 / (4.65 * 0.82);
        let ring = &tree.vertices()[..24];
        assert!(ring.iter().all(|v| v.position[1] == -0.5));
        for v in tree.vertices() {
            let [x, y, z] = v.position;
            if y < -0.498 {
                assert!(x * x + z * z < reach * reach);
            }
        }
        Ok(())
    }

    #[test]
    fn split_exposes_two_faces_without_moving_roots_or_crown() -> Result<()> {
        let rest = mesh()?;
        let split = cleave(&rest, &[255; 32], Quat::IDENTITY)?;
        assert_eq!(&rest.vertices()[..24], &split.vertices()[..24]);
        let n = rest.vertices().len();
        assert_eq!(&rest.vertices()[264..], &split.vertices()[264..n]);
        assert_eq!(split.indices().len(), rest.indices().len() + 120);
        let left = split.vertices()[n + 21].position;
        let right = split.vertices()[n + 20].position;
        let core = split.vertices()[n + 22].position;
        assert!(right[0] - left[0] > 0.02 && core[2] < left[2]);
        assert!(split.indices()[576..720].contains(&((n + 20) as u32)));
        Ok(())
    }

    #[test]
    fn split_follows_the_world_contact_on_rotated_instances() -> Result<()> {
        let rest = mesh()?;
        let center = midpoint(&rest.vertices()[120..144]);
        let n = rest.vertices().len();
        let workshop = -5.3 * 2.7 - 1.2 * 0.92;
        for angle in [workshop, 0., 0.7, 1.54, -1.92, 3.15] {
            let yaw = Quat::from_axis_angle(Vec3::Y, angle);
            let mesh = cleave(&rest, &[255; 32], yaw)?;
            let pos = |i: usize| yaw.rotate_vec3(point(mesh.vertices()[n + i]) - center);
            let rim = (pos(20) + pos(21)) * 0.5;
            assert!(rim.z > 0. && rim.x.abs() < rim.z * 0.3);
            assert!(pos(20).x - pos(21).x > 0.03);
            assert!(pos(22).z < rim.z - 0.03);
        }
        Ok(())
    }

    #[test]
    fn repeatable_bounded_tree() -> Result<()> {
        let a = mesh()?;
        let b = mesh()?;
        assert_eq!(a.vertices(), b.vertices());
        assert_eq!(a.indices(), b.indices());
        assert_eq!(a.normals(), b.normals());
        assert!(a.payload_bytes() < 700_000);
        let bounds = a.local_aabb();
        assert_eq!(bounds.min[1], -0.5);
        assert!(bounds.min.iter().chain(&bounds.max).all(|x| x.abs() <= 0.5));
        assert!(a.indices().len() / 3 > 5000);
        Ok(())
    }
}
