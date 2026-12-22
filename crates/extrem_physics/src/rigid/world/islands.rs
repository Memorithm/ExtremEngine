//! Splitting the solver work into islands and running it on several threads.
//!
//! Movable bodies linked by contacts or constraints form an island. Islands share only
//! bodies the solver cannot move, of which each keeps its own copy, so the order in which
//! islands are solved cannot change the result.

use super::super::joint::{Constraint, Row, SolverBody};
use super::{SolverContact, WorldSettings, apply_impulse, solve_position, solve_velocity};
use std::num::NonZeroUsize;
use std::thread;

/// Constraint solved this step, with its rows and body indices.
pub(super) struct PreparedJoint {
    /// Slot of the constraint in the world.
    pub index: usize,
    pub constraint: Constraint,
    pub a: Option<usize>,
    pub b: Option<usize>,
    pub rows: Vec<Row>,
}

/// Bodies, contacts and constraints that influence each other.
#[derive(Default)]
pub(super) struct Island {
    /// World slot of each local body.
    pub slots: Vec<usize>,
    pub bodies: Vec<SolverBody>,
    pub joints: Vec<PreparedJoint>,
    /// Contacts in local indices, each with its rank in the world's list.
    pub contacts: Vec<(usize, SolverContact)>,
}

pub(super) fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

pub(super) fn union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb);
    }
}

fn with_pair(
    bodies: &mut [SolverBody],
    a: Option<usize>,
    b: Option<usize>,
    f: impl FnOnce(&mut SolverBody, &mut SolverBody),
) {
    let mut sa = a.map_or(SolverBody::WORLD, |i| bodies[i]);
    let mut sb = b.map_or(SolverBody::WORLD, |i| bodies[i]);
    f(&mut sa, &mut sb);
    if let Some(i) = a {
        bodies[i] = sa;
    }
    if let Some(i) = b {
        bodies[i] = sb;
    }
}

/// Groups `joints` and `contacts`, given in world slots, into islands ordered by their
/// lowest slot. Each island keeps the relative order of its constraints.
pub(super) fn partition(
    bodies: &[SolverBody],
    joints: Vec<PreparedJoint>,
    contacts: Vec<SolverContact>,
) -> Vec<Island> {
    const NONE: usize = usize::MAX;
    let movable = |i: usize| bodies[i].inv_mass > 0.0;
    let mut parent: Vec<usize> = (0..bodies.len()).collect();
    let mut link = |a: usize, b: usize| {
        if movable(a) && movable(b) {
            union(&mut parent, a, b);
        }
    };
    for j in &joints {
        if let (Some(a), Some(b)) = (j.a, j.b) {
            link(a, b);
        }
    }
    for c in &contacts {
        link(c.a, c.b);
    }

    let mut islands: Vec<Island> = Vec::new();
    let mut island_of_root = vec![NONE; bodies.len()];
    // Movable bodies belong to one island: their local index is found directly.
    let mut local = vec![NONE; bodies.len()];
    let mut island_at = |anchor: usize, islands: &mut Vec<Island>| {
        let root = find(&mut parent, anchor);
        if island_of_root[root] == NONE {
            island_of_root[root] = islands.len();
            islands.push(Island::default());
        }
        island_of_root[root]
    };
    // Fixed bodies are copied into every island that touches them.
    let mut fixed = std::collections::BTreeMap::new();
    let mut place = |slot: usize, id: usize, islands: &mut Vec<Island>| {
        let known = if movable(slot) {
            &mut local[slot]
        } else {
            fixed.entry((id, slot)).or_insert(NONE)
        };
        if *known == NONE {
            let island = &mut islands[id];
            *known = island.slots.len();
            island.slots.push(slot);
            island.bodies.push(bodies[slot]);
        }
        *known
    };
    let anchor = |a: usize, b: usize| if movable(a) { a } else { b };

    for mut j in joints {
        let at = match (j.a, j.b) {
            (Some(a), Some(b)) => anchor(a, b),
            (Some(i), None) | (None, Some(i)) => i,
            (None, None) => continue,
        };
        let id = island_at(at, &mut islands);
        j.a = j.a.map(|slot| place(slot, id, &mut islands));
        j.b = j.b.map(|slot| place(slot, id, &mut islands));
        islands[id].joints.push(j);
    }
    for (rank, mut c) in contacts.into_iter().enumerate() {
        let id = island_at(anchor(c.a, c.b), &mut islands);
        c.a = place(c.a, id, &mut islands);
        c.b = place(c.b, id, &mut islands);
        islands[id].contacts.push((rank, c));
    }
    islands
}

