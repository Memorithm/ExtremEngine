//! Bounded, deterministic terrace generator for new Studio worlds.

use serde::Deserialize;

pub(super) const TEMPLATE: usize = 7;
pub(super) const SEED_MAX: u16 = 9999;
pub(super) const SIDE: usize = 9;
pub(super) const SIZE: f32 = 4.;
const HALF: f32 = SIDE as f32 * SIZE * 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Relief {
    #[default]
    Doux,
    Marque,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub seed: u16,
    pub relief: Relief,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 42,
            relief: Relief::Doux,
        }
    }
}

impl Settings {
    pub fn valid(self) -> bool {
        self.seed <= SEED_MAX
    }

    pub fn step(&mut self, step: i32) {
        self.seed =
            (i32::from(self.seed).saturating_add(step)).rem_euclid(i32::from(SEED_MAX) + 1) as u16;
    }

    pub fn toggle_relief(&mut self) {
        self.relief = match self.relief {
            Relief::Doux => Relief::Marque,
            Relief::Marque => Relief::Doux,
        };
    }

    pub fn label(self) -> &'static str {
        match self.relief {
            Relief::Doux => "Doux",
            Relief::Marque => "Marqué",
        }
    }

    /// The central column has a continuous level walking corridor. Side ridges
    /// change gradually by row. Integer heights are exactly representable.
    fn quarters(self, col: usize, row: usize) -> u32 {
        let distance = col.abs_diff(SIDE / 2) as u32;
        if distance == 0 {
            return 0;
        }
        let side = u32::from(col < SIDE / 2);
        let seed = u32::from(self.seed) * 137 + side * 717;
        let phase = (seed.wrapping_mul(0x9e37_79b9).rotate_left(11) >> 12) % 12;
        let wave = 6 - ((row as u32 + phase) % 12).abs_diff(6);
        let varied = (distance * (2 + wave) + 2) / 4;
        varied * if self.relief == Relief::Doux { 1 } else { 2 }
    }

    pub fn height(self, col: usize, row: usize) -> f32 {
        self.quarters(col, row) as f32 * 0.25
    }

    #[cfg(test)]
    pub fn surface(self, x: f32, z: f32) -> Option<f32> {
        let (col, row) = coordinates(x, z)?;
        Some(self.height(col, row))
    }
}

pub(super) fn coordinates(x: f32, z: f32) -> Option<(usize, usize)> {
    if !(-HALF..HALF).contains(&x) || !(-HALF..HALF).contains(&z) {
        return None;
    }
    let index = |value: f32| (((value + HALF) / SIZE).floor() as usize).min(SIDE - 1);
    Some((index(x), index(z)))
}

pub(super) fn center(index: usize) -> f32 {
    -HALF + (index as f32 + 0.5) * SIZE
}

/// A terrace brush changes only the picked fixed tile, in 25 cm steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Brush {
    Raise,
    Lower,
}

impl Brush {
    pub fn status(self) -> &'static str {
        match self {
            Self::Raise => "Terrain : cliquez une tuile pour monter de 25 cm / Échap termine",
            Self::Lower => "Terrain : cliquez une tuile pour creuser de 25 cm / Échap termine",
        }
    }

    pub fn sculpt(
        self,
        name: &str,
        role: super::BodyRole,
        mut pose: super::Transform,
    ) -> Option<super::Transform> {
        tile(name, role, pose)?;
        let delta = if self == Self::Raise { 0.25 } else { -0.25 };
        let height = (pose.scale.y + delta).clamp(0.25, 16.);
        pose.translation.y += (height - pose.scale.y) * 0.5;
        pose.scale.y = height;
        Some(pose)
    }
}

pub(super) fn tile(
    name: &str,
    role: super::BodyRole,
    pose: super::Transform,
) -> Option<(usize, usize)> {
    let (_, suffix) = name.split_once(" Tuile ")?;
    let (row, col) = suffix.split_once('-')?;
    let (row, col) = (row.parse::<usize>().ok()?, col.parse::<usize>().ok()?);
    if role != super::BodyRole::Fixed
        || !(1..=SIDE).contains(&row)
        || !(1..=SIDE).contains(&col)
        || pose.rotation != super::Quat::IDENTITY
        || pose.scale.x != SIZE
        || pose.scale.z != SIZE
        || pose.translation.x != center(col - 1)
        || pose.translation.z != center(row - 1)
        || pose.translation.y - pose.scale.y * 0.5 != -1.
    {
        return None;
    }
    Some((col - 1, row - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seed_keeps_a_walkable_center_and_bounded_terraces() {
        let mut variants = std::collections::BTreeSet::new();
        for seed in 0..=SEED_MAX {
            let mild = Settings {
                seed,
                ..Settings::default()
            };
            let steep = Settings {
                relief: Relief::Marque,
                ..mild
            };
            let mut profile = [0; SIDE * SIDE];
            for row in 0..SIDE {
                assert_eq!(mild.surface(0., center(row)), Some(0.));
                for col in 0..SIDE {
                    let h = mild.height(col, row);
                    assert!((0. ..=2.).contains(&h));
                    assert_eq!(mild.surface(center(col), center(row)), Some(h));
                    assert_eq!(steep.height(col, row), h * 2.);
                    if row > 0 {
                        assert!((h - mild.height(col, row - 1)).abs() <= 0.25);
                    }
                    profile[row * SIDE + col] = mild.quarters(col, row);
                }
            }
            variants.insert(profile);
        }
        assert!(variants.len() > 25);
    }

    #[test]
    fn bounds_and_wrapping_are_explicit() {
        let mut settings = Settings::default();
        for (x, z) in [(18., 0.), (0., -18.01), (f32::NAN, 1.)] {
            assert_eq!(settings.surface(x, z), None);
        }
        assert!(settings.surface(-18., -18.).is_some());
        assert!(settings.surface(17.999, 17.999).is_some());
        settings.seed = 0;
        settings.step(-1);
        assert_eq!(settings.seed, SEED_MAX);
        settings.step(1);
        assert_eq!(settings.seed, 0);
    }
}
