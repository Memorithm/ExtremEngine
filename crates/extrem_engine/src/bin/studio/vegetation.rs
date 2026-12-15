//! Small plant assemblies made from ordinary editable scene volumes.
//!
//! The Y origin is the local ground height. Inserting a plant does not require
//! a custom asset, renderer, material or save format.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Conifere,
    Feuillu,
    Buisson,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub name: &'static str,
    pub offset: [f32; 3],
    pub scale: [f32; 3],
}

const fn part(name: &'static str, offset: [f32; 3], scale: [f32; 3]) -> Part {
    Part {
        name,
        offset,
        scale,
    }
}

// Stacked foliage narrows toward the top, leaving a visible trunk.
const CONIFERE: [Part; 4] = [
    part("Bois Conifère Tronc", [0., 0.875, 0.], [0.30, 1.75, 0.30]),
    part("Végétation Sapin base", [0., 1.75, 0.], [2.10, 0.90, 2.10]),
    part("Végétation Sapin étage", [0., 2.38, 0.], [1.50, 0.85, 1.50]),
    part("Végétation Sapin cime", [0., 3., 0.], [0.80, 0.70, 0.80]),
];

// The spreading crown has side lobes and is wider than its exposed trunk.
const FEUILLU: [Part; 5] = [
    part("Bois Feuillu Tronc", [0., 1., 0.], [0.40, 2.00, 0.40]),
    part("Végétation Feuillu H", [0., 2.22, 0.], [1.90, 1.20, 1.65]),
    part(
        "Végétation Feuillu O",
        [-0.88, 2.02, 0.15],
        [1.45, 0.86, 1.45],
    ),
    part(
        "Végétation Feuillu Est",
        [0.86, 2.13, -0.18],
        [1.35, 0.98, 1.52],
    ),
    part(
        "Végétation Feuillu pic",
        [0.12, 2.65, 0.10],
        [1.36, 0.70, 1.30],
    ),
];

// Three low interlocking volumes, with foliage down to the ground.
const BUISSON: [Part; 3] = [
    part("Végétation Buisson A", [0., 0.48, 0.], [1.35, 0.96, 1.20]),
    part(
        "Végétation Buisson O",
        [-0.55, 0.31, 0.14],
        [0.94, 0.62, 0.83],
    ),
    part(
        "Végétation Buisson Est",
        [0.56, 0.29, -0.12],
        [0.88, 0.58, 0.80],
    ),
];

pub(super) fn parts(kind: Kind) -> &'static [Part] {
    match kind {
        Kind::Conifere => &CONIFERE,
        Kind::Feuillu => &FEUILLU,
        Kind::Buisson => &BUISSON,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(p: &Part, a: usize) -> f32 {
        p.offset[a] - p.scale[a] * 0.5
    }

    fn upper(p: &Part, a: usize) -> f32 {
        p.offset[a] + p.scale[a] * 0.5
    }

    #[test]
    fn plant_parts_are_bounded_connected_and_grounded() {
        for kind in [Kind::Conifere, Kind::Feuillu, Kind::Buisson] {
            let plant = parts(kind);
            assert!((3..=5).contains(&plant.len()));
            assert_eq!(lower(&plant[0], 1), 0.);
            for (index, p) in plant.iter().enumerate() {
                assert!(p.name.starts_with("Bois ") || p.name.starts_with("Végétation "));
                assert!(p.scale.iter().all(|&s| (0.25..=4.).contains(&s)));
                for a in [0, 2] {
                    assert!(lower(p, a) >= -2. && upper(p, a) <= 2.);
                }
                assert!(lower(p, 1) >= 0. && upper(p, 1) <= 4.);
                assert!(
                    index == 0
                        || plant[..index].iter().any(|q| {
                            (0..3).all(|a| lower(p, a) < upper(q, a) && lower(q, a) < upper(p, a))
                        }),
                    "disconnected part {}",
                    p.name
                );
            }
        }
    }

    #[test]
    fn silhouettes_are_distinct() {
        let span = |plant: &[Part], a| {
            let hi = plant
                .iter()
                .map(|p| upper(p, a))
                .fold(f32::NEG_INFINITY, f32::max);
            let lo = plant
                .iter()
                .map(|p| lower(p, a))
                .fold(f32::INFINITY, f32::min);
            hi - lo
        };
        let narrow = parts(Kind::Conifere);
        let broad = parts(Kind::Feuillu);
        let shrub = parts(Kind::Buisson);
        assert!(span(narrow, 1) > span(broad, 1));
        assert!(span(broad, 0) > span(narrow, 0));
        assert!(span(shrub, 1) < 1.);
        assert!(span(shrub, 0) > span(shrub, 1));
        assert!(
            narrow[1..]
                .windows(2)
                .all(|p| p[0].scale[0] > p[1].scale[0])
        );
    }
}
