//! Autonomous fixed-step character routines. The scene owns movement and facts;
//! the routine owns priorities, commitments and the consequences of completion.

use super::{Condition, DecisionState, Facts, Policy, PolicyError, Rule};
use std::sync::Arc;

pub const NEED_LIMIT: u16 = 1000;
pub const DRIVE_COUNT: usize = 4;
pub const MAX_ACTIVITIES: usize = 64;

/// Compartments are authored in a consistent order within each scene (e.g.
/// hunger, fatigue, duty and company). Values saturate at NEED_LIMIT.
pub type Drives = [u16; DRIVE_COUNT];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Character {
    /// Pressure added to each drive per logical step.
    pub accrual: Drives,
    /// Relative importance of the four drives, in arbitrary units from 0 to 1000.
    pub weight: Drives,
    /// Cost of repeating the same completed activity, from 0 to 1000.
    pub variety: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: u16,
    /// Higher authored priorities can interrupt a commitment. Preferences cannot.
    pub priority: i16,
    /// Rechecked even during travel and activity. Unknown never grants permission.
    pub available: Condition,
    /// Scene observation that travel is finished and performance can begin.
    pub arrived: Condition,
    pub travel_limit: u16,
    pub work_ticks: u16,
    pub relief: Drives,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineError {
    InvalidValue,
    Policy(PolicyError),
}

impl std::fmt::Display for RoutineError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidValue => out.write_str("routine drive or duration is out of range"),
            Self::Policy(err) => err.fmt(out),
        }
    }
}

impl std::error::Error for RoutineError {}

#[derive(Clone, Debug)]
pub struct Book {
    entries: Arc<[Activity]>,
    policy: Policy,
}

fn bounded(d: Drives) -> bool {
    d.into_iter().all(|v| v <= NEED_LIMIT)
}

impl Book {
    pub fn new(mut entries: Vec<Activity>) -> Result<Self, RoutineError> {
        if entries.len() > MAX_ACTIVITIES {
            return Err(RoutineError::Policy(PolicyError::TooManyRules));
        }
        if entries
            .iter()
            .any(|a| a.travel_limit == 0 || a.work_ticks == 0 || !bounded(a.relief))
        {
            return Err(RoutineError::InvalidValue);
        }
        entries.sort_unstable_by_key(|a| a.id);
        let policy = Policy::new(
            entries
                .iter()
                .map(|a| Rule {
                    id: a.id,
                    action: a.id,
                    priority: a.priority,
                    condition: a.available,
                })
                .collect(),
        )
        .map_err(RoutineError::Policy)?;
        Ok(Self {
            entries: entries.into(),
            policy,
        })
    }

    pub fn spawn(&self, character: Character, needs: Drives) -> Result<Routine, RoutineError> {
        if !bounded(needs)
            || !bounded(character.accrual)
            || !bounded(character.weight)
            || character.variety > NEED_LIMIT
        {
            return Err(RoutineError::InvalidValue);
        }
        Ok(Routine {
            decision: self.policy.track(Facts::default()),
            book: self.clone(),
            character,
            needs,
            plan: None,
            last_completed: None,
        })
    }
}

/// All mutable character state is here. Clone/restore together with the scene
/// observations and game movement state, not just the current activity ID.
#[derive(Clone, Debug)]
pub struct Routine {
    book: Book,
    decision: DecisionState,
    character: Character,
    needs: Drives,
    plan: Option<Plan>,
    last_completed: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Travel(u16),
    Work(u16),
}

#[derive(Clone, Copy, Debug)]
struct Plan {
    index: usize,
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Idle,
    Approach(u16),
    Perform(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Unavailable,
    Priority,
    TravelTimeout,
    LostArrival,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub order: Order,
    pub completed: Option<u16>,
    pub interrupted: Option<(u16, Stop)>,
}

impl Routine {
    pub fn needs(&self) -> Drives {
        self.needs
    }

