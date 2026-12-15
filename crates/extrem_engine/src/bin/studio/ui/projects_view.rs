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
            if b.request.is_some() {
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
                if req.create {
                    "CRÉER LE PROJET"
                } else {
                    "OUVRIR LE PROJET"
                },
                MINT,
            );
            self.text(
                x + 114.,
                y + 193.,
                &format!(
                    "{}     /     {}",
                    req.entry.name, TEMPLATES[req.entry.template]
                ),
                INK,
            );
            self.text(
                x + 114.,
                y + 237.,
                "Enregistrer la scène actuelle avant de changer de projet ?",
                INK,
            );
            self.text(
                x + 114.,
                y + 269.,
                "Les modifications non enregistrées de la scène actuelle seront perdues.",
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
            self.text(left, y + 235., "Scène de départ", DIM);
            for (i, t) in TEMPLATES.iter().enumerate() {
                self.button(
                    [
                        left + (i % 2) as f32 * 187.,
                        y + 268. + (i / 2) as f32 * 48.,
                        176.,
                        39.,
                    ],
                    t,
                    Act(Pick(i)),
                    b.template == i,
                );
            }
            self.button(
                [left, y + 394., 197., 42.],
                "Créer le projet",
                Act(Create),
                true,
            );
            self.rect([x + 419., y + 88., 1., 369.], BOX);
            let col = x + 449.;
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
                self.rect([col, top, 487., 41.], if current { ACTIVE } else { BG });
                self.text(col + 10., top + 11., &entry.name, INK);
                if current {
                    self.text(col + 383., top + 11., "Ouvert", MINT);
                } else {
                    self.button(
                        [col + 371., top + 4., 111., 33.],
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
        if b.error.is_empty() {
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
