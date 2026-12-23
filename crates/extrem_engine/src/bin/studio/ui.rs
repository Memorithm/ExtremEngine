use super::*;
mod material_view;
mod projects_view;
mod rig_preview_view;
mod session;
mod workbench_view;
use extrem_gpu::OverlayRect;
use std::collections::HashMap;

const BG: u32 = 0x141820;
const PANEL: u32 = 0x1b202b;
const BOX: u32 = 0x282f3e;
const INK: u32 = 0xeaf0f9;
const DIM: u32 = 0x9caec6;
const BLUE: u32 = 0x3577ef;
const ACTIVE: u32 = 0x203f72;
const AXES: [u32; 3] = [0xff685e, 0x55df97, 0x509cff];

struct Glyph {
    advance: f32,
    spans: Vec<[u8; 4]>,
}

pub struct Ui {
    pub rects: Vec<OverlayRect>,
    glyphs: HashMap<char, Glyph>,
    hits: Vec<([f32; 4], Action)>,
    pub scale: f32,
    mouse: Vec3,
}

impl Ui {
    pub fn new() -> Self {
        let mut glyphs = HashMap::new();
        for row in include_str!("studio.glyphs").lines() {
            let mut chars = row.chars();
            let ch = chars.next().unwrap();
            let advance = (chars.next().unwrap() as u8 - b'A') as f32;
            let mut spans = Vec::new();
            for y in 0..19 {
                let mut start = 0;
                let mut last = 0;
                for x in 0..=18 {
                    let a = if x == 18 {
                        0
                    } else {
                        chars.next().unwrap().to_digit(16).unwrap() as u8 * 17
                    };
                    if last != a {
                        if last > 0 {
                            spans.push([start, y, x - start, last])
                        }
                        start = x;
                        last = a;
                    }
                }
            }
            glyphs.insert(ch, Glyph { advance, spans });
        }
        Self {
            rects: Vec::new(),
            hits: Vec::new(),
            glyphs,
            scale: 1.0,
            mouse: Vec3::ZERO,
        }
    }

    fn rect(&mut self, r: [f32; 4], color: u32) {
        let [_, red, green, blue] = color.to_be_bytes();
        self.rects.push(OverlayRect {
            xywh: r.map(|v| v * self.scale),
            rgba: [red, green, blue, 255],
        });
    }

    fn text(&mut self, mut x: f32, y: f32, s: &str, color: u32) {
        let [_, r, g, b] = color.to_be_bytes();
        let k = self.scale;
        for c in s.chars() {
            let gl = self.glyphs.get(&c).unwrap_or(&self.glyphs[&'?']);
            for &[dx, dy, w, a] in &gl.spans {
                self.rects.push(OverlayRect {
                    xywh: [
                        (x + f32::from(dx)) * k,
                        (y + f32::from(dy)) * k,
                        f32::from(w) * k,
                        k,
                    ],
                    rgba: [r, g, b, a],
                });
            }
            x += gl.advance;
        }
    }