    /// Integer utility from relieved pressure weighted by temperament, less
    /// the remembered repetition penalty. Zero relief remains a valid choice
    /// when explicitly authored, for example to shelter during an incident.
    pub fn utility(&self, activity: u16) -> Option<i16> {
        let i = self
            .book
            .entries
            .binary_search_by_key(&activity, |a| a.id)
            .ok()?;
        Some(self.score(&self.book.entries[i]))
    }

    fn score(&self, a: &Activity) -> i16 {
        let gain: u32 = self
            .needs
            .iter()
            .zip(a.relief)
            .zip(self.character.weight)
            .map(|((&need, relief), weight)| u32::from(need.min(relief)) * u32::from(weight))
            .sum();
        let cost = if self.last_completed == Some(a.id) {
            self.character.variety
        } else {
            0
        };
        (gain / u32::from(NEED_LIMIT)) as i16 - cost as i16
    }

    fn next_order(&self) -> Order {
        match self.plan {
            None => Order::Idle,
            Some(p) => match p.phase {
                Phase::Travel(_) => Order::Approach(self.book.entries[p.index].id),
                Phase::Work(_) => Order::Perform(self.book.entries[p.index].id),
            },
        }
    }

    /// Advance exactly once at a scene's fixed step. Facts report the result of
    /// the preceding movement/order. At most one plan is ended and one is started.
    /// No need is relieved by a rejected or interrupted activity.
    pub fn advance(&mut self, facts: Facts) -> Turn {
        for (need, up) in self.needs.iter_mut().zip(self.character.accrual) {
            *need = (*need + up).min(NEED_LIMIT);
        }
        self.decision.observe(facts);
        let mut scores = [0; MAX_ACTIVITIES];
        for (s, a) in scores.iter_mut().zip(self.book.entries.iter()) {
            *s = self.score(a);
        }
        let count = self.book.entries.len();
        let best = self
            .decision
            .choose(Some(&scores[..count]))
            .expect("one score per rule");
        let mut result = Turn {
            order: Order::Idle,
            completed: None,
            interrupted: None,
        };
        if let Some(p) = self.plan {
            let a = self.book.entries[p.index];
            let arrived = a.arrived.assess(facts).eligible();
            let stop = if !a.available.assess(facts).eligible() {
                Some(Stop::Unavailable)
            } else if best.is_some_and(|b| b.priority > a.priority) {
                Some(Stop::Priority)
            } else {
                match (p.phase, arrived) {
                    (Phase::Travel(_), true) => {
                        self.plan = Some(Plan {
                            phase: Phase::Work(a.work_ticks),
                            ..p
                        });
                        None
                    }
                    (Phase::Travel(1), false) => Some(Stop::TravelTimeout),
                    (Phase::Travel(left), false) => {
                        self.plan = Some(Plan {
                            phase: Phase::Travel(left - 1),
                            ..p
                        });
                        None
                    }
                    (Phase::Work(_), false) => Some(Stop::LostArrival),
                    (Phase::Work(1), true) => {
                        for (need, relief) in self.needs.iter_mut().zip(a.relief) {
                            *need = need.saturating_sub(relief);
                        }
                        self.last_completed = Some(a.id);
                        self.plan = None;
                        result.completed = Some(a.id);
                        None
                    }
                    (Phase::Work(left), true) => {
                        self.plan = Some(Plan {
                            phase: Phase::Work(left - 1),
                            ..p
                        });
                        None
                    }
                }
            };
            if let Some(why) = stop {
                self.plan = None;
                result.interrupted = Some((a.id, why));
            }
        }
        // After completion, choose again with the updated needs on the next
        // fixed step. Exclude an activity that just failed to reach its target
        // for this turn, so a viable alternative can start immediately.
        if self.plan.is_none() && result.completed.is_none() {
            let excluded = result.interrupted.map(|(id, _)| id);
            let picked = if best.is_some_and(|b| Some(b.rule) == excluded) {
                self.book
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| Some(a.id) != excluded && a.available.assess(facts).eligible())
                    .max_by_key(|&(i, a)| (a.priority, scores[i], std::cmp::Reverse(a.id)))
                    .map(|(i, _)| i)
            } else {
                best.map(|b| {
                    self.book
                        .entries
                        .binary_search_by_key(&b.rule, |a| a.id)
                        .expect("book and decision share rule IDs")
                })
            };
            if let Some(index) = picked {
                let a = self.book.entries[index];
                let phase = if a.arrived.assess(facts).eligible() {
                    Phase::Work(a.work_ticks)
                } else {
                    Phase::Travel(a.travel_limit)
                };
                self.plan = Some(Plan { index, phase });
            }
        }
        result.order = self.next_order();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity(id: u16, available: Condition, arrived: Condition) -> Activity {
        Activity {
            id,
            priority: 0,
            available,
            arrived,
            travel_limit: 2,
            work_ticks: 2,
            relief: [60, 0, 0, 0],
        }
    }

