//! Deterministic solid underground geometry; cross sections remain editable volumes.
use serde::Deserialize;

pub(super) const MAZE: usize = 8;
pub(super) const CAVE: usize = 9;
pub(super) const PIPE: usize = 10;
const SIDE: usize = 5;
const CELLS: usize = SIDE * SIDE;
const SOUTH: usize = CELLS - SIDE / 2 - 1;
#[cfg(test)]
const NORTH: usize = SIDE / 2;
const WALL: f32 = 0.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Width {
    Etroit,
    #[default]
    Moyen,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub seed: u16,
    pub largeur: Width,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 42,
            largeur: Width::default(),
        }
    }
}

impl Width {
    pub fn next(self) -> Self {
        match self {
            Self::Etroit => Self::Moyen,
            Self::Moyen => Self::Large,
            Self::Large => Self::Etroit,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Etroit => "Étroit",
            Self::Moyen => "Moyen",
            Self::Large => "Large",
        }
    }

    fn tile_size(self) -> f32 {
        match self {
            Self::Etroit => 3.,
            Self::Moyen => 4.,
            Self::Large => 5.,
        }
    }

    fn inside(self) -> f32 {
        match self {
            Self::Etroit => 1.5,
            Self::Moyen => 2.25,
            Self::Large => 3.25,
        }
    }

    fn ceiling(self) -> f32 {
        match self {
            Self::Etroit => 2.25,
            Self::Moyen => 3.,
            Self::Large => 3.75,
        }
    }
}

pub(super) fn preset(index: usize) -> bool {
    matches!(index, MAZE | CAVE | PIPE)
}

pub(super) struct Volume {
    pub name: &'static str,
    pub position: [f32; 3],
    pub scale: [f32; 3],
}

pub(super) struct Layout {
    pub volumes: Vec<Volume>,
    pub start: [f32; 2],
    pub goal: [f32; 2],
    pub half: f32,
}

impl Layout {
    pub fn supports(&self, x: f32, z: f32) -> bool {
        (-self.half..=self.half).contains(&x) && (-self.half..=self.half).contains(&z)
    }
}

#[derive(Clone, Copy)]
struct Random(u32);
impl Random {
    fn new(seed: u16) -> Self {
        Self(u32::from(seed) + 1)
    }
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as usize) % bound
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Maze {
    east: [bool; CELLS],
    south: [bool; CELLS],
}

fn neighbors(id: usize) -> [Option<usize>; 4] {
    let col = id % SIDE;
    let row = id / SIDE;
    [
        (col > 0).then(|| id - 1),
        (col < SIDE - 1).then(|| id + 1),
        (row > 0).then(|| id - SIDE),
        (row < SIDE - 1).then(|| id + SIDE),
    ]
}

fn map(seed: u16) -> Maze {
    let mut random = Random::new(seed);
    let mut maze = Maze {
        east: [false; CELLS],
        south: [false; CELLS],
    };
    let mut visited = [false; CELLS];
    let mut stack = [0; CELLS];
    let mut len = 1;
    stack[0] = SOUTH;
    visited[SOUTH] = true;
    while len != 0 {
        let id = stack[len - 1];
        let mut candidates = [0; 4];
        let mut count = 0;
        for next in neighbors(id).into_iter().flatten().filter(|n| !visited[*n]) {
            candidates[count] = next;
            count += 1;
        }
        if count == 0 {
            len -= 1;
            continue;
        }
        let next = candidates[random.next(count)];
        let low = id.min(next);
        if id.abs_diff(next) == 1 {
            maze.east[low] = true;
        } else {
            maze.south[low] = true;
        }
        visited[next] = true;
        stack[len] = next;
        len += 1;
    }
    maze
}

