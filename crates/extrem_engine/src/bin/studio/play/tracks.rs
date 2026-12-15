//! Contact-driven tracks. Advance on physics steps, never on a render call.
use super::*;
use extrem_gpu::{ContactKind, ParticleKind, SurfaceContact};
use extrem_physics::impact::Response;
const LIMIT: usize = 24;

#[derive(Clone, Default)]
pub(super) struct Tracks {
    prints: Vec<SurfaceContact>,
    distance: f32,
    left: bool,
    in_water: bool,
    damp: f32,
    pub total: u64,
}
impl Tracks {
    fn decay(&mut self, c: &Climate) {
        let front = c.front();
        self.damp = (self.damp - STEP * 0.095).max(0.);
        self.prints.retain_mut(|m| {
            let film = c.film.sample(m.center).unwrap_or_default();
            let speed = front.wind_at(vec(m.center)).length();
            let rate = match m.kind {
                ContactKind::WetSole => 0.17 + speed * 0.009,
                ContactKind::Snow => {
                    if c.sky.ground.snow < 0.03 {
                        3.
                    } else {
                        0.016 + front.precipitation as f32 * 0.09
                    }
                }
                _ => 0.008 + 0.002 * speed + 0.55 * film,
            };
            m.strength -= STEP * rate;
            m.strength > 0.
        });
    }
    fn record(&mut self, point: Vec3, axis: Vec3, kind: ContactKind, strength: f32) {
        if self.prints.len() == LIMIT {
            self.prints.remove(0);
        }
        self.total = self.total.saturating_add(1);
        self.prints.push(SurfaceContact {
            center: xyz(point),
            half: [0.117, 0.205],
            axis: [axis.x, axis.z],
            strength,
            kind,
        });
    }
}
impl Session {
    pub fn print_count(&self) -> u64 {
        self.tracks.total
    }
    pub(super) fn footfalls(&mut self, old: Vec3, p: Vec3, was_grounded: bool, down: f32) {
        let t = &mut self.tracks;
        let c = &mut self.climate;
        t.decay(c);
        let mut delta = p - old;
        delta.y = 0.;
        let stride = delta.length();
        let bottom = p - Vec3::Y * HALF;
        let water = c.pool.as_ref().and_then(|pool| {
            let (u, v) = pool.coords(p)?;
            Some((u, v, pool.center.y + pool.field.height(u, v)?))
        });
        let submerged = water
            .is_some_and(|(_, _, level)| bottom.y < level + if t.in_water { 0.055 } else { 0. });
        let entering = submerged && !t.in_water;
        t.in_water = submerged;
        if submerged {
            let (u, v, level) = water.unwrap();
            t.damp = 1.;
            let pool = c.pool.as_mut().unwrap();
            let center = Vec3::new(p.x, level, p.z);
            if entering && (down > 0.6 || stride > 0.005) {
                let strength = (0.12 + down.max(0.) * 0.11 + stride * 3.).min(1.);
                let radius = 0.17 + 0.13 * strength;
                pool.field.impact_disk(u, v, radius, 1.9 * strength);
                self.impacts.splash(
                    center,
                    Response {
                        speed: strength * 2.,
                        strength,
                        radius,
                    },
                );
            }
            if self.speed > 0.05 && self.tick.is_multiple_of(6) {
                pool.field.impact(u, v, 1.85);
            }
            if stride > 0. && self.grounded {
                t.distance += stride;
                if t.distance > 0.79 {
                    t.distance = 0.;
                    self.impacts.kick(center, ParticleKind::Splash, 0.16);
                }
            }
            return;
        }
        if !self.grounded || self.swimming {
            t.distance = 0.;
            return;
        }
        let landing = !was_grounded && down > 1.0;
        t.distance += stride;
        if !landing && t.distance < 0.84 {
            return;
        }
        t.distance = 0.;
        let axis = if stride > 0.00001 {
            delta * (1. / stride)
        } else {
            Quat::from_axis_angle(Vec3::Y, self.avatar.facing).rotate_vec3(Vec3::Z * -1.)
        };
        let side = Vec3::new(-axis.z, 0., axis.x);
        let energy = (0.09 + stride * 3.1 + down.max(0.) * 0.048).min(0.61);
        for _ in 0..if landing { 2 } else { 1 } {
            t.left = !t.left;
            let at = bottom + side * (if t.left { -0.13 } else { 0.13 });
            if !self
                .cover
                .iter()
                .any(|b| b.contains(at) && (b.top - at.y).abs() < 0.008)
            {
                continue;
            }
            let film = c.film.sample(xyz(at)).unwrap_or_default();
            let soft = self.airborne.is_soil(at);
            let snow = c.sky.enabled
                && c.sky.ground.snow > 0.03
                && !self
                    .cover
                    .iter()
                    .any(|b| b.contains(at) && b.top > at.y + 0.05);
            if film > 0.04 {
                t.damp = 1.;
                c.film.impact(xyz(at));
                self.impacts.kick(at, ParticleKind::Splash, energy);
            }
            if snow {
                t.record(
                    at,
                    axis,
                    ContactKind::Snow,
                    (c.sky.ground.snow * 5.).min(1.),
                );
                self.impacts.kick(at, ParticleKind::Snow, energy);
            } else if soft {
                t.record(at, axis, ContactKind::Sole, (0.78 + energy).min(1.));
                if film < 0.02
                    && c.front().precipitation == 0
                    && (!c.sky.enabled || c.sky.ground.moisture < 0.65)
                {
                    self.impacts.kick(at, ParticleKind::Sand, energy);
                    self.impacts.kick(at, ParticleKind::Dust, energy * 0.66);
                }
            } else if t.damp > 0.08 && film <= 0.04 {
                t.record(at, axis, ContactKind::WetSole, t.damp);
                t.damp *= 0.71;
            }
        }
    }

