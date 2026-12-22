use super::*;
use play::{GRAVITIES, Session};
const MINT: u32 = 0x5ce8c0;
const AMBER: u32 = 0xffc167;
const SKY: u32 = 0x71bcff;
impl Ui {
    fn glass(&mut self, box_: [f32; 4]) {
        self.rect(box_, 0x0f1723);
        self.rects.last_mut().unwrap().rgba[3] = 232;
    }
    fn meter(&mut self, x: f32, y: f32, amount: f32, color: u32) {
        self.rect([x, y, 180., 3.], 0x344354);
        if amount > 0. {
            self.rect([x, y, 180. * amount.min(1.), 3.], color)
        }
    }
    fn atmosphere(&mut self, s: &Session, left: f32) {
        use extrem_physics::climate::{Regime::*, Season::*};
        use play::sky::Control as C;
        self.glass([left, 83., 224., 624.]);
        self.rect([left, 83., 224., 2.], SKY);
        let x = left + 15.;
        let a = &s.climate.sky;
        let f = s.climate.front();
        let m = a.clock.minutes();
        self.button(
            [x, 97., 94., 30.],
            "Climat",
            Action::Sky(C::Enable),
            a.enabled,
        );
        self.button(
            [x + 100., 97., 94., 30.],
            "Physique",
            Action::Sky(C::Physical),
            a.enabled && a.physical,
        );
        for (i, (label, control, on)) in [
            ("Aube", C::SetHour(7), false),
            ("Midi", C::SetHour(12), false),
            ("Soir", C::SetHour(17), false),
            ("Nuit", C::SetHour(20), false),
            ("Horloge", C::Clock, a.clock.running),
            ("Cycle", C::Year, a.clock.seasons),
            ("Printemps", C::Season(Spring), a.clock.season == Spring),
            ("Été", C::Season(Summer), a.clock.season == Summer),
            ("Automne", C::Season(Autumn), a.clock.season == Autumn),
            ("Hiver", C::Season(Winter), a.clock.season == Winter),
            ("Local", C::Regime(Local), f.regime == Local),
            ("Tempête", C::Regime(Storm), f.regime == Storm),
            ("Cyclone", C::Regime(Cyclone), f.regime == Cyclone),
            ("Sécheresse", C::Regime(Drought), f.regime == Drought),
            ("Rayons", C::Shafts, a.shafts),
            ("Éclairs", C::Lightning, a.lightning),
            ("Nuages 3D", C::Clouds, a.physical && a.clouds),
            ("Brouillard", C::Mist, a.mist),
        ]
        .into_iter()
        .enumerate()
        {
            let y = [172., 206., 240., 299., 333., 393., 427., 545., 579.][i / 2];
            self.button(
                [x + 100. * (i % 2) as f32, y, 94., 29.],
                label,
                Action::Sky(control),
                on && a.enabled,
            );
        }
        self.text(x, 275., "SAISONS", SKY);
        self.text(x, 369., "MÉTÉO", SKY);
        let kind = if a.freezing() { "Neige" } else { "Pluie" };
        for (y, label, minus, plus) in [
            (
                134.,
                format!("Heure  {:02}:{:02}", m / 60, m % 60),
                Action::Sky(C::Time(-15)),
                Action::Sky(C::Time(15)),
            ),
            (
                466.,
                format!("{}   {} / 3", kind, f.precipitation),
                Action::Weather(1, -1),
                Action::Weather(1, 1),
            ),
            (
                505.,
                format!("Brume   {} %", a.fog * 20),
                Action::Sky(C::Fog(-1)),
                Action::Sky(C::Fog(1)),
            ),
        ] {
            self.text(x, y + 5., &label, INK);
            self.button([x + 123., y, 32., 30.], "-", minus, false);
            self.button([x + 162., y, 32., 30.], "+", plus, false);
        }
        self.text(
            x,
            622.,
            &format!("Humidité du sol   {:.0} %", a.ground.moisture * 100.),
            DIM,
        );
        self.meter(x, 645., a.ground.moisture, MINT);
        self.text(
            x,
            655.,
            &format!("Enneigement   {:.0} %", a.ground.snow * 100.),
            DIM,
        );
        self.meter(x, 680., a.ground.snow, SKY);
    }
    pub fn simulation(
        &mut self,
        s: &Session,
        world: &World,
        size: Vec3,
        mouse: Vec3,
        point: &play::Slot,
    ) {
        self.rects.clear();
        self.hits.clear();
        self.mouse = mouse;
        if s.photo {
            return;
        }
        let (w, h) = (size.x, size.y);
        if s.has_goal() {
            self.glass([17., 73., 250., 31.]);
            self.text(
                28.,
                80.,
                if s.goal_reached {
                    "ARRIVÉE ATTEINTE"
                } else {
                    "OBJECTIF : REJOINDRE LA BALISE"
                },
                MINT,
            );
        }
        if s.npc_fault {
            self.glass([17., 108., 265., 31.]);
            self.text(28., 115., "PNJ : SIMULATION ARRÊTÉE", AMBER);
        }
        if let Some(message) = s.physical_hint() {
            self.glass([17., 143., 470., 31.]);
            self.text(28., 150., message, MINT);
        }
        let tone = if s.paused { AMBER } else { MINT };
        for (a, b, color) in s.navigation_lines(world, size) {
            self.line(a, b, color, 2.);
        }
        let bones = s.bone_lines(world, size);
        for &(a, b) in &bones {
            if (a - b).length() <= 480. {
                self.line(a, b, 0x0b1524, 5.);
                self.line(a, b, MINT, 2.);
            }
        }
        for (a, b) in bones {
            for p in [a, b] {
                self.rect([p.x - 4., p.y - 4., 8., 8.], 0x0b1524);
                self.rect([p.x - 2.5, p.y - 2.5, 5., 5.], AMBER);
            }
        }
        self.rect([0., 0., w, 60.], BG);
        self.rect([0., 59., w, 1.], tone);
        for i in 0..3 {
            self.rect(
                [
                    20.,
                    16. + i as f32 * 10.,
                    if i == 1 { 16. } else { 25. },
                    6.,
                ],
                SKY,
            );
        }
        self.text(59., 20., "EXTREM  /  STUDIO 14", INK);
        self.rect([241., 16., 1., 28.], BOX);
        self.rect([264., 25., 9., 9.], tone);
        self.text(
            284.,
            20.,
            if s.paused { "EN PAUSE" } else { "EN JEU" },
            tone,
        );
        let t = s.tick / 120;
        self.text(
            390.,
            20.,
            &format!(
                "{:02}:{:02}.{:02}",
                t / 60,
                t % 60,
                s.tick % 120 * 100 / 120
            ),
            INK,
        );
        let mid = w * 0.5;
        self.button(
            [mid - 92., 13., 114., 34.],
            if s.paused {
                "Reprendre  P"
            } else {
                "Pause   P"
            },
            Action::Pause,
            false,
        );
        if s.paused {
            self.button(
                [mid + 28., 13., 101., 34.],
                "Pas suivant",
                Action::NextFrame,
                false,
            )
        } else {
            self.text(mid + 36., 20., "Pas   1/120 s", DIM);
        }
        self.button(
            [w - 367., 13., 87., 34.],
            "Climat",
            Action::Sky(play::sky::Control::Panel),
            s.panel && s.climate.sky.open,
        );
        self.button(
            [w - 270., 13., 115., 34.],
            "Paramètres",
            Action::Weather(5, 1),
            s.panel,
        );
        let stop = [w - 148., 13., 130., 34.];
        self.rect(
            stop,
            if contains(stop, mouse) {
                0x75404a
            } else {
                0x432832
            },
        );
        self.rect([w - 135., 25., 10., 10.], 0xff8a91);
        self.text(w - 116., 20., "Stop   Échap", 0xffc3bc);
        self.hits.push((stop, Action::Stop));
        self.button(
            [mid - 122., 73., 244., 34.],
            &format!("Vue [V] : {}", s.camera_label()),
            Action::View,
            s.eye_view(),
        );
        if s.has_navigation() {
            self.button(
                [mid + 132., 73., 164., 34.],
                "Navigation PNJ",
                Action::NavigationOverlay,
                s.navigation_overlay,
            );
            if s.navigation_overlay {
                self.text(mid + 132., 116., "Vert : maillage", MINT);
                self.text(mid + 132., 137., "Orange : limites", AMBER);
                self.text(mid + 132., 158., "Bleu : trajet initial", SKY);
            }
        }
        if s.eye_view() {
            let center = h * 0.5;
            self.rect([mid - 6., center - 1., 12., 2.], INK);
            self.rect([mid - 1., center - 6., 2., 12.], INK);
        }
        if s.panel {
            let area = [20., 83., 216., 185.];
            self.glass(area);
            self.rect([20., 83., 3., 185.], tone);
            let x = 39.;
            if s.climate.sky.open {
                use play::sky::Control as C;
                let sky = &s.climate.sky;
                let phase = [
                    "Nouvelle",
                    "Croissant +",
                    "Quartier +",
                    "Gibbeuse +",
                    "Pleine",
                    "Gibbeuse -",
                    "Quartier -",
                    "Croissant -",
                ][sky.phase as usize];
                self.text(
                    x,
                    95.,
                    &format!("LUNE    {:.0} %", 100. * sky.fraction()),
                    SKY,
                );
                self.text(x, 129., phase, INK);
                for (offset, label, delta) in [(111., "-", -1), (148., "+", 1)] {
                    self.button(
                        [x + offset, 122., 32., 30.],
                        label,
                        Action::Sky(C::Phase(delta)),
                        false,
                    );
                }
                self.button(
                    [x, 161., 86., 30.],
                    "Auto",
                    Action::Sky(C::LunarCycle),
                    sky.enabled && sky.lunar_cycle,
                );
                self.button(
                    [x + 93., 161., 87., 30.],
                    "Étoiles",
                    Action::Sky(C::Stars),
                    sky.enabled && sky.stars,
                );
                self.button(
                    [x, 199., 180., 30.],
                    "Reflets des astres",
                    Action::Sky(C::Glints),
                    sky.enabled && sky.glints,
                );
                self.text(x, 236., "R    Vue photo", DIM);
            } else {
                self.text(x, 98., "PILOTE", DIM);
                self.button(
                    [120., 91., 101., 32.],
                    "Squelette",
                    Action::Skeleton,
                    s.skeleton,
                );
                self.text(x, 127., s.movement(), tone);
                self.text(x + 107., 127., &format!("{:.1} m/s", s.speed), INK);
                self.meter(x, 154., s.speed / 5.6, tone);
                self.text(
                    x,
                    170.,
                    if s.swimming { "Immersion" } else { "Hauteur" },
                    DIM,
                );
                self.text(
                    x + 100.,
                    170.,
                    &format!("{:.2} m", if s.swimming { s.depth } else { s.height }),
                    INK,
                );
                self.text(x, 201., "Corps actifs", DIM);
                self.text(x + 144., 201., &s.contact.simulated_bodies.to_string(), INK);
                self.text(x, 230., "Contacts", DIM);
                self.text(
                    x + 144.,
                    230.,
                    &(s.contact.contacts_with_bodies + s.contact.contacts_with_ground).to_string(),
                    INK,
                );
            }
            let climate = &s.climate;
            if climate.pool.is_some() {
                self.glass([20., 284., 216., 161.]);
                self.rect([20., 284., 216., 2.], MINT);
                self.text(36., 300., "SURFACE DU BASSIN", MINT);
                self.button(
                    [36., 330., 105., 32.],
                    "Réfraction",
                    Action::Weather(8, 1),
                    climate.refraction,
                );
                self.button(
                    [147., 330., 73., 32.],
                    "Écume",
                    Action::Weather(9, 1),
                    climate.foam,
                );
                self.text(36., 378., "Turbidité", DIM);
                self.text(36., 400., &format!("{} %", climate.turbidity), INK);
                self.button([147., 384., 32., 32.], "-", Action::Weather(10, -1), false);
                self.button([188., 384., 32., 32.], "+", Action::Weather(10, 1), false);
                self.meter(36., 428., climate.turbidity as f32 / 100., MINT);
            }
            let y = if climate.pool.is_some() { 461. } else { 284. };
            self.glass([20., y, 216., 92.]);
            self.rect([20., y, 216., 2.], SKY);
            self.text(36., y + 13., "LUMIÈRE ET VENT", SKY);
            self.button(
                [36., y + 43., 91., 32.],
                "Rebond",
                Action::Weather(11, 1),
                s.bounce,
            );
            self.button(
                [133., y + 43., 87., 32.],
                "Brise",
                Action::Weather(12, 1),
                s.sway,
            );
            let y = y + 108.;
            self.glass([20., y, 216., 90.]);
            self.rect([20., y, 216., 2.], SKY);
            self.button(
                [36., y + 14., 184., 32.],
                "Sol mouillé",
                Action::Weather(13, 1),
                climate.show_film,
            );
            let surface = if !s.grounded || s.swimming {
                "Hors sol".into()
            } else if climate.sheltered {
                "Sol à l'abri".into()
            } else {
                format!("Au sol    {:.2} mm", climate.underfoot)
            };
            self.text(37., y + 56., &surface, INK);
            if climate.sky.open {
                self.atmosphere(s, w - 244.);
            } else {
                let x = w - 244.;
                self.glass([x, 83., 224., 590.]);
                self.rect([x, 83., 224., 2.], SKY);
                let x = x + 17.;
                self.text(x, 100., "ENVIRONNEMENT", SKY);
                for (i, (label, value)) in [
                    ("Gravité", format!("{:.2} m/s²", GRAVITIES[s.gravity])),
                    (
                        if climate.sky.freezing() {
                            "Neige"
                        } else {
                            "Pluie"
                        },
                        format!("Niveau {} / 3", climate.front().precipitation),
                    ),
                    (
                        "Vent",
                        if climate.sky.enabled
                            && climate.sky.regime != extrem_physics::climate::Regime::Local
                        {
                            "Auto".into()
                        } else {
                            format!("{:+.1} m/s", climate.wind as f32 * 0.5)
                        },
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 135. + i as f32 * 58.;
                    self.text(x, y, label, DIM);
                    self.text(x, y + 21., &value, INK);
                    self.button(
                        [x + 118., y + 6., 32., 32.],
                        "-",
                        Action::Weather(i, -1),
                        false,
                    );
                    self.button(
                        [x + 157., y + 6., 32., 32.],
                        "+",
                        Action::Weather(i, 1),
                        false,
                    );
                }
                self.rect([x, 310., 189., 1.], 0x374155);
                self.text(x, 326., "EAU", SKY);
                self.text(
                    x,
                    349.,
                    &if climate.pool.is_some() {
                        format!("{} impacts de pluie", climate.hits)
                    } else {
                        "Aucun bassin".to_string()
                    },
                    INK,
                );
                self.button(
                    [x, 389., 87., 32.],
                    "Feu",
                    Action::Weather(3, 1),
                    climate.fire,
                );
                self.button(
                    [x + 94., 389., 95., 32.],
                    "Gaz",
                    Action::Weather(4, 1),
                    climate.gas,
                );
                self.text(
                    x,
                    439.,
                    &format!("Flamme     {:.0} %", climate.heat * 100.),
                    AMBER,
                );
                self.meter(x, 464., climate.heat, AMBER);
                self.text(
                    x,
                    481.,
                    &format!("Gaz     {} particules", climate.gas_count),
                    DIM,
                );
                self.meter(x, 509., climate.gas_count as f32 / 116., SKY);
                self.rect([x, 528., 189., 1.], 0x374155);
                self.text(x, 540., "RENDU", SKY);
                self.button(
                    [x, 571., 87., 32.],
                    "Reflets",
                    Action::Weather(6, 1),
                    climate.reflections,
                );
                self.button(
                    [x + 94., 571., 95., 32.],
                    "Volume",
                    Action::Weather(7, 1),
                    climate.volumetric,
                );
                self.text(
                    x,
                    619.,
                    &format!("Humidité ext.   {:.0} %", climate.wetness * 100.),
                    DIM,
                );
                self.meter(x, 645., climate.wetness, SKY);
            }
        }
        self.rect([0., h - 45., w, 45.], BG);
        self.button([18., h - 38., 114., 31.], "Relâcher", Action::Again, false);
        self.button(
            [140., h - 38., 89., 31.],
            "Usure",
            Action::Wear,
            s.airborne.show_wear,
        );
        self.button(
            [237., h - 38., 112., 31.],
            "Poussière",
            Action::Dust,
            s.airborne.show_wind,
        );
        if s.paused {
            self.button(
                [365., h - 38., 139., 31.],
                "Mémoriser",
                Action::SavePoint,
                false,
            );
            if point.available() {
                self.button(
                    [512., h - 38., 139., 31.],
                    "Restaurer",
                    Action::RestorePoint,
                    false,
                );
            }
            let (label, error) = point.label();
            self.text(667., h - 32., &label, if error { AMBER } else { MINT });
        } else {
            self.text(
                368.,
                h - 32.,
                &format!(
                    "Sol  {}    Eau  {}    Grains  {}    Traces  {}",
                    s.impacts.landed,
                    s.impacts.water,
                    s.airborne.count(),
                    s.print_count()
                ),
                SKY,
            );
            let hint = if s.swimming {
                "Ctrl   Plonger     Espace   Remonter"
            } else {
                "ZQSD   Marcher     R   Vue photo"
            };
            self.text(w - 486., h - 32., hint, INK);
        }
        let note = if s.missed > 0 {
            format!("{} trames limitées", s.missed)
        } else {
            format!(
                "{} {}",
                s.climate.drops,
                if s.climate.sky.freezing() {
                    "flocons"
                } else {
                    "gouttes"
                }
            )
        };
        self.text(
            w - 187.,
            h - 32.,
            &note,
            if s.missed > 0 { AMBER } else { DIM },
        );
    }
}
