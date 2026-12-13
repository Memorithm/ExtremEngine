use extrem_engine::{Input, KeyCode};
use std::collections::VecDeque;

pub type Cell = (i8, i8);
pub type Positions = [Cell; 3];

pub struct Level {
    pub name: &'static str,
    pub start: Positions,
    pub pads: [Cell; 2],
    walls: [&'static [u8; 9]; 7],
}

impl Level {
    pub fn blocked(&self, (x, y): Cell) -> bool {
        !(0..9).contains(&x) || !(0..7).contains(&y) || self.walls[y as usize][x as usize] == b'#'
    }
}

pub const LEVELS: [Level; 3] = [
    Level {
        name: "Quai Nord",
        start: [(1, 4), (3, 4), (5, 2)],
        pads: [(6, 4), (7, 2)],
        walls: [
            b"###....##",
            b"...#.....",
            b"..#......",
            b".........",
            b".........",
            b"#......#.",
            b"##....###",
        ],
    },
    Level {
        name: "Traverse",
        start: [(2, 5), (3, 3), (5, 3)],
        pads: [(3, 1), (7, 4)],
        walls: [
            b"##..#....",
            b"....#....",
            b"....#....",
            b"##....###",
            b".........",
            b"....#....",
            b"....#...#",
        ],
    },
    Level {
        name: "Écluse",
        start: [(4, 5), (2, 3), (6, 3)],
        pads: [(5, 1), (3, 1)],
        walls: [
            b"#...#...#",
            b"#.......#",
            b"#..#.#..#",
            b"....#....",
            b".#.....#.",
            b"..#...#..",
            b"#.......#",
        ],
    },
];

#[derive(Clone, Copy)]
enum Action {
    Undo,
    Restart,
    Next,
    Walk(Cell),
}

pub struct Puzzle {
    pub stage: usize,
    pub positions: Positions,
    pub moves: u32,
    history: VecDeque<Positions>,
}

impl Puzzle {
    pub fn new(stage: usize) -> Self {
        Self {
            stage,
            positions: LEVELS[stage].start,
            moves: 0,
            history: VecDeque::new(),
        }
    }

    pub fn level(&self) -> &'static Level {
        &LEVELS[self.stage]
    }

    pub fn charged(&self) -> usize {
        self.level()
            .pads
            .iter()
            .filter(|pad| self.positions[1..].contains(pad))
            .count()
    }

    pub fn won(&self) -> bool {
        self.charged() == self.level().pads.len()
    }

    pub fn handle(&mut self, input: &Input) -> bool {
        use Action::{Next, Restart, Undo, Walk};
        use KeyCode::*;
        match input.keys.first_just_pressed(&[
            (R, Restart),
            (Backspace, Undo),
            (Space, Next),
            (ArrowUp, Walk((0, -1))),
            (ArrowDown, Walk((0, 1))),
            (ArrowLeft, Walk((-1, 0))),
            (ArrowRight, Walk((1, 0))),
            (W, Walk((0, -1))),
            (S, Walk((0, 1))),
            (A, Walk((-1, 0))),
            (D, Walk((1, 0))),
        ]) {
            Some(Restart) => *self = Self::new(self.stage),
            Some(Next) if self.won() => *self = Self::new((self.stage + 1) % LEVELS.len()),
            Some(Undo) => {
                let Some(previous) = self.history.pop_back() else {
                    return false;
                };
                self.positions = previous;
                self.moves -= 1;
            }
            Some(Walk(delta)) if !self.won() => return self.walk(delta),
            _ => return false,
        }
        true
    }

    fn walk(&mut self, (dx, dy): Cell) -> bool {
        let (x, y) = self.positions[0];
        let target = (x + dx, y + dy);
        if self.level().blocked(target) {
            return false;
        }
        let mut next = self.positions;
        if let Some(i) = next.iter().position(|&cell| cell == target) {
            let beyond = (target.0 + dx, target.1 + dy);
            if self.level().blocked(beyond) || next.contains(&beyond) {
                return false;
            }
            next[i] = beyond;
        }
        next[0] = target;
        if self.history.len() == 256 {
            self.history.pop_front();
        }
        self.history.push_back(self.positions);
        self.positions = next;
        self.moves = self.moves.saturating_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_walls_and_double_pushes_are_atomic() {
        let mut game = Puzzle::new(0);
        for positions in [
            [(0, 3), (3, 4), (5, 2)],
            [(3, 2), (3, 4), (5, 2)],
            [(4, 4), (3, 4), (2, 4)],
            [(4, 2), (3, 2), (8, 1)],
        ] {
            game.positions = positions;
            assert!(!game.walk((-1, 0)));
            assert_eq!(game.positions, positions);
            assert_eq!(game.moves, 0);
            assert!(game.history.is_empty());
        }
    }

    #[test]
    fn undo_restores_player_and_crate_and_reset_forgets_history() {
        let mut game = Puzzle::new(0);
        let mut tap = |key| {
            let mut input = Input::default();
            input.keys.press(key);
            game.handle(&input);
            (game.positions, game.moves)
        };
        let before = tap(KeyCode::D);
        assert_eq!(tap(KeyCode::D).0[1], (4, 4));
        assert_eq!(tap(KeyCode::Backspace), before);
        assert_eq!(tap(KeyCode::R), (LEVELS[0].start, 0));
        assert_eq!(tap(KeyCode::Backspace), (LEVELS[0].start, 0));
    }
}