pub(super) fn build(preset: usize, seed: u16, width: Width) -> Layout {
    let height = width.ceiling();
    let step = width.tile_size();
    let span = SIDE as f32 * step;
    let half = span * 0.5;
    let mut volumes = Vec::new();
    let mut add = |name, position, scale| {
        volumes.push(Volume {
            name,
            position,
            scale,
        })
    };
    add("Pierre Dalle galerie", [0., -0.5, 0.], [span, 1., span]);
    // Keep the departure marker clear of overhead solids. The mouth is open
    // under the land cap; there is no spawn-on-roof correction at the entrance.
    add(
        "Terre Toit souterrain",
        [0., height + 0.75, 0.],
        [span, 1.5, span],
    );
    let opening = if preset == PIPE {
        width.inside()
    } else {
        step - WALL
    };
    let side = (span - opening) * 0.5;
    for sign in [-1., 1.] {
        let z = sign * half;
        for x_sign in [-1., 1.] {
            add(
                "Pierre Fronton",
                [
                    x_sign * (opening + side) * 0.5,
                    height * 0.5,
                    z - sign * WALL * 0.5,
                ],
                [side, height, WALL],
            );
        }
        add("Terre Parvis", [0., -0.5, z + sign * 2.], [step, 1., 4.]);
        add(
            "Pierre Mur porteur",
            [sign * (half - WALL * 0.5), height * 0.5, 0.],
            [WALL, height, span],
        );
    }
    if preset == MAZE {
        let maze = map(seed);
        for id in 0..CELLS {
            let col = id % SIDE;
            let row = id / SIDE;
            let x = -half + col as f32 * step;
            let z = -half + row as f32 * step;
            if col < SIDE - 1 && !maze.east[id] {
                add(
                    "Pierre Cloison",
                    [x + step, height * 0.5, z + step * 0.5],
                    [WALL, height, step + WALL],
                );
            }
            if row < SIDE - 1 && !maze.south[id] {
                add(
                    "Pierre Cloison",
                    [x + step * 0.5, height * 0.5, z + step],
                    [step + WALL, height, WALL],
                );
            }
        }
    } else if preset == CAVE {
        let mut random = Random::new(seed);
        for row in 0..SIDE {
            for sign in [-1., 1.] {
                let x = sign * step * (0.9 + random.next(7) as f32 * 0.14);
                let z = -half + (row as f32 + 0.44) * step;
                let pillar = (0.24 + random.next(5) as f32 * 0.055) * step;
                let h = height * (0.45 + random.next(4) as f32 * 0.16);
                add(
                    "Pierre Pilier grotte",
                    [x, h * 0.5, z],
                    [pillar, h, pillar * 0.85],
                );
                add(
                    "Pierre Voûte de grotte",
                    [x, height - 0.13, z],
                    [pillar * 1.45, 0.26, pillar * 1.4],
                );
            }
        }
    } else {
        for row in 0..SIDE {
            let varied = if row == 0 || row == SIDE - 1 {
                opening
            } else {
                opening + 0.25 * (1 + (usize::from(seed) + row) % 3) as f32
            };
            for sign in [-1., 1.] {
                let width = (span - varied) * 0.5;
                add(
                    "Acier Flanc gaine",
                    [
                        sign * (varied + width) * 0.5,
                        height * 0.5,
                        -half + (row as f32 + 0.5) * step,
                    ],
                    [width, height, step],
                );
            }
        }
        add(
            "Acier Toit gaine",
            [0., height - 0.11, 0.],
            [opening + 0.75, 0.22, span],
        );
    }
    Layout {
        volumes,
        start: [0., half + 1.5],
        goal: [0., -half - 1.5],
        half,
    }
}

#[cfg(test)]
fn route(seed: u16) -> Vec<usize> {
    let maze = map(seed);
    let mut visited = [false; CELLS];
    let mut parent = [None; CELLS];
    let mut queue = std::collections::VecDeque::from([SOUTH]);
    visited[SOUTH] = true;
    while let Some(id) = queue.pop_front() {
        for next in neighbors(id).into_iter().flatten() {
            let low = id.min(next);
            let edge = if id.abs_diff(next) == 1 {
                maze.east[low]
            } else {
                maze.south[low]
            };
            if edge && !visited[next] {
                visited[next] = true;
                parent[next] = Some(id);
                queue.push_back(next);
            }
        }
    }
    assert!(visited.into_iter().all(|entry| entry));
    let mut route = vec![NORTH];
    while let Some(id) = parent[*route.last().unwrap()] {
        route.push(id);
    }
    route.reverse();
    route
}

#[cfg(test)]
pub(super) fn waypoints(preset: usize, seed: u16, width: Width) -> Vec<[f32; 2]> {
    let layout = build(preset, seed, width);
    let mut points = vec![layout.start];
    if preset == MAZE {
        let step = width.tile_size();
        points.extend(route(seed).into_iter().map(|id| {
            [
                -layout.half + (id % SIDE) as f32 * step + step * 0.5,
                -layout.half + (id / SIDE) as f32 * step + step * 0.5,
            ]
        }));
    }
    points.push(layout.goal);
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seeds_have_connected_maze_and_distinct_layouts() {
        let mut paths = std::collections::BTreeSet::new();
        for seed in 0..=9999 {
            let maze = map(seed);
            assert_eq!(maze, map(seed));
            assert_eq!(
                maze.east
                    .into_iter()
                    .chain(maze.south)
                    .filter(|x| *x)
                    .count(),
                CELLS - 1
            );
            let path = route(seed);
            assert_eq!(path[0], SOUTH);
            assert_eq!(*path.last().unwrap(), NORTH);
            paths.insert(path);
        }
        assert!(paths.len() > 100);
    }

    #[test]
    fn generated_roofs_cover_cell_centers_but_not_the_entry() {
        for kind in [MAZE, CAVE, PIPE] {
            for width in [Width::Etroit, Width::Moyen, Width::Large] {
                let layout = build(kind, 17, width);
                assert!(layout.volumes.len() < 60);
                let cap = layout
                    .volumes
                    .iter()
                    .find(|volume| volume.name == "Terre Toit souterrain")
                    .unwrap();
                assert!(cap.position[1] - cap.scale[1] * 0.5 >= 2.25);
                assert!(layout.start[1] > cap.scale[2] * 0.5 + 0.26);
                assert!(layout.goal[1] < -cap.scale[2] * 0.5 - 0.26);
                assert!(opening_is_walkable(width));
            }
        }
    }

    fn opening_is_walkable(width: Width) -> bool {
        width.inside() >= 0.5 && width.ceiling() >= 1.5
    }
}
