use super::*;
use crate::projects::{Browser, Command, ROWS, TEMPLATES};

const MINT: u32 = 0x65e3b4;
const WARN: u32 = 0xffbc8b;

impl Ui {
    pub(crate) fn edit(
        &mut self,
        studio: &Studio,
        world: &World,
        size: Vec3,
        mouse: Vec3,
        manager: &projects::Manager,
    ) {
        if let Some(b) = &manager.browser {
            self.projects(
                b,
                studio.project.as_ref().map(|e| e.name.as_str()),
                size,
                mouse,
            );
        } else {
            self.paint(studio, world, size, mouse);
        }
    }

    pub(crate) fn projects(&mut self, b: &Browser, active: Option<&str>, size: Vec3, mouse: Vec3) {
        use Action::Projects as Act;
        use Command::*;
        use projects::Source;
        self.rects.clear();
        self.hits.clear();
        self.mouse = mouse;
        let cover = [0., 0., size.x, size.y];
        self.rect(cover, 0x080d16);
        self.rects.last_mut().unwrap().rgba[3] = 221;
        self.hits.push((cover, Action::Idle));
        let x = (size.x - 960.) * 0.5;
        let y = (size.y - 552.) * 0.5;
        self.rect([x, y, 960., 552.], PANEL);
        self.rect([x, y, 960., 65.], BG);
        self.rect([x, y, 5., 65.], MINT);
        self.text(x + 26., y + 23., "EXTREM STUDIO    /    PROJETS", INK);
        self.text(
            x + 331.,
            y + 23.,
            &format!("Actif    /    {}", active.unwrap_or("Scène de départ")),
            DIM,
        );
        self.button(
            [x + 830., y + 15., 106., 35.],
            if b.request.is_some() || b.history.is_some() {
                "Retour"
            } else {
                "Fermer"
            },
            Act(Back),
            false,
        );
        if let Some(req) = &b.request {
            self.rect([x + 85., y + 127., 790., 272.], BG);
            self.rect([x + 85., y + 127., 790., 3.], BLUE);
            self.text(
                x + 114.,
                y + 157.,
                &match &req.source {
                    Source::Template(_) => "CRÉER LE PROJET".into(),
                    Source::Latest => "OUVRIR LE PROJET".into(),
                    Source::Recovery {
                        revision, number, ..
                    } => format!(
                        "RESTAURER UNE COPIE     /     V{number}     /     {}",
                        revision.date()
                    ),
                },
                MINT,
            );
            self.text(
                x + 114.,
                y + 193.,
                &match &req.source {
                    Source::Template(options) => format!(
                        "{}   /   {}   /   {}",
                        req.entry.name,
                        TEMPLATES[req.entry.template],
                        options.scenario.label()
                    ),
                    _ => format!(
                        "{}     /     {}",
                        req.entry.name, TEMPLATES[req.entry.template]
                    ),
                },
                INK,
            );
            self.text(
                x + 114.,
                y + 237.,
                if matches!(req.source, Source::Recovery { .. }) {
                    "Enregistrer la scène actuelle avant de restaurer cette version ?"
                } else {
                    "Enregistrer la scène actuelle avant de changer de projet ?"
                },
                INK,
            );
            self.text(
                x + 114.,
                y + 269.,
                if matches!(req.source,Source::Recovery{..}) {
                    "La copie deviendra la dernière version. Les sauvegardes existantes seront conservées."
                } else {"Les modifications non enregistrées de la scène actuelle seront perdues."},
                DIM,
            );
            self.button(
                [x + 114., y + 322., 236., 41.],
                "Enregistrer et continuer",
                Act(Commit(true)),
                true,
            );
            self.button(
                [x + 366., y + 322., 254., 41.],
                "Continuer sans enregistrer",
                Act(Commit(false)),
                false,
            );
            self.button([x + 723., y + 322., 122., 41.], "Annuler", Act(Back), false);
        } else if let Some(h) = &b.history {
            let left = x + 26.;
            self.text(
                left,
                y + 90.,
                &format!(
                    "VERSIONS    /    {}    /    {}",
                    h.entry.name,
                    h.items.len()
                ),
                MINT,
            );
            self.button(
                [x + 809., y + 81., 127., 34.],
                "Actualiser",
                Act(Refresh),
                false,
            );
            if h.items.is_empty() {
                self.text(left, y + 166., "Aucune version enregistrée.", DIM);
            }
            for (i, item) in h.items.iter().enumerate().skip(h.page * ROWS).take(ROWS) {
                let top = y + 134. + (i % ROWS) as f32 * 47.;
                self.rect([left, top, 908., 41.], if i == 0 { ACTIVE } else { BG });
                self.text(
                    left + 13.,
                    top + 11.,
                    &format!("V{}", h.items.len() - i),
                    INK,
                );
                self.text(left + 136., top + 11., &item.date(), INK);
                if i == 0 {
                    self.text(left + 466., top + 11., "Dernière version", MINT);
                }
                self.button(
                    [left + 701., top + 4., 202., 33.],
                    "Restaurer une copie",
                    Act(Restore(i)),
                    false,
                );
            }
            let pages = h.items.len().div_ceil(ROWS).max(1);
            if h.page > 0 {
                self.button(
                    [left, y + 423., 122., 35.],
                    "Précédent",
                    Act(Page(-1)),
                    false,
                );
            }
            self.text(
                left + 420.,
                y + 431.,
                &format!("{}   /   {}", h.page + 1, pages),
                DIM,
            );
            if h.page + 1 < pages {
                self.button(
                    [left + 791., y + 423., 116., 35.],
                    "Suivant",
                    Act(Page(1)),
                    false,
                );
            }
        } else {
            let left = x + 27.;
            self.text(left, y + 90., "NOUVEAU PROJET", MINT);
            self.text(left, y + 134., "Nom du projet     /    24 caractères", DIM);
            self.rect([left, y + 165., 363., 42.], BG);
            self.rect([left, y + 205., 363., 2.], BLUE);
            if b.name.is_empty() {
                self.text(left + 12., y + 177., "Tapez un nom au clavier", DIM);
            } else {
                self.text(left + 12., y + 177., &format!("{}|", b.name), INK);
            }
            self.text(left, y + 235., "Choisissez votre monde", DIM);
            for (order, i) in [4, 5, 6, 7, 11, 12, 8, 9, 10, 0, 1, 2, 3]
                .into_iter()
                .enumerate()
            {
                self.button(
                    [
                        left + (order % 3) as f32 * 124.,
                        y + 253. + (order / 3) as f32 * 29.,
                        115.,
                        25.,
                    ],
                    TEMPLATES[i],
                    Act(Pick(i)),
                    b.template == i,
                );
            }
            if starter::landscape(b.template) || underground::preset(b.template) {
                self.text(
                    left,
                    y + 409.,
                    &format!("Graine {:04}", b.terrain.seed),
                    INK,
                );
                self.button(
                    [left + 122., y + 402., 32., 26.],
                    "-",
                    Act(TerrainSeed(-1)),
                    false,
                );
                self.button(
                    [left + 162., y + 402., 32., 26.],
                    "+",
                    Act(TerrainSeed(1)),
                    false,
                );
                if starter::landscape(b.template) {
                    self.button(
                        [left + 222., y + 402., 141., 26.],
                        &format!("Relief : {}", b.terrain.label()),
                        Act(TerrainRelief),
                        false,
                    );
                } else {
                    self.button(
                        [left + 222., y + 402., 141., 26.],
                        &format!("Passage : {}", b.underground.label()),
                        Act(UndergroundWidth),
                        false,
                    );
                }
            }
            self.button(
                [left, y + 439., 197., 34.],
                "Créer le projet",
                Act(Create),
                true,
            );
            if b.template >= 4 {
                self.button(
                    [left + 205., y + 439., 158., 34.],
                    b.scenario.label(),
                    Act(Scenario),
                    false,
                );
            }
            self.rect([x + 419., y + 88., 1., 369.], BOX);
            let col = x + 433.;
            self.text(
                col,
                y + 90.,
                &format!("MES PROJETS    /    {}", b.entries.len()),
                INK,
            );
            self.button(
                [x + 809., y + 81., 127., 34.],
                "Actualiser",
                Act(Refresh),
                false,
            );
            if b.entries.is_empty() {
                self.text(col, y + 169., "Aucun projet enregistré ici.", DIM);
                self.text(col, y + 203., "Choisissez une scène pour commencer.", DIM);
            }
            for (i, entry) in b.entries.iter().enumerate().skip(b.page * ROWS).take(ROWS) {
                let top = y + 134. + (i % ROWS) as f32 * 47.;
                let current = active == Some(entry.name.as_str());
                self.rect([col, top, 504., 41.], if current { ACTIVE } else { BG });
                self.text(col + 7., top + 11., &entry.name, INK);
                self.button(
                    [col + 346., top + 4., 84., 33.],
                    "Versions",
                    Act(Versions(i)),
                    false,
                );
                if current {
                    self.text(col + 439., top + 11., "Ouvert", MINT);
                } else {
                    self.button(
                        [col + 434., top + 4., 68., 33.],
                        "Ouvrir",
                        Act(Open(i)),
                        false,
                    );
                }
            }
            let pages = b.entries.len().div_ceil(ROWS).max(1);
            if b.page > 0 {
                self.button(
                    [col, y + 423., 122., 35.],
                    "Précédent",
                    Act(Page(-1)),
                    false,
                );
            }
            self.text(
                col + 195.,
                y + 431.,
                &format!("{}   /   {}", b.page + 1, pages),
                DIM,
            );
            if b.page + 1 < pages {
                self.button(
                    [col + 371., y + 423., 116., 35.],
                    "Suivant",
                    Act(Page(1)),
                    false,
                );
            }
        }
        self.rect([x, y + 482., 960., 70.], BG);
        if b.error.is_empty() && b.history.is_some() {
            self.text(x+26.,y+508.,"Une restauration crée une nouvelle version. Les ressources d'origine doivent toujours être disponibles.",DIM);
        } else if b.error.is_empty() {
            self.text(
                x + 26.,
                y + 508.,
                "Dossier personnel   /   ExtremStudio   /   Projets",
                DIM,
            );
        } else {
            self.text(x + 26., y + 508., &b.error, WARN);
        }
    }

    pub(crate) fn target(&self, action: Action) -> Option<(f32, f32)> {
        self.hits
            .iter()
            .find(|(_, a)| *a == action)
            .map(|([x, y, w, h], _)| (x + w * 0.5, y + h * 0.5))
    }
}
