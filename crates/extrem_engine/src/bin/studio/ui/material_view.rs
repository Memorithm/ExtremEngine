use super::*;
use crate::{
    material_editor::{Command, Editor, Kind, PREVIEW},
    material_lab::Channel,
};

const GOLD: u32 = 0xffc880;

impl Ui {
    pub(crate) fn material_editor(&mut self, editor: &Editor, size: Vec3, mouse: Vec3) {
        use Action::Material as Act;
        self.rects.clear();
        self.hits.clear();
        self.mouse = mouse;
        let cover = [0., 0., size.x, size.y];
        self.rect(cover, 0x080e17);
        self.hits.push((cover, Act(Command::Hold)));
        let x = (size.x - 1060.) * 0.5;
        let y = (size.y - 618.) * 0.5;
        self.rect([x, y, 1060., 618.], PANEL);
        self.rect([x, y, 1060., 53.], BG);
        self.rect([x, y, 4., 53.], BLUE);
        self.text(
            x + 24.,
            y + 18.,
            "ATELIER DE MATÉRIAUX     /     GRAPHE",
            INK,
        );
        self.button(
            [x + 920., y + 10., 116., 32.],
            "Fermer",
            Act(Command::Close),
            false,
        );

        self.text(x + 24., y + 71., "AJOUTER", DIM);
        for (i, kind) in [
            Kind::Scalar,
            Kind::Color,
            Kind::Checker,
            Kind::Noise,
            Kind::Mix,
            Kind::Ramp,
            Kind::Normal,
        ]
        .into_iter()
        .enumerate()
        {
            self.button(
                [x + 105. + i as f32 * 128., y + 62., 119., 29.],
                kind.label(),
                Act(Command::Add(kind)),
                false,
            );
        }
        self.rect([x + 22., y + 111., 266., 390.], BG);
        self.rect([x + 302., y + 111., 340., 390.], BG);
        self.rect([x + 656., y + 111., 382., 390.], BG);
        self.text(x + 37., y + 125., "NŒUDS ET CONNEXIONS", INK);
        let picked = editor.selected;
        for (row, index) in editor.visible().enumerate() {
            let top = y + 157. + row as f32 * 36.;
            let kind = Kind::of(&editor.graph.nodes[index]);
            let current = editor.output() == index;
            self.button(
                [x + 36., top, 237., 31.],
                &format!(
                    "#{:02}   {}{}",
                    index,
                    kind.label(),
                    if current { "   / sortie" } else { "" }
                ),
                Act(Command::Select(index)),
                picked == index,
            );
        }
        if editor.page > 0 {
            self.button(
                [x + 36., y + 460., 38., 27.],
                "<",
                Act(Command::Page(-1)),
                false,
            );
        }
        self.text(
            x + 110.,
            y + 466.,
            &format!("{} / {}", editor.page + 1, editor.pages()),
            DIM,
        );
        if editor.page + 1 < editor.pages() {
            self.button(
                [x + 233., y + 460., 38., 27.],
                ">",
                Act(Command::Page(1)),
                false,
            );
        }

        self.text(
            x + 320.,
            y + 125.,
            &format!(
                "#{:02}  {}",
                picked,
                Kind::of(&editor.graph.nodes[picked]).label()
            ),
            INK,
        );
        let fields = editor.fields();
        for (i, (name, field, value)) in fields.iter().enumerate() {
            let top = y + 157. + i as f32 * 36.;
            self.text(x + 320., top + 8., name, DIM);
            self.text(x + 466., top + 8., value, INK);
            self.button(
                [x + 534., top, 37., 29.],
                "-",
                Act(Command::Adjust(*field, -1)),
                false,
            );
            self.button(
                [x + 588., top, 37., 29.],
                "+",
                Act(Command::Adjust(*field, 1)),
                false,
            );
        }
        for (i, (name, node)) in editor.inputs().iter().enumerate() {
            let top = y + 169. + (i + fields.len()) as f32 * 36.;
            self.text(x + 320., top + 8., name, DIM);
            self.button(
                [x + 445., top, 181., 30.],
                &format!("Source #{node:02}"),
                Act(Command::Arm(i)),
                editor.armed == Some(i),
            );
        }
        self.text(
            x + 320.,
            y + 467.,
            if editor.armed.is_some() {
                "Choisissez une source"
            } else {
                "Câbles : source précédente et compatible"
            },
            GOLD,
        );

        self.text(x + 671., y + 125., "APERÇU CUIT", INK);
        let channels = [
            (Channel::Albedo, "Albédo"),
            (Channel::Roughness, "Rug."),
            (Channel::Metallic, "Métal"),
            (Channel::Height, "Hauteur"),
            (Channel::Normal, "Normale"),
        ];
        for (i, (channel, label)) in channels.into_iter().enumerate() {
            self.button(
                [x + 670. + i as f32 * 70., y + 151., 67., 28.],
                label,
                Act(Command::Channel(channel)),
                editor.channel == channel,
            );
        }
        let side = 11.;
        for (index, &[r, g, b, _]) in editor.pixels().iter().enumerate() {
            let color = u32::from_be_bytes([0, r, g, b]);
            let px = x + 709. + (index % PREVIEW) as f32 * side;
            let py = y + 190. + (index / PREVIEW) as f32 * side;
            self.rect([px, py, side, side], color);
        }
        self.button(
            [x + 675., y + 462., 340., 29.],
            "Relier le nœud sélectionné à cette carte",
            Act(Command::Output),
            false,
        );

        self.rect([x, y + 520., 1060., 98.], BG);
        let status: String = editor.status.chars().take(105).collect();
        self.text(
            x + 24.,
            y + 535.,
            &status,
            if status.starts_with("Refus") {
                GOLD
            } else {
                INK
            },
        );
        if editor.can_undo() {
            self.button(
                [x + 24., y + 568., 113., 33.],
                "Annuler",
                Act(Command::Undo),
                false,
            );
        }
        self.button(
            [x + 266., y + 568., 242., 33.],
            "Appliquer à la sélection",
            Act(Command::Apply),
            false,
        );
        self.button(
            [x + 530., y + 568., 213., 33.],
            "Rouvrir dernière version",
            Act(Command::Restore),
            false,
        );
        self.button(
            [x + 760., y + 568., 276., 33.],
            "Enregistrer nouvelle version",
            Act(Command::Save),
            true,
        );
    }
}
