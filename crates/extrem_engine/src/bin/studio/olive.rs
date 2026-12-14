//! Deterministic, shared olive mesh. Geometry stays within the editor's unit box.
//! Leaves have two triangular facets. Branches use tapered, six-sided sections.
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
    fn branch(&mut self, a: Vec3, b: Vec3, base: f32, tip: f32) {
        let d = (b - a).normalized();
        let x = d
            .cross(if d.x.abs() < 0.9 { Vec3::X } else { Vec3::Z })
            .normalized();
        let z = d.cross(x);
        let start = self.vertices.len() as u32;
        for i in 0..6 {
            let t = TAU * i as f32 / 6.;
            let n = x * t.cos() + z * t.sin();
            let tone = 0.56 + self.rand() * 0.44;
            let col = [0.185 * tone, 0.115 * tone, 0.064 * tone];
            self.vertex(a + n * base, n, col);
            self.vertex(b + n * tip, n, col);
            let j = start + 2 * i;
            let k = start + 2 * ((i + 1) % 6);
            self.indices.extend([j, k, k + 1, j, k + 1, j + 1]);
        }
    }
    fn tuft(&mut self, p: Vec3, angle: f32) {
        let axis = radial(angle);
        let tip = p + axis * 0.058 + Vec3::Y * 0.044;
        self.branch(p, tip, 0.0048, 0.0014);
        for i in 0..22 {
            let a = angle + i as f32 * 2.39996;
            let outward = radial(a);
            let side = Vec3::Y.cross(outward);
            let start = p + (tip - p) * (i as f32 / 22.);
            let length = 0.047 + 0.052 * self.rand();
            let along = (outward + Vec3::Y * (1.55 * self.rand() - 0.63)) * length;
            let bend = side * (0.012 + 0.011 * self.rand());
            let center = start + along * 0.47 + Vec3::Y * 0.008;
            let n = along.cross(side).normalized();
            let shade = 0.55 + 0.45 * self.rand();
            let c = if i % 4 == 0 {
                [0.32, 0.40, 0.145]
            } else {
                [0.104, 0.237, 0.057]
            };
            let j = self.vertices.len() as u32;
            for (pos, normal, gain) in [
                (start, n, 0.43),
                (center + bend, n + side * 0.43, 0.89),
                (start + along, n + outward * 0.5, 1.22),
                (center - bend, n - side * 0.43, 1.),
            ] {
                self.vertex(pos, normal, c.map(|v| v * shade * gain));
            }
            self.indices.extend([j, j + 2, j + 1, j, j + 3, j + 2]);
        }
    }
}
pub fn mesh() -> Result<Arc<MeshData>> {
    let mut t = Tree {
        seed: 84361,
        vertices: Vec::new(),
        normals: Vec::new(),
        indices: Vec::new(),
    };
    let foot = Vec3::new(0., -0.50, 0.);
    let fork = Vec3::new(0.026, -0.23, -0.018);
    let trunk = Vec3::new(-0.02, 0.11, 0.);
    t.branch(foot, fork, 0.048, 0.034);
    t.branch(fork, trunk, 0.036, 0.023);
    for i in 0..19 {
        let tier = i as f32 / 19.;
        let angle = i as f32 * 2.39996;
        let root = fork + (trunk - fork) * tier;
        let elbow = root + radial(angle + 0.22) * 0.111 + Vec3::Y * (0.115 + t.rand() * 0.08);
        let end = radial(angle) * (0.274 - 0.162 * tier * tier)
            + Vec3::Y * (0.036 + 0.247 * tier + t.rand() * 0.053);
        t.branch(root, elbow, 0.017, 0.011);
        t.branch(elbow, end, 0.012, 0.005);
        for k in 0..6 {
            let direction = angle + k as f32 * 2.39996;
            let bud = end
                + radial(direction) * (0.048 + t.rand() * 0.057)
                + Vec3::Y * (t.rand() * 0.107 - 0.052);
            t.branch(end, bud, 0.006, 0.0025);
            t.tuft(bud, direction);
        }
    }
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
    // Tapered grass blades in loose clumps, anchored in the same
    // coordinates as the roots. Fold each blade along its growth axis.
    for tuft in 0..19 {
        let az = tuft as f32 * 2.39996;
        let foot = radial(az) * (0.058 + t.rand() * 0.13) - Vec3::Y * 0.5;
        let h = 0.023 + t.rand() * 0.069;
        for blade in 0..18 {
            let theta = blade as f32 * 2.39996 + t.rand() * 0.7;
            let dir = radial(theta);
            let across = dir.cross(Vec3::Y);
            let a = foot + dir * (t.rand() * 0.029);
            let length = h * (0.52 + 0.67 * t.rand());
            let tip = a + Vec3::Y * length + dir * (length * t.rand() * 0.9);
            let knee = a + (tip - a) * 0.51 + Vec3::Y * length * 0.13;
            let width = across * (0.0015 + 0.0026 * t.rand());
            let shade = 0.38 + 0.62 * t.rand();
            let normal = (dir + Vec3::Y * 0.6).normalized();
            let i = t.vertices.len() as u32;
            for x in [-1., 1.] {
                t.vertex(a + width * x, normal, [0.035, 0.045, 0.008]);
            }
            for x in [-1., 1.] {
                t.vertex(
                    knee + width * x * 0.73,
                    normal,
                    [0.19 * shade, 0.31 * shade, 0.05],
                );
            }
            t.vertex(tip, normal, [0.59 * shade, 0.63 * shade, 0.18]);
            t.indices
                .extend([i, i + 1, i + 2, i + 1, i + 3, i + 2, i + 2, i + 3, i + 4]);
        }
    }
    Ok(MeshData::new_with_normals(
        t.vertices, t.normals, t.indices,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeatable_bounded_tree() -> Result<()> {
        let a = mesh()?;
        let b = mesh()?;
        assert_eq!(a.vertices(), b.vertices());
        assert_eq!(a.indices(), b.indices());
        assert!(a.payload_bytes() < 700_000);
        let bounds = a.local_aabb();
        assert_eq!(bounds.min[1], -0.5);
        assert!(bounds.min.iter().chain(&bounds.max).all(|x| x.abs() <= 0.5));
        assert!(a.indices().len() / 3 > 5000);
        Ok(())
    }
}
