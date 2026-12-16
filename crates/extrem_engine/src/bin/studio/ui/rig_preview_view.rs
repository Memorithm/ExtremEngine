use super::*;
use crate::rig_preview::Preview;
const MINT: u32 = 0x5ce8c0;
const SKY: u32 = 0x71bcff;

impl Ui {
    pub(crate) fn rig_preview(&mut self, preview: &Preview, size: Vec3) {
        let dim = [0., 0., size.x, size.y];
        self.rect(dim, 0x080d16);
        self.rects.last_mut().unwrap().rgba[3] = 228;
        self.hits.push((dim, Action::Idle));
        let x = (size.x - 540.) * 0.5;
        let y = (size.y - 570.) * 0.5;
        self.rect([x, y, 540., 570.], PANEL);
        self.rect([x, y, 540., 3.], BLUE);
        self.text(x + 24., y + 23., "Aperçu du personnage exporté", INK);
        self.text(
            x + 24.,
            y + 58.,
            &format!("{} / exercice de marche natif", preview.source),
            DIM,
        );
        if let Ok(points) = preview.points() {
            let rotate = Quat::from_axis_angle(Vec3::Y, 0.4);
            let projected: Vec<_> = points.iter().map(|(p, _)| rotate.rotate_vec3(*p)).collect();
            let mesh = preview.mesh_triangles();
            let vertices = projected.iter().copied().chain(
                mesh.as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .into_iter()
                    .flat_map(|(triangles, _)| triangles.iter().flatten())
                    .map(|&p| rotate.rotate_vec3(p)),
            );
            let maximum = vertices
                .clone()
                .fold(Vec3::ONE * f32::NEG_INFINITY, |a, p| {
                    Vec3::new(a.x.max(p.x), a.y.max(p.y), a.z.max(p.z))
                });
            let minimum = vertices.fold(Vec3::ONE * f32::INFINITY, |a, p| {
                Vec3::new(a.x.min(p.x), a.y.min(p.y), a.z.min(p.z))
            });
            let center = (maximum + minimum) * 0.5;
            let extent = maximum - minimum;
            let scale = (440. / extent.x.max(0.01)).min(345. / extent.y.max(0.01));
            let screen = |p: Vec3| {
                Vec3::new(
                    x + 270. + (p.x - center.x) * scale,
                    y + 274. - (p.y - center.y) * scale,
                    0.,
                )
            };
            let mesh_label = match mesh {
                Ok(Some((triangles, total))) => {
                    for triangle in &triangles {
                        let [a, b, c] = triangle.map(|p| screen(rotate.rotate_vec3(p)));
                        for (a, b) in [(a, b), (b, c), (c, a)] {
                            let d = b - a;
                            // The retained UI represents lines as small rectangles.
                            // Bound the number emitted even for a very long edge.
                            let steps = d.length().ceil().clamp(1., 28.) as usize;
                            for i in 0..=steps {
                                let p = a + d * (i as f32 / steps as f32);
                                self.rect([p.x - 0.5, p.y - 0.5, 1., 1.], 0x346080);
                            }
                        }
                    }
                    format!(" · maillage filaire {}/{total}", triangles.len())
                }
                Ok(None) => " · squelette seul".into(),
                Err(_) => " · maillage hors limites".into(),
            };
            for (i, &(_, parent)) in points.iter().enumerate() {
                let p = screen(projected[i]);
                if let Some(parent) = parent {
                    self.line(screen(projected[parent]), p, MINT, 2.);
                }
                self.rect([p.x - 2., p.y - 2., 4., 4.], SKY);
            }
            self.text(
                x + 24.,
                y + 475.,
                &format!(
                    "{} articulations · {:.2} s{mesh_label}",
                    points.len(),
                    preview.time
                ),
                DIM,
            );
        }
        self.button(
            [x + 24., y + 516., 145., 32.],
            if preview.playing { "Pause" } else { "Lecture" },
            Action::RigPreviewToggle,
            false,
        );
        self.button(
            [x + 403., y + 516., 113., 32.],
            "Fermer",
            Action::RigPreviewClose,
            false,
        );
    }
}
