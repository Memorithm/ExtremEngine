//! Deterministic NPC decision primitives. The game supplies observations and
//! validates intentions; this module never mutates the world on its own.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
/// Persistent character routines and autonomous goals.
pub mod routine;

/// Packed three-valued observations. A clear known bit means "unobserved",
/// even when the corresponding value bit is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    known: u64,
    values: u64,
}

impl Facts {
    pub fn from_masks(known: u64, values: u64) -> Result<Self, PolicyError> {
        if values & !known != 0 {
            return Err(PolicyError::ValueWithoutObservation);
        }
        Ok(Self { known, values })
    }

    pub const fn changed(self, next: Self) -> u64 {
        (self.known ^ next.known) | (self.values ^ next.values)
    }
}

/// A rule fires only when every required observation is known and matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Condition {
    yes: u64,
    no: u64,
}

impl Condition {
    pub fn new(yes: u64, no: u64) -> Result<Self, PolicyError> {
        if yes & no != 0 {
            return Err(PolicyError::ContradictoryCondition);
        }
        Ok(Self { yes, no })
    }

    pub const fn dependencies(self) -> u64 {
        self.yes | self.no
    }

    pub fn assess(self, facts: Facts) -> Assessment {
        let missing = self.dependencies() & !facts.known;
        let contradicted = (self.yes & facts.known & !facts.values) | (self.no & facts.values);
        Assessment {
            missing,
            contradicted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assessment {
    pub missing: u64,
    pub contradicted: u64,
}

impl Assessment {
    pub const fn eligible(self) -> bool {
        (self.missing | self.contradicted) == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyError {
    ValueWithoutObservation,
    ContradictoryCondition,
    TooManyRules,
    DuplicateRuleId,
    WrongPreferenceLength,
}

impl fmt::Display for PolicyError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::ValueWithoutObservation => "a true fact must also be known",
            Self::ContradictoryCondition => "a rule requires the same fact to be true and false",
            Self::TooManyRules => "a policy supports at most 64 rules",
            Self::DuplicateRuleId => "rule identifiers must be unique within a policy",
            Self::WrongPreferenceLength => "preferences must match the policy rule count",
        })
    }
}

impl std::error::Error for PolicyError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: u16,
    pub action: u16,
    pub priority: i16,
    pub condition: Condition,
}

/// Immutable policy. Rule order is normalized by ID, independently of authoring order.
#[derive(Clone, Debug)]
pub struct Policy {
    compiled: Arc<CompiledPolicy>,
}

#[derive(Debug)]
struct CompiledPolicy {
    rules: Vec<Rule>,
    dependents: [u64; 64],
}

impl Policy {
    /// At most 64 rules in one policy. Different roles can share or own different policies.
    pub fn new(mut rules: Vec<Rule>) -> Result<Self, PolicyError> {
        if rules.len() > u64::BITS as usize {
            return Err(PolicyError::TooManyRules);
        }
        rules.sort_unstable_by_key(|r| r.id);
        if rules.windows(2).any(|p| p[0].id == p[1].id) {
            return Err(PolicyError::DuplicateRuleId);
        }

        let mut dependents = [0; 64];
        for (i, rule) in rules.iter().enumerate() {
            for bit in BitIndices(rule.condition.dependencies()) {
                dependents[bit] |= 1_u64 << i;
            }
        }
        Ok(Self {
            compiled: Arc::new(CompiledPolicy { rules, dependents }),
        })
    }

    pub fn rules(&self) -> &[Rule] {
        &self.compiled.rules
    }

    pub fn track(&self, facts: Facts) -> DecisionState {
        let mut state = DecisionState {
            policy: self.clone(),
            facts,
            eligible: 0,
        };
        for i in 0..self.rules().len() {
            state.refresh_rule(i);
        }
        state
    }
}

/// Optional caller-supplied scores are indexed by `Policy::rules()`.
/// Scores only break ties within an authored priority, after eligibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Intent {
    pub rule: u16,
    pub action: u16,
    pub priority: i16,
    pub preference: i16,
}

#[derive(Clone, Debug)]
pub struct DecisionState {
    policy: Policy,
    facts: Facts,
    eligible: u64,
}

impl DecisionState {
    fn refresh_rule(&mut self, i: usize) {
        let bit = 1_u64 << i;
        if self.policy.rules()[i]
            .condition
            .assess(self.facts)
            .eligible()
        {
            self.eligible |= bit;
        } else {
            self.eligible &= !bit;
        }
    }