impl Island {
    /// Relative cost of solving the island.
    fn weight(&self) -> usize {
        let points: usize = self.contacts.iter().map(|(_, c)| c.points.len()).sum();
        let rows: usize = self.joints.iter().map(|j| j.rows.len()).sum();
        1 + points + rows
    }

    pub fn solve_velocities(&mut self, settings: &WorldSettings) {
        let bodies = &mut self.bodies;
        if settings.warm_starting {
            for j in &self.joints {
                with_pair(bodies, j.a, j.b, |a, b| {
                    j.constraint.warm_start(&j.rows, a, b)
                });
            }
            for (_, c) in &self.contacts {
                for p in &c.points {
                    let impulse = c.normal * p.normal_impulse
                        + c.tangents[0] * p.tangent_impulse[0]
                        + c.tangents[1] * p.tangent_impulse[1];
                    apply_impulse(bodies, c.a, c.b, p.r_a, p.r_b, impulse);
                }
            }
        }
        for _ in 0..settings.velocity_iterations {
            for j in &mut self.joints {
                let (constraint, rows) = (&mut j.constraint, &j.rows);
                with_pair(bodies, j.a, j.b, |a, b| {
                    constraint.solve_velocity(rows, a, b)
                });
            }
            for (_, c) in &mut self.contacts {
                solve_velocity(bodies, c);
            }
        }
        for j in &mut self.joints {
            j.constraint.finish_step(&j.rows);
        }
    }

    pub fn solve_positions(&mut self, settings: &WorldSettings, dt: f32) {
        for _ in 0..settings.position_iterations {
            for j in &self.joints {
                with_pair(&mut self.bodies, j.a, j.b, |a, b| {
                    j.constraint.solve_position(
                        a,
                        b,
                        dt,
                        settings.baumgarte,
                        settings.max_penetration_correction,
                    )
                });
            }
            for (_, c) in &self.contacts {
                solve_position(&mut self.bodies, c, settings);
            }
        }
    }

    /// Reloads the local bodies from the world's solver bodies.
    pub fn load(&mut self, bodies: &[SolverBody]) {
        for (local, &slot) in self.bodies.iter_mut().zip(&self.slots) {
            *local = bodies[slot];
        }
    }

    /// Writes the bodies the solver may move back to the world's solver bodies.
    pub fn store(&self, bodies: &mut [SolverBody]) {
        for (local, &slot) in self.bodies.iter().zip(&self.slots) {
            if local.inv_mass > 0.0 {
                bodies[slot] = *local;
            }
        }
    }
}

/// Number of threads for a request, `0` meaning one per available core.
pub(super) fn thread_count(requested: usize) -> usize {
    if cfg!(target_arch = "wasm32") {
        1
    } else if requested == 0 {
        thread::available_parallelism().map_or(1, NonZeroUsize::get)
    } else {
        requested
    }
}

/// Runs `f` on every island with up to `threads` threads, or on the calling thread when the
/// total weight is below `min_weight`.
pub(super) fn for_each_island(
    islands: &mut [Island],
    threads: usize,
    min_weight: usize,
    f: impl Fn(&mut Island) + Sync,
) {
    let total: usize = islands.iter().map(Island::weight).sum();
    let threads = threads.min(islands.len());
    if threads <= 1 || total < min_weight {
        islands.iter_mut().for_each(f);
        return;
    }
    // Contiguous groups of similar weight; the caller takes the last one.
    let share = total.div_ceil(threads);
    let f = &f;
    thread::scope(|scope| {
        let mut rest = islands;
        while !rest.is_empty() {
            let mut weight = 0;
            let mut len = 0;
            while len < rest.len() && weight < share {
                weight += rest[len].weight();
                len += 1;
            }
            let (group, tail) = rest.split_at_mut(len);
            rest = tail;
            if rest.is_empty() {
                group.iter_mut().for_each(f);
            } else {
                scope.spawn(move || group.iter_mut().for_each(f));
            }
        }
    });
}

/// Maps `items` in order with up to `threads` threads, or on the calling thread when there
/// are fewer than `min_items`.
pub(super) fn ordered_map<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    min_items: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    if threads <= 1 || items.len() < min_items.max(2) {
        return items.iter().map(f).collect();
    }
    let f = &f;
    thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(items.len().div_ceil(threads))
            .map(|part| scope.spawn(move || part.iter().map(f).collect::<Vec<R>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| match handle.join() {
                Ok(results) => results,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    })
}