    pub(super) fn olive_panel(
        &mut self,
        case: extrem_physics::bark::Case,
        trial: Option<&extrem_physics::bark::Trial>,
        frame: usize,
        bridge: Option<&str>,
    ) {
        use extrem_physics::bark::{Axis, Backend, Case};
        let (title, tint) = match case {
            Case::Split => ("A   Fissure", 0x7dc7ff),
            Case::Local => ("B   Extinction", 0x60debf),
            Case::Spread => ("C   Propagation", 0xffb76a),
            Case::Isolated => (bridge.unwrap_or("D   Témoin"), 0x7dc7ff),
        };
        let scale = self.scale;
        self.scale = 1.;
        self.rects.clear();
        self.rect([0., 408., 384., 104.], BG);
        self.rect([0., 408., 384., 3.], tint);
        self.text(13., 417., title, tint);
        let seconds = (frame + 1) as f32 / 20.;
        let kernel = Backend::Native.name();
        self.text(219., 417., &format!("{seconds:.2} s    {kernel}"), INK);

        let gap = trial.map_or(0, |t| t.tree().opening()[6]);
        let stem = trial.map_or(0, |t| t.response(Axis::Stem).flame);
        let east = trial.map_or(0, |t| t.response(Axis::East).flame);
        let used = trial.map_or(0, |t| t.east_used());
        let stats = [("Fente", gap), ("Feu tronc", stem), ("Feu est", east)];
        for (i, (name, value)) in stats.into_iter().enumerate() {
            let x = 13. + 122. * i as f32;
            self.text(x, 444., &format!("{name}  {value}"), INK);
            self.rect([x, 466., 107., 4.], BOX);
            if value > 0 {
                self.rect([x, 466., 107. * f32::from(value) / 255., 4.], tint);
            }
        }
        let note = if bridge.is_some() {
            let at = |i| trial.and_then(|t| t.solid(i)).map_or(0, |s| s.temperature);
            format!(
                "Indices   T1  {}    T2  {}    Bois est  {used}",
                at(1),
                at(2)
            )
        } else {
            format!("Indices 0-255     Bois est consommé  {used}")
        };
        self.text(13., 481., &note, DIM);
        self.scale = scale;
    }

    fn line(&mut self, a: Vec3, b: Vec3, color: u32, width: f32) {
        let d = b - a;
        let n = d.length().ceil().clamp(1.0, 2000.0) as usize;
        for i in 0..=n {
            let p = a + d * (i as f32 / n as f32);
            self.rect([p.x - width * 0.5, p.y - width * 0.5, width, width], color);
        }
    }

