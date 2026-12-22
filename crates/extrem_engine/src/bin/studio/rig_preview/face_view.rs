//! Shaded close-up of the exported face, deformed by its expression shapes.
use super::native_mesh::{FaceData, Source, Vertex};
use crate::Result;
use extrem_animation::LocalPose;
use extrem_animation::morph::{BoundMorphDrivers, MorphSet, MorphTarget, add_morph_weights};
use extrem_animation::rig::Rig;
use extrem_math::{Mat4, Quat, Vec3};

/// Cells per side of the close-up.
pub(crate) const GRID: usize = 72;
const INVALID: &str = "Expressions du personnage invalides";

pub(super) struct Face {
    vertices: Vec<Vertex>,
    normals_zero: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    morphs: MorphSet,
    names: Vec<String>,
    weights: Vec<Vec<f32>>,
    drivers: BoundMorphDrivers,
    scale: f32,
}

impl Face {
    /// Keeps the vertices some shape moves and the triangles between them.
    pub(super) fn new(source: &Source, data: &FaceData, rig: &Rig) -> Result<Self> {
        let n = source.vertices.len();
        let mut local = vec![u32::MAX; n];
        for target in data.morphs.targets() {
            for &v in &target.vertices {
                local[v as usize] = 0;
            }
        }
        let mut vertices = Vec::new();
        for (i, slot) in local.iter_mut().enumerate() {
            if *slot == 0 {
                *slot = vertices.len() as u32;
                vertices.push(source.vertices[i]);
            }
        }
        let triangles: Vec<[u32; 3]> = source
            .indices
            .chunks_exact(3)
            .map(|t| [0, 1, 2].map(|k| local[t[k] as usize]))
            .filter(|t| t.iter().all(|&v| v != u32::MAX))
            .collect();
        if vertices.is_empty() || triangles.is_empty() {
            return Err(INVALID.into());
        }
        let targets = data
            .morphs
            .targets()
            .iter()
            .map(|t| MorphTarget {
                name: t.name.clone(),
                vertices: t.vertices.iter().map(|&v| local[v as usize]).collect(),
                positions: t.positions.clone(),
                normals: t.normals.clone(),
            })
            .collect();
        let morphs = MorphSet::new(vertices.len(), targets).map_err(|_| INVALID)?;
        let mut names = vec!["neutre".to_owned()];
        let mut weights = vec![morphs.neutral_weights()];
        for e in data.expressions.iter().filter(|e| !e.weights.is_empty()) {
            names.push(e.name.clone());
            weights.push(morphs.expression_weights(e).map_err(|_| INVALID)?);
        }
        let drivers =
            BoundMorphDrivers::new(&data.drivers, rig.skeleton(), &morphs).map_err(|_| INVALID)?;
        let (lo, hi) = bounds(vertices.iter().map(|v| v.position));
        let extent = (hi - lo).x.max((hi - lo).y);
        if extent.is_nan() || extent <= 1.0e-4 {
            return Err(INVALID.into());
        }
        Ok(Self {
            normals_zero: vec![Vec3::ZERO; vertices.len()],
            vertices,
            triangles,
            morphs,
            names,
            weights,
            drivers,
            scale: 0.95 / extent,
        })
    }

    /// Expression names; the first is the neutral face.
    pub(super) fn names(&self) -> &[String] {
        &self.names
    }

    /// Shades of the close-up, row by row from the top: 0 is empty.
    /// The chosen expression is layered with the shapes the face joints
    /// drive in `pose`.
    pub(super) fn cells(
        &self,
        palette: &[Mat4],
        pose: &LocalPose,
        expression: usize,
    ) -> Result<Vec<u8>> {
        let mut weights = self.weights.get(expression).ok_or(INVALID)?.clone();
        let driven = self.drivers.evaluate(pose).map_err(|_| INVALID)?;
        add_morph_weights(&mut weights, &driven, 1.0).map_err(|_| INVALID)?;
        let base: Vec<Vec3> = self.vertices.iter().map(|v| v.position).collect();
        let (mut moved, mut normals) = (Vec::new(), Vec::new());
        self.morphs
            .apply(
                &weights,
                &base,
                &self.normals_zero,
                &mut moved,
                &mut normals,
            )
            .map_err(|_| INVALID)?;
        let turn = Quat::from_axis_angle(Vec3::Y, 0.35);
        let posed = self
            .vertices
            .iter()
            .zip(&moved)
            .map(|(v, &p)| Ok(turn.rotate_vec3(v.skin(p, palette)?)))
            .collect::<Result<Vec<_>>>()?;
        let (lo, hi) = bounds(posed.iter().copied());
        let center = (lo + hi) * 0.5;
        let half = GRID as f32 * 0.5;
        let screen = |p: Vec3| {
            Vec3::new(
                half + (p.x - center.x) * self.scale * GRID as f32,
                half - (p.y - center.y) * self.scale * GRID as f32,
                p.z,
            )
        };
        let light = Vec3::new(0.3, 0.4, 0.85).normalized();
        let mut depth = vec![f32::NEG_INFINITY; GRID * GRID];
        let mut cells = vec![0u8; GRID * GRID];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| posed[i as usize]);
            let normal = (b - a).cross(c - a);
            if normal.z <= 0.0 {
                continue;
            }
            let shade = (60.0 + 190.0 * normal.normalized().dot(light).max(0.0)) as u8;
            let [a, b, c] = [a, b, c].map(screen);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1.0e-9 {
                continue;
            }
            let x0 = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
            let x1 = (a.x.max(b.x).max(c.x).ceil() as usize).min(GRID);
            let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
            let y1 = (a.y.max(b.y).max(c.y).ceil() as usize).min(GRID);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                    let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = a.z * w0 + b.z * w1 + c.z * w2;
                    let cell = y * GRID + x;
                    if z > depth[cell] {
                        depth[cell] = z;
                        cells[cell] = shade.max(1);
                    }
                }
            }
        }
        Ok(cells)
    }
}

fn bounds(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold(
        (Vec3::ONE * f32::INFINITY, Vec3::ONE * f32::NEG_INFINITY),
        |(lo, hi), p| {
            (
                Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
                Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
            )
        },
    )
}
