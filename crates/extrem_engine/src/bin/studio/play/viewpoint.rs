//! Play camera modes. View switching does not move the physical player.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Follow,
    Eye,
    Survey,
}

impl Mode {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Follow => Self::Eye,
            Self::Eye => Self::Survey,
            Self::Survey => Self::Follow,
        }
    }
}

impl Session {
    pub(crate) fn camera_label(&self) -> &'static str {
        if self.diving {
            "Plongée"
        } else {
            match self.view {
                Mode::Follow => "Troisième personne",
                Mode::Eye => "Première personne",
                Mode::Survey => "Vue d’ensemble",
            }
        }
    }

    pub(crate) fn eye_view(&self) -> bool {
        self.diving || self.view == Mode::Eye
    }

    pub(super) fn show_pilot(&self) -> bool {
        !self.photo && !self.eye_view()
    }

    pub(super) fn pitch_min(&self) -> f32 {
        if self.diving || self.photo || self.view == Mode::Eye {
            -1.4
        } else {
            -0.08
        }
    }

    pub(super) fn update_camera(&mut self, world: &mut World, player: Vec3) {
        self.pitch = self.pitch.max(self.pitch_min());
        let survey = self.view == Mode::Survey && !self.diving;
        let pitch = if survey { 1.22 } else { self.pitch };
        let rotation = Quat::from_euler(-pitch, self.yaw, 0.);
        let translation = if self.diving {
            // Preserve the seated eye height of the existing underwater view.
            player + Vec3::Y * 0.55
        } else if self.eye_view() {
            // The visor centre is 1.49 m above the soles of the authored model.
            player + Vec3::Y * (1.49 - HALF)
        } else {
            let focus = player + Vec3::Y * 0.38;
            let back = rotation.rotate_vec3(Vec3::Z);
            let requested = if survey {
                self.distance * 1.55
            } else {
                self.distance
            };
            let distance = self
                .cover
                .iter()
                .map(|b| b.clip(focus, back, requested))
                .fold(requested, f32::min)
                .clamp(0.24, requested);
            focus + back * distance
        };
        let mut pose = Transform {
            translation,
            rotation,
            scale: Vec3::ONE,
        };
        let angle = if self.close {
            pose = lens::camera([0.; 2]);
            lens::angle()
        } else if self.diving {
            54_f32.to_radians()
        } else if self.eye_view() {
            65_f32.to_radians()
        } else if survey {
            60_f32.to_radians()
        } else {
            54_f32.to_radians()
        };
        world.get_mut::<Transform>(self.sky).unwrap().translation = pose.translation;
        *world.get_mut::<Transform>(self.camera).unwrap() = pose;
        let camera = world.get_mut::<Camera>(self.camera).unwrap();
        if let Projection::Perspective { fov_y_radians, .. } = &mut camera.projection {
            *fov_y_radians = angle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::tests::sample;

    #[test]
    fn modes_switch_at_eye_height_and_update_hud_without_advancing_physics() -> Result<()> {
        let (mut run, mut world) = sample()?;
        let idle = Input::default();
        run.control(Action::Pause);
        run.update(&mut world, &idle, 0., false);
        let before = *world.get::<Transform>(run.player).unwrap();
        let follow = *world.get::<Transform>(run.camera).unwrap();
        let original_heading = run.yaw.to_bits();
        assert_eq!(run.camera_label(), "Troisième personne");
        assert!(run.avatar.all_visible(&world, true));

        let mut ui = ui::Ui::new();
        let size = Vec3::new(1180., 730., 1.);
        ui.simulation(&run, &world, size, Vec3::ZERO, &Slot::default());
        let (x, y) = ui.target(Action::View).ok_or("contrôle de vue absent")?;
        assert_eq!(
            session_action(&idle, ui.hit(Vec3::new(x, y, 0.))),
            Action::View
        );
        run.control(Action::View);
        run.update(&mut world, &idle, 0.1, false);
        let eye = world.get::<Transform>(run.camera).unwrap();
        assert_eq!(
            eye.translation,
            before.translation + Vec3::Y * (1.49 - HALF)
        );
        assert_eq!(eye.rotation, follow.rotation);
        assert!(run.avatar.all_visible(&world, false));
        assert_eq!(run.camera_label(), "Première personne");

        // Photo mode hides the buttons but keeps the framing, and V can exit it.
        let eye = *eye;
        let mut photo = Input::default();
        photo.keys.press(KeyCode::R);
        run.update(&mut world, &photo, 0.1, false);
        assert!(run.photo);
        assert_eq!(world.get::<Transform>(run.camera), Some(&eye));
        let mut shortcut = Input::default();
        shortcut.keys.press(KeyCode::V);
        let action = session_action(&shortcut, None);
        run.control(action);
        assert!(!run.photo);
        shortcut.keys.end_frame();
        shortcut.keys.press(KeyCode::V);
        assert_eq!(session_action(&shortcut, None), Action::Idle);
        run.update(&mut world, &idle, 0.1, false);
        let overhead = world.get::<Transform>(run.camera).unwrap();
        assert!((overhead.rotation.rotate_vec3(Vec3::Z)).y > 0.9);
        assert!(overhead.translation.y > before.translation.y);
        assert_eq!(run.camera_label(), "Vue d’ensemble");
        assert!(run.avatar.all_visible(&world, true));
        assert_eq!(run.yaw.to_bits(), original_heading);
        assert_eq!(run.tick, 0);
        assert_eq!(world.get::<Transform>(run.player), Some(&before));

        run.control(Action::View);
        run.update(&mut world, &idle, 0., false);
        assert_eq!(world.get::<Transform>(run.camera), Some(&follow));
        Ok(())
    }

    #[test]
    fn checkpoint_restores_the_selected_view_and_camera_pose() -> Result<()> {
        let (mut run, mut world) = sample()?;
        run.control(Action::Pause);
        run.control(Action::View);
        run.update(&mut world, &Input::default(), 0., false);
        let eye = *world.get::<Transform>(run.camera).unwrap();
        let mut slot = Slot::default();
        slot.command(Action::SavePoint, &mut run, &mut world);
        assert!(slot.available());

        run.control(Action::View);
        run.update(&mut world, &Input::default(), 0., false);
        assert_eq!(run.view, Mode::Survey);
        slot.command(Action::RestorePoint, &mut run, &mut world);
        assert!(!slot.label().1);
        assert_eq!(run.view, Mode::Eye);
        assert_eq!(world.get::<Transform>(run.camera), Some(&eye));
        assert!(run.avatar.all_visible(&world, false));
        assert_eq!(run.tick, 0);
        Ok(())
    }

    #[test]
    fn survey_respects_roof_clip_and_diving_preserves_the_selected_mode() -> Result<()> {
        let (mut run, mut world) = sample()?;
        let player = world.get::<Transform>(run.player).unwrap().translation;
        run.view = Mode::Survey;
        run.cover.clear();
        run.cover.push(Bounds {
            center: player + Vec3::Y * 1.4,
            half: Vec3::new(6., 0.2, 6.),
            top: player.y + 1.6,
        });
        run.update(&mut world, &Input::default(), 0., false);
        assert!(world.get::<Transform>(run.camera).unwrap().translation.y < player.y + 1.2);
        run.diving = true;
        run.update(&mut world, &Input::default(), 0., false);
        assert_eq!(run.camera_label(), "Plongée");
        assert_eq!(
            world.get::<Transform>(run.camera).unwrap().translation,
            player + Vec3::Y * 0.55
        );
        assert!(run.avatar.all_visible(&world, false));
        run.diving = false;
        run.update(&mut world, &Input::default(), 0., false);
        assert_eq!(run.camera_label(), "Vue d’ensemble");
        assert!(run.avatar.all_visible(&world, true));
        Ok(())
    }
}