    pub fn hit(&self, p: Vec3) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| contains(*r, p))
            .map(|(_, a)| *a)
    }

    fn button(&mut self, r: [f32; 4], s: &str, a: Action, active: bool) {
        let col = if contains(r, self.mouse) {
            0x435673
        } else if active {
            BLUE
        } else {
            BOX
        };
        self.rect(r, col);
        self.text(r[0] + 9.0, r[1] + (r[3] - 18.0) * 0.5, s, INK);
        self.hits.push((r, a));
    }

    fn gizmo(&mut self, orbit: &Orbit, t: Transform, size: Vec3) {
        let point = |i: usize| {
            let side = |n: usize| if i & (1usize << n) == 0 { -0.5 } else { 0.5 };
            orbit.project(
                t.transform_point(Vec3::new(side(0), side(1), side(2))),
                size,
            )
        };
        let mut budget = 12000.0;
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    let (Some(a), Some(b)) = (point(i), point(i | bit)) else {
                        continue;
                    };
                    budget -= (b - a).length();
                    if budget > 0.0 {
                        self.line(a, b, 0xffbb50, 1.7)
                    }
                }
            }
        }
        let Some(c) = orbit.project(t.translation, size) else {
            return;
        };
        for (i, axis) in AXIS.iter().enumerate() {
            let Some((dir, _)) = orbit.axis(t.translation, *axis, size) else {
                continue;
            };
            let end = c + dir.normalized() * 82.0;
            self.line(c, end, AXES[i], 3.0);
            let area = [end.x - 11.0, end.y - 11.0, 22.0, 22.0];
            self.rect(area, AXES[i]);
            self.text(end.x - 5.0, end.y - 9.0, ["X", "Y", "Z"][i], BG);
            self.hits.push((area, Action::Drag(i)));
        }
        self.rect([c.x - 4.0, c.y - 4.0, 8.0, 8.0], INK);
    }

    fn library(&mut self, app: &Studio, w: f32, h: f32) {
        let y = h - 155.0;
        let area = [238.0, y, w - 476.0, 115.0];
        self.rect(area, PANEL);
        self.hits.push((area, Action::Idle));
        self.rect([238.0, y, w - 476.0, 1.0], 0x384657);
        self.text(
            254.0,
            y + 11.0,
            if app.page == 0 {
                "MODÈLES   /   Exemples"
            } else {
                "MODÈLES   /   Assets"
            },
            INK,
        );
        self.button(
            [w - 568.0, y + 6.0, 160.0, 27.0],
            "Actualiser Assets",
            Action::Refresh,
            false,
        );
        self.button(
            [w - 399.0, y + 6.0, 30.0, 27.0],
            "<",
            Action::Page(-1),
            false,
        );
        self.text(
            w - 359.0,
            y + 10.0,
            &format!(
                "{} / {}",
                app.page + 1,
                app.catalog.items.len().div_ceil(assets::PAGE)
            ),
            DIM,
        );
        self.button(
            [w - 290.0, y + 6.0, 30.0, 27.0],
            ">",
            Action::Page(1),
            false,
        );
        let width = (w - 498.0) / assets::PAGE as f32;
        for (i, asset) in app
            .catalog
            .items
            .iter()
            .enumerate()
            .skip(app.page * assets::PAGE)
            .take(assets::PAGE)
        {
            let x = 252.0 + width * (i % assets::PAGE) as f32;
            let r = [x, y + 40.0, width - 8.0, 63.0];
            self.rect(
                r,
                if app.pending == Some(pointer::Mode::Asset(i)) {
                    ACTIVE
                } else if contains(r, self.mouse) {
                    0x374662
                } else {
                    BOX
                },
            );
            self.hits.push((r, Action::Place(i)));
            self.rect([x + 6.0, y + 45.0, 54.0, 53.0], BG);
            for (row, colors) in asset.preview.chunks_exact(assets::SIDE).enumerate() {
                let mut start = 0;
                while start < colors.len() {
                    let mut end = start + 1;
                    while end < colors.len() && colors[start] == colors[end] {
                        end += 1
                    }
                    if colors[start] != 0 {
                        self.rect(
                            [
                                x + 9.0 + start as f32 * 1.2,
                                y + 48.0 + row as f32 * 1.2,
                                (end - start) as f32 * 1.2,
                                1.2,
                            ],
                            colors[start],
                        )
                    }
                    start = end;
                }
            }
            let name = assets::label(&asset.key);
            let limit = ((width - 95.0) / 9.0) as usize;
            self.text(
                x + 69.0,
                y + 50.0,
                &name.chars().take(limit).collect::<String>(),
                INK,
            );
            self.text(
                x + 69.0,
                y + 74.0,
                &format!("{} triangles", asset.geometry.indices().len() / 3),
                DIM,
            );
        }
    }

    fn setting(&mut self, x: f32, y: f32, field: usize, name: &str, value: &str) {
        self.text(x, y + 5.0, name, DIM);
        self.text(x + 79.0, y + 5.0, value, INK);
        for (dx, label, d) in [(136.0, "-", -1), (172.0, "+", 1)] {
            self.button(
                [x + dx, y, 31.0, 28.0],
                label,
                Action::Tune(field, d),
                false,
            );
        }
    }

    fn appearance(&mut self, app: &Studio, w: &World, x: f32) {
        if let Some(id) = app.editor.selection {
            if let Some(lamp) = w.get::<lighting::Lamp>(id) {
                self.text(
                    x,
                    122.,
                    match lamp.kind() {
                        lighting::LampKind::Point => "LUMIÈRE PONCTUELLE",
                        lighting::LampKind::Spot => "SPOT",
                        lighting::LampKind::Rectangle => "PANNEAU LUMINEUX",
                    },
                    INK,
                );
                self.setting(x, 154., 12, "Flux (lm)", &lamp.lumens.to_string());
                self.setting(x, 190., 13, "Portée (m)", &lamp.range.to_string());
                if let Some(rect) = lamp.rect {
                    self.setting(
                        x,
                        226.,
                        15,
                        "Largeur (m)",
                        &format!("{:.2}", f32::from(rect.width) / 4.),
                    );
                    self.setting(
                        x,
                        262.,
                        16,
                        "Hauteur (m)",
                        &format!("{:.2}", f32::from(rect.height) / 4.),
                    );
                    self.text(x, 302., "Objet : rotation du panneau", DIM);
                } else if lamp.spot {
                    self.setting(x, 226., 14, "Cône (°)", &lamp.cone.to_string());
                    self.text(x, 266., "Objet : rotation du spot", DIM);
                    self.button(
                        [x, 293., 204., 30.],
                        if lamp.shadow {
                            "Ombre du spot : oui"
                        } else {
                            "Ombre du spot : non"
                        },
                        Action::Tune(17, 1),
                        lamp.shadow,
                    );
                    self.text(x, 331., "Un seul spot avec ombres", DIM);
                }
                return;
            }
            let f = lighting::surface(w, id);
            let [r, g, b] = f.rgb;
            self.rect([x, 122.0, 25.0, 21.0], u32::from_be_bytes([0, r, g, b]));
            self.text(
                x + 34.0,
                123.0,
                &assets::label(&w.get::<Name>(id).unwrap().0)
                    .chars()
                    .take(17)
                    .collect::<String>(),
                INK,
            );
            for (i, (name, n)) in [
                ("Rouge", r),
                ("Vert", g),
                ("Bleu", b),
                ("Rugosité", f.roughness),
                ("Métal", f.metallic),
            ]
            .into_iter()
            .enumerate()
            {
                self.setting(
                    x,
                    162.0 + 35.0 * i as f32,
                    i,
                    name,
                    &if i < 3 {
                        n.to_string()
                    } else {
                        format!("{n}%")
                    },
                );
            }
            self.setting(x, 337.0, 5, "Motif", lighting::label(f));
            self.setting(
                x,
                372.0,
                6,
                "Répétition",
                &format!("{:.1}", f32::from(f.repeat) / 10.0),
            );
        } else {
            self.text(x, 125.0, "Aucune sélection", DIM)
        }
        self.rect([x, 412.0, 203.0, 1.0], BOX);
        self.text(x, 423.0, "SOLEIL", INK);
        let sun = app.sun_settings(w);
        self.setting(x, 452.0, 7, "Azimut", &format!("{}°", sun.azimuth));
        self.setting(x, 487.0, 8, "Hauteur", &format!("{}°", sun.elevation));
        self.setting(
            x,
            522.0,
            9,
            "Intensité",
            &format!("{:.1}", f32::from(sun.intensity) / 10.0),
        );
        self.setting(x, 557.0, 10, "Ambiant", &format!("{}%", sun.ambient));
        self.button(
            [x, 603.0, 204.0, 32.0],
            if sun.shadows {
                "Ombres activées"
            } else {
                "Ombres désactivées"
            },
            Action::Tune(11, 1),
            sun.shadows,
        );
    }
    pub fn paint(&mut self, app: &Studio, world: &World, size: Vec3, mouse: Vec3) {
        self.rects.clear();
        self.hits.clear();
        self.mouse = mouse;
        let (w, h) = (size.x, size.y);
        let right = w - 238.0;
        if app.pending.is_some() {
            if let Some(t) = app.placement(world, mouse, size) {
                self.gizmo(&app.orbit, t, size);
                self.hits.clear();
            }
        } else if let Some(id) = app.editor.selection {
            if visible(world, id) {
                self.gizmo(&app.orbit, *world.get::<Transform>(id).unwrap(), size)
            }
        }
        for (r, show) in [
            ([0.0, 0.0, w, 64.0], true),
            ([0.0, 64.0, 238.0, h], !app.hide_scene),
            ([right, 64.0, 238.0, h], !app.hide_inspector),
            ([0.0, h - 40.0, w, 40.0], true),
        ] {
            if show {
                self.rect(r, PANEL);
                self.hits.push((r, Action::Idle));
            }
        }
        self.rect([0.0, 0.0, w, 64.0], BG);
        for i in 0..3 {
            self.rect(
                [
                    19.0,
                    26.0 + i as f32 * 9.0,
                    if i == 1 { 16.0 } else { 25.0 },
                    6.0,
                ],
                0x64abff,
            );
        }
        self.button(
            [54., 23., 104., 34.],
            "Projets   ▾",
            Action::Projects(projects::Command::Browse),
            false,
        );
        self.text(169., 30., "STUDIO", DIM);
        if let Some(project) = &app.project {
            let name: String = project.name.chars().take(12).collect();
            let suffix = if name.len() < project.name.len() {
                "..."
            } else {
                ""
            };
            self.text(548., 83., &format!("{name}{suffix}"), 0x89d7cc);
        }
        self.button([251.0, 23.0, 92.0, 34.0], "Annuler", Action::Undo, false);
        self.button([349.0, 23.0, 85.0, 34.0], "Rétablir", Action::Redo, false);
        self.button([455.0, 23.0, 72.0, 34.0], "Grille", Action::Grid, app.grid);
        self.button(
            [533.0, 23.0, 90.0, 34.0],
            "Pas 0.25",
            Action::Snap,
            app.snap,
        );
        self.button(
            [629.0, 23.0, 106.0, 34.0],
            "Vue initiale",
            Action::Home,
            false,
        );
        self.button(
            [right + 4.0, 23.0, 96.0, 34.0],
            "Recharger",
            Action::Load,
            false,
        );
        self.button(
            [right + 106.0, 23.0, 117.0, 34.0],
            "Enregistrer",
            Action::Save,
            true,
        );
        self.button(
            [742.0, 23.0, 120.0, 34.0],
            "Ressources",
            Action::Shelf,
            app.shelf,
        );
        let play = [872., 23., (right - 879.).min(108.), 34.];
        self.rect(
            play,
            if contains(play, mouse) {
                0x80f6ca
            } else {
                0x46dfac
            },
        );
        for j in 0..10 {
            self.rect(
                [
                    882. + j as f32,
                    33. + j as f32 * 0.68,
                    1.,
                    14. - j as f32 * 1.36,
                ],
                BG,
            )
        }
        self.text(
            896.,
            31.,
            if play[2] > 95. { "Jouer   F5" } else { "Jouer" },
            BG,
        );
        self.hits.push((play, Action::Play));
        if !app.hide_scene {
            self.text(17.0, 81.0, "SCÈNE", DIM);
            self.text(174.0, 81.0, &format!("{:02}", app.scene.roots.len()), DIM);
            self.text(17.0, 111.0, "Pavillon  /  Objets", INK);
            let rows = capacity(h);
            for (i, &id) in app
                .scene
                .roots
                .iter()
                .skip(app.scroll)
                .take(rows)
                .enumerate()
            {
                let y = 145.0 + 31.0 * i as f32;
                let area = [8.0, y, 222.0, 29.0];
                let key = &world.get::<Name>(id).unwrap().0;
                let name = assets::label(key);
                if Some(id) == app.editor.selection {
                    self.rect(area, ACTIVE)
                } else if contains(area, mouse) {
                    self.rect(area, BOX)
                }
                self.hits.push((area, Action::Select(id)));
                self.rect(
                    [20.0, y + 9.0, 10.0, 10.0],
                    if key.starts_with('@') {
                        0x62c9ff
                    } else {
                        MATERIALS[material(name)].1
                    },
                );
                let on = visible(world, id);
                self.text(
                    40.0,
                    y + 5.0,
                    &name.chars().take(15).collect::<String>(),
                    if on { INK } else { DIM },
                );
                let cy = y + 14.0;
                let tint = if on { DIM } else { 0x636e83 };
                for dy in -4i32..=4 {
                    let half = (8 - dy.abs() * dy.abs() / 3) as f32;
                    self.rect([207.0 - half, cy + dy as f32, half * 2.0, 1.0], tint);
                }
                self.rect([204.0, cy - 2.0, 6.0, 5.0], PANEL);
                if !on {
                    self.line(
                        Vec3::new(199.0, cy - 6.0, 0.0),
                        Vec3::new(215.0, cy + 6.0, 0.0),
                        INK,
                        2.0,
                    )
                }
                self.hits.push(([188.0, y, 40.0, 29.0], Action::Show(id)));
            }
            if app.scene.roots.len() > rows {
                let step = rows as f32 * 31.0 / app.scene.roots.len() as f32;
                self.rect(
                    [
                        233.0,
                        145.0 + step * app.scroll as f32,
                        3.0,
                        step * rows as f32,
                    ],
                    DIM,
                );
            }
            self.text(17.0, h - 183.0, "AJOUTER UN VOLUME", DIM);
            for (i, &(s, c)) in MATERIALS.iter().enumerate() {
                let x = 15.0 + (i % 2) as f32 * 105.0;
                let y = h - 156.0 + (i / 2) as f32 * 28.0;
                self.button([x, y, 100.0, 25.0], s, Action::Add(i), false);
                self.rect([x, y, 3.0, 25.0], c);
            }
        }
        if !app.hide_inspector {
            let x = right + 17.0;
            self.button(
                [x, 77.0, 84.0, 30.0],
                "Objet",
                Action::Inspector(false),
                !app.shading,
            );
            self.button(
                [x + 90.0, 77.0, 114.0, 30.0],
                "Aspect",
                Action::Inspector(true),
                app.shading,
            );
            if app.shading {
                self.appearance(app, world, x)
            } else if let Some(id) = app.editor.selection {
                let snap = app.editor.inspect(world, id).unwrap();
                let t = snap.transform.unwrap();
                self.text(
                    x,
                    116.0,
                    &assets::label(&snap.name.unwrap())
                        .chars()
                        .take(21)
                        .collect::<String>(),
                    INK,
                );
                self.button(
                    [x, 152.0, 88.0, 30.0],
                    if visible(world, id) {
                        "Masquer"
                    } else {
                        "Afficher"
                    },
                    Action::Show(id),
                    false,
                );
                let role = w_role(world, id);
                self.button(
                    [x + 94., 152., 110., 30.],
                    role,
                    Action::CycleRole,
                    role != "Fixe   >",
                );
                for (g, (label, v)) in [("POSITION", t.translation), ("DIMENSIONS", t.scale)]
                    .into_iter()
                    .enumerate()
                {
                    let y = 200.0 + g as f32 * 130.0;
                    self.text(x, y, label, DIM);
                    for (i, value) in [v.x, v.y, v.z].into_iter().enumerate() {
                        let yy = y + 25.0 + i as f32 * 33.0;
                        self.text(x, yy + 5.0, ["X", "Y", "Z"][i], AXES[i]);
                        self.rect([x + 22.0, yy, 108.0, 29.0], BG);
                        self.text(x + 32.0, yy + 5.0, &format!("{value:.2}"), INK);
                        self.button(
                            [x + 136.0, yy, 31.0, 29.0],
                            "-",
                            Action::Step(g, i, -1),
                            false,
                        );
                        self.button(
                            [x + 172.0, yy, 31.0, 29.0],
                            "+",
                            Action::Step(g, i, 1),
                            false,
                        );
                    }
                }
                self.text(x, 460.0, "ROTATION   /   15°", DIM);
                let e = t.rotation.to_euler();
                for (i, a) in [e.x, e.y, e.z].into_iter().enumerate() {
                    let yy = 485.0 + i as f32 * 33.0;
                    self.text(x, yy + 5.0, ["X", "Y", "Z"][i], AXES[i]);
                    self.rect([x + 22.0, yy, 108.0, 29.0], BG);
                    self.text(
                        x + 32.0,
                        yy + 5.0,
                        &format!("{}°", a.to_degrees().round() as i32),
                        INK,
                    );
                    self.button([x + 136.0, yy, 31.0, 29.0], "-", Action::Turn(i, -1), false);
                    self.button([x + 172.0, yy, 31.0, 29.0], "+", Action::Turn(i, 1), false);
                }
                self.button([x, 594.0, 99.0, 32.0], "Cadrer", Action::Frame, false);
                self.button(
                    [x + 105.0, 594.0, 99.0, 32.0],
                    "Dupliquer",
                    Action::Copy,
                    false,
                );
                self.button(
                    [x, 635.0, 204.0, 32.0],
                    if app.confirm == Some(Action::Delete) {
                        "Confirmer la suppression"
                    } else {
                        "Supprimer"
                    },
                    Action::Delete,
                    false,
                );
            } else {
                self.text(x, 119.0, "Aucune sélection", DIM)
            }
        }
        self.button(
            [251.0, 78.0, 163.0, 31.0],
            if app.orbit.perspective {
                "Perspective   ▾"
            } else {
                "Orthographique   ▾"
            },
            Action::View,
            false,
        );
        self.button(
            [421.0, 78.0, 114.0, 31.0],
            "Vol libre",
            Action::Flight,
            app.orbit.fly,
        );
        self.button(
            [251.0, 115.0, 126.0, 29.0],
            "Déplacer au sol",
            Action::MovePointer,
            app.pending == Some(pointer::Mode::Move),
        );
        let brush_on = matches!(app.pending, Some(pointer::Mode::Paint(_)));
        if app.editor.selection.is_some() || brush_on {
            self.button(
                [384.0, 115.0, 151.0, 29.0],
                if brush_on {
                    "Peinture active"
                } else {
                    "Peindre l'aspect"
                },
                Action::PaintPointer,
                brush_on,
            );
        }
        let mode = if app.orbit.fly { "Vol libre" } else { "Orbite" };
        self.text(
            w - 427.0,
            83.0,
            &format!("{mode}   /   x{:.2}", app.orbit.zoom),
            INK,
        );
        if app.shelf {
            self.library(app, w, h)
        }
        self.rect([0.0, h - 40.0, w, 40.0], BG);
        self.text(15.0, h - 30.0, &app.status, 0x89d7cc);
        let help = if app.orbit.fly {
            "Flèches / ZQSD   /   Espace / Ctrl   /   Maj accélère   /   Clic droit pour regarder"
        } else {
            "Clic droit pour tourner     Molette pour zoomer     Clic milieu pour déplacer"
        };
        self.text(w - 625.0, h - 30.0, help, DIM);
    }
}

fn w_role(world: &World, id: Entity) -> &'static str {
    match world.get::<BodyRole>(id).copied().unwrap_or_default() {
        BodyRole::Fixed => "Fixe   >",
        BodyRole::Heavy => "Lourd   >",
        BodyRole::Floating => "Flottant   >",
        BodyRole::Hearth => "Foyer   >",
        BodyRole::Start => "Départ   >",
        BodyRole::Goal => "Arrivée   >",
        BodyRole::Decoration => "Décor   >",
        BodyRole::Npc => "PNJ   >",
        BodyRole::NpcGoal => "But PNJ   >",
        BodyRole::NpcPatrol => "Patrouille PNJ   >",
        BodyRole::Vehicle => "Véhicule",
        BodyRole::Ragdoll => "Mannequin articulé",
        BodyRole::Crate => "Caisse physique   >",
    }
}

pub fn capacity(h: f32) -> usize {
    (((h - 340.0) / 31.0) as usize).min(20)
}

fn contains([x, y, w, h]: [f32; 4], p: Vec3) -> bool {
    p.x >= x && p.y >= y && p.x < x + w && p.y < y + h
}