    pub fn contacts(&self, w: &World) -> Vec<SurfaceContact> {
        let mut result = Vec::with_capacity(40);
        let mut contact = |p: Vec3, h: Vec3, strength| {
            result.push(SurfaceContact {
                center: xyz(p - Vec3::Y * h.y),
                half: [h.x, h.z],
                axis: [0., -1.],
                strength,
                kind: ContactKind::Shadow,
            })
        };
        if !self.photo && !self.diving {
            contact(
                w.get::<Transform>(self.player).unwrap().translation,
                Vec3::new(0.22, HALF, 0.16),
                0.50,
            );
        }
        for prop in self.props.iter().take(15) {
            contact(
                w.get::<Transform>(prop.id).unwrap().translation,
                prop.half,
                0.62,
            );
        }
        if self.airborne.show_wear && !self.hide_prints {
            result.extend_from_slice(&self.tracks.prints);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn workshop() -> Result<(Session, World)> {
        let mut w = World::new();
        let scene = model::workshop(&mut w)?;
        let studio = Studio::install(&mut w, scene, PathBuf::new())?;
        studio.sync_lighting(&mut w)?;
        let (mut run, w) = Session::start(&studio, &w)?;
        run.workshop();
        Ok((run, w))
    }
    #[test]
    fn jump_leaves_two_soles_and_rest_does_not_repeat() -> Result<()> {
        let (mut run, mut w) = workshop()?;
        w.get_mut::<Transform>(run.player).unwrap().translation = Vec3::new(-3.7, 0.96 + HALF, 4.);
        for _ in 0..15 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert_eq!(run.print_count(), 0);
        let mut jump = Input::default();
        jump.keys.press(KeyCode::Space);
        run.update(&mut w, &jump, STEP, false);
        assert!(!run.grounded);
        for _ in 0..180 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert!(run.grounded);
        assert_eq!(run.print_count(), 2);
        for _ in 0..60 {
            run.update(&mut w, &Input::default(), STEP, false);
        }
        assert_eq!(run.print_count(), 2);
        Ok(())
    }

    #[test]
    fn snow_tracks_disappear_after_thaw() -> Result<()> {
        let (mut run, _) = workshop()?;
        run.climate.sky.ground.snow = 0.8;
        run.grounded = true;
        let pos = Vec3::new(-3.7, 0.96 + HALF, 3.);
        run.footfalls(pos + Vec3::Y * 0.05, pos, false, 4.);
        assert_eq!(run.print_count(), 2);
        assert!(
            run.tracks
                .prints
                .iter()
                .all(|v| v.kind == ContactKind::Snow)
        );
        run.climate.sky.ground.snow = 0.;
        for _ in 0..50 {
            run.tracks.decay(&run.climate);
        }
        assert!(run.tracks.prints.is_empty());
        Ok(())
    }

    #[test]
    fn tracks_follow_travel_not_frames_and_are_bounded() -> Result<()> {
        let (mut run, mut w) = workshop()?;
        w.get_mut::<Transform>(run.player).unwrap().translation = Vec3::new(-3.7, 0.96 + HALF, 4.);
        let mut input = Input::default();
        input.keys.press(KeyCode::W);
        for _ in 0..135 {
            run.update(&mut w, &input, STEP, false);
        }
        assert!(run.print_count() >= 3);
        let tracks = &run.tracks.prints;
        assert!(
            tracks
                .iter()
                .all(|m| m.kind == ContactKind::Sole && m.axis[1] < -0.99)
        );
        assert!((tracks[0].center[0] - tracks[1].center[0]).abs() > 0.2);
        let before = tracks.clone();
        run.paused = true;
        run.update(&mut w, &input, 0.07, false);
        assert_eq!(before, run.tracks.prints);
        run.airborne.show_wear = false;
        assert!(
            run.contacts(&w)
                .iter()
                .all(|v| v.kind == ContactKind::Shadow)
        );
        for _ in 0..60 {
            run.tracks
                .record(Vec3::ZERO, Vec3::Z, ContactKind::WetSole, 1.);
        }
        assert_eq!(run.tracks.prints.len(), LIMIT);
        for _ in 0..750 {
            run.tracks.decay(&run.climate);
        }
        assert!(run.tracks.prints.is_empty());
        Ok(())
    }
    #[test]
    fn crossing_the_pool_wets_shoes_and_dry_steps_fade() -> Result<()> {
        let (mut run, _) = workshop()?;
        let pool = run.climate.pool.as_ref().unwrap();
        let pos = pool.center + Vec3::Y * (HALF - 0.08);
        run.footfalls(pos + Vec3::Y * 0.03, pos, false, 3.);
        assert!(run.tracks.in_water);
        assert_eq!(run.tracks.damp, 1.);
        run.grounded = true;
        for i in 0..2 {
            let p = Vec3::new(2., 0.96 + HALF, 4. + i as f32);
            run.tracks.distance = 0.84;
            run.footfalls(p - Vec3::Z * 0.03, p, true, 0.);
        }
        assert_eq!(run.print_count(), 2);
        assert!(
            run.tracks
                .prints
                .iter()
                .all(|m| m.kind == ContactKind::WetSole)
        );
        assert!(run.tracks.prints[0].strength > run.tracks.prints[1].strength);
        Ok(())
    }
    #[test]
    fn floating_wood_drifts_and_reset_restores_the_original_pose() -> Result<()> {
        let (mut run, mut w) = workshop()?;
        let index = run.props.iter().position(|v| v.density < 1.).unwrap();
        let id = run.props[index].id;
        let start = *w.get::<Transform>(id).unwrap();
        let mut rolled = false;
        for _ in 0..380 {
            run.update(&mut w, &Input::default(), STEP, false);
            rolled |= run.props[index].tilt.length() > 0.001;
        }
        assert!(
            rolled && w.get::<Transform>(id).unwrap().translation.x > start.translation.x + 0.03
        );
        run.drop_again(&mut w);
        assert_eq!(*w.get::<Transform>(id).unwrap(), start);
        Ok(())
    }
}