    /// Apply a complete observation snapshot. Returns the number of rules
    /// actually re-assessed, not the number of actions selected.
    pub fn observe(&mut self, facts: Facts) -> u32 {
        let mut dirty = 0;
        for fact in BitIndices(self.facts.changed(facts)) {
            dirty |= self.policy.compiled.dependents[fact];
        }
        self.facts = facts;
        for rule in BitIndices(dirty) {
            self.refresh_rule(rule);
        }
        dirty.count_ones()
    }

    pub fn choose(&self, preferences: Option<&[i16]>) -> Result<Option<Intent>, PolicyError> {
        if preferences.is_some_and(|p| p.len() != self.policy.rules().len()) {
            return Err(PolicyError::WrongPreferenceLength);
        }
        let mut chosen: Option<Intent> = None;
        for i in BitIndices(self.eligible) {
            let rule = self.policy.rules()[i];
            let intent = Intent {
                rule: rule.id,
                action: rule.action,
                priority: rule.priority,
                preference: preferences.map_or(0, |p| p[i]),
            };
            // Equal priority and score leave the prior (smaller) normalized ID in place.
            if chosen.is_none_or(|old| {
                (intent.priority, intent.preference) > (old.priority, old.preference)
            }) {
                chosen = Some(intent);
            }
        }
        Ok(chosen)
    }

    pub fn explain(&self, rule_id: u16) -> Option<Assessment> {
        let i = self
            .policy
            .rules()
            .binary_search_by_key(&rule_id, |r| r.id)
            .ok()?;
        Some(self.policy.rules()[i].condition.assess(self.facts))
    }
}

struct BitIndices(u64);

impl Iterator for BitIndices {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0 == 0 {
            return None;
        }
        let i = self.0.trailing_zeros();
        self.0 &= self.0 - 1;
        Some(i as usize)
    }
}

/// Bounded, coalescing scheduler. Order is (logical tick, actor ID).
/// Enqueue never postpones an earlier wake. The caller budgets its pops per tick.
#[derive(Clone, Debug)]
pub struct WakeQueue<Actor> {
    capacity: usize,
    by_actor: BTreeMap<Actor, u64>,
    due: BTreeSet<(u64, Actor)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WakeQueueFull;

impl fmt::Display for WakeQueueFull {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("the NPC wake queue is full")
    }
}

impl std::error::Error for WakeQueueFull {}

impl<Actor: Copy + Ord> WakeQueue<Actor> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            by_actor: BTreeMap::new(),
            due: BTreeSet::new(),
        }
    }

    pub fn schedule(&mut self, actor: Actor, tick: u64) -> Result<(), WakeQueueFull> {
        if let Some(old) = self.by_actor.get_mut(&actor) {
            if tick < *old {
                self.due.remove(&(*old, actor));
                *old = tick;
                self.due.insert((tick, actor));
            }
        } else {
            if self.by_actor.len() >= self.capacity {
                return Err(WakeQueueFull);
            }
            self.by_actor.insert(actor, tick);
            self.due.insert((tick, actor));
        }
        Ok(())
    }

    pub fn cancel(&mut self, actor: Actor) -> bool {
        self.by_actor
            .remove(&actor)
            .is_some_and(|tick| self.due.remove(&(tick, actor)))
    }

    pub fn pop_due(&mut self, tick: u64) -> Option<Actor> {
        let &(due, actor) = self.due.first()?;
        if due > tick {
            return None;
        }
        self.cancel(actor);
        Some(actor)
    }

    pub fn pending(&self) -> usize {
        self.by_actor.len()
    }
}

/// An intention requiring exclusive access to a game resource this tick.
/// The game decides which resources are open before passing in requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim<Actor, Resource> {
    pub actor: Actor,
    pub resource: Resource,
    pub priority: i16,
}

/// One deterministic winner per resource. This is exclusive per resource,
/// not per actor: submit at most one claim for each actor's chosen intention.
pub fn arbitrate<Actor: Copy + Ord, Resource: Copy + Ord>(
    requests: impl IntoIterator<Item = Claim<Actor, Resource>>,
) -> BTreeMap<Resource, Actor> {
    let mut winners: BTreeMap<Resource, (i16, Actor)> = BTreeMap::new();
    for req in requests {
        let value = (req.priority, req.actor);
        let cur = winners.entry(req.resource).or_insert(value);
        if value.0 > cur.0 || (value.0 == cur.0 && value.1 < cur.1) {
            *cur = value;
        }
    }
    winners
        .into_iter()
        .map(|(resource, (_, actor))| (resource, actor))
        .collect()
}

#[cfg(test)]
mod tests;