    fn resident(activities: Vec<Activity>) -> Routine {
        Book::new(activities)
            .unwrap()
            .spawn(
                Character {
                    accrual: [0; 4],
                    weight: [1000; 4],
                    variety: 2,
                },
                [100, 0, 0, 0],
            )
            .unwrap()
    }

    fn obs(known: u64, values: u64) -> Facts {
        Facts::from_masks(known, values).unwrap()
    }

    #[test]
    fn completion_requires_two_work_steps_and_applies_relief_once() {
        let any = Condition::new(0, 0).unwrap();
        let mut r = resident(vec![activity(1, any, any)]);
        for _ in 0..2 {
            let t = r.advance(obs(0, 0));
            assert_eq!(t.order, Order::Perform(1));
            assert_eq!(t.completed, None);
            assert_eq!(r.needs()[0], 100);
        }
        let t = r.advance(obs(0, 0));
        assert_eq!(t.completed, Some(1));
        assert_eq!(t.order, Order::Idle);
        assert_eq!(r.needs()[0], 40);
        assert_eq!(r.utility(1), Some(38));
        assert_eq!(r.advance(obs(0, 0)).completed, None);
        assert_eq!(r.needs()[0], 40);
    }

    #[test]
    fn priority_respects_known_gates_and_preempts_unfinished_work() {
        let any = Condition::new(0, 0).unwrap();
        let mut priority = activity(2, Condition::new(0, 1).unwrap(), any);
        priority.priority = 9;
        let mut r = resident(vec![priority, activity(1, any, any)]);
        assert_eq!(r.advance(obs(0, 0)).order, Order::Perform(1));
        let t = r.advance(obs(1, 0));
        assert_eq!(t.order, Order::Perform(2));
        assert_eq!(t.interrupted, Some((1, Stop::Priority)));
        let t = r.advance(obs(0, 0));
        assert_eq!(t.order, Order::Perform(1));
        assert_eq!(t.interrupted, Some((2, Stop::Unavailable)));
        assert_eq!(r.needs()[0], 100);
    }

    #[test]
    fn timeout_can_replan_without_reward_for_the_failed_attempt() {
        let any = Condition::new(0, 0).unwrap();
        let mut r = resident(vec![
            activity(2, any, any),
            activity(1, any, Condition::new(1, 0).unwrap()),
        ]);
        assert_eq!(r.advance(obs(0, 0)).order, Order::Approach(1));
        assert_eq!(r.advance(obs(0, 0)).order, Order::Approach(1));
        let t = r.advance(obs(0, 0));
        assert_eq!(t.order, Order::Perform(2));
        assert_eq!(t.interrupted, Some((1, Stop::TravelTimeout)));
        assert_eq!(r.needs()[0], 100);
    }

    #[test]
    fn dropping_arrival_on_the_final_step_cannot_credit_completion() {
        let any = Condition::new(0, 0).unwrap();
        let mut r = resident(vec![activity(1, any, Condition::new(1, 0).unwrap())]);
        assert_eq!(r.advance(obs(1, 1)).order, Order::Perform(1));
        assert_eq!(r.advance(obs(1, 1)).order, Order::Perform(1));
        let t = r.advance(obs(0, 0));
        assert_eq!(t.interrupted, Some((1, Stop::LostArrival)));
        assert_eq!(t.completed, None);
        assert_eq!(r.needs()[0], 100);
    }
}
