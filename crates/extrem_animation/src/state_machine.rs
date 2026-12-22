//! Animation state machine with parameters, conditional cross-fades,
//! blend-space states and phase events.
//!
//! A [`StateMachine`] is immutable and shareable; each character owns a
//! [`StateMachinePlayer`] holding its current state, phases and parameters.
//! Transitions are evaluated in declaration order, first those leaving the
//! current state, then those from any state. While a cross-fade runs, no new
//! transition is evaluated; the fade always completes. Only the destination
//! state emits events during a fade.
use crate::blend::{
    BlendSpace1D, BlendSpace2D, ClipEvent, blend_many, events_crossed, sample_synced,
    synced_duration,
};
use crate::{AnimationClip, AnimationError, LocalPose, Skeleton};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a state plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StateMotion {
    Clip {
        clip: usize,
    },
    Blend1D {
        space: BlendSpace1D,
        parameter: String,
    },
    Blend2D {
        space: BlendSpace2D,
        parameters: [String; 2],
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub name: String,
    pub motion: StateMotion,
    #[serde(default = "one")]
    pub speed: f32,
    #[serde(default = "yes")]
    pub looping: bool,
    #[serde(default)]
    pub events: Vec<ClipEvent>,
}

fn one() -> f32 {
    1.
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    Greater {
        parameter: String,
        value: f32,
    },
    Less {
        parameter: String,
        value: f32,
    },
    Is {
        parameter: String,
        value: bool,
    },
    /// Consumed when the transition fires.
    Trigger {
        parameter: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// Source state; `None` means any state other than the destination.
    pub from: Option<String>,
    pub to: String,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Cross-fade length in seconds.
    #[serde(default)]
    pub duration: f32,
    /// Minimum normalised phase of the source before leaving (for example
    /// 0.9 to wait for the end of a one-shot).
    #[serde(default)]
    pub exit_phase: Option<f32>,
    /// Start the destination at the source phase instead of zero.
    #[serde(default)]
    pub sync_phase: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Parameter {
    Float(f32),
    Bool(bool),
    Trigger(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StateMachineError {
    NoState,
    DuplicateState(String),
    UnknownState(String),
    UnknownParameter(String),
    ParameterKind(String),
    InvalidValue(String),
    ClipOutOfRange { clip: usize, library: usize },
    Animation(AnimationError),
}

impl From<AnimationError> for StateMachineError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl std::fmt::Display for StateMachineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for StateMachineError {}

#[derive(Deserialize)]
struct MachineData {
    states: Vec<State>,
    transitions: Vec<Transition>,
    parameters: BTreeMap<String, Parameter>,
    #[serde(default)]
    entry: usize,
}

impl TryFrom<MachineData> for StateMachine {
    type Error = StateMachineError;
    fn try_from(raw: MachineData) -> Result<Self, Self::Error> {
        // The clip library is unknown here; sampling checks clip indices.
        let mut machine = Self::new(raw.states, raw.transitions, raw.parameters, usize::MAX)?;
        if raw.entry >= machine.states.len() {
            return Err(StateMachineError::InvalidValue("entry".into()));
        }
        machine.entry = raw.entry;
        Ok(machine)
    }
}

/// Validated, shareable machine definition. Deserialized machines pass the
/// same checks as [`StateMachine::new`], except clip indices, which sampling
/// verifies against the library it receives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MachineData")]
pub struct StateMachine {
    states: Vec<State>,
    transitions: Vec<Transition>,
    parameters: BTreeMap<String, Parameter>,
    entry: usize,
}

impl StateMachine {
    /// `parameters` gives each parameter its kind and initial value. The
    /// first state is the entry state. `clip_count` is the size of the clip
    /// library that will be used for sampling.
    pub fn new(
        states: Vec<State>,
        transitions: Vec<Transition>,
        parameters: BTreeMap<String, Parameter>,
        clip_count: usize,
    ) -> Result<Self, StateMachineError> {
        if states.is_empty() {
            return Err(StateMachineError::NoState);
        }
        let mut names = std::collections::BTreeSet::new();
        for s in &states {
            if !names.insert(s.name.as_str()) {
                return Err(StateMachineError::DuplicateState(s.name.clone()));
            }
            if !s.speed.is_finite() {
                return Err(StateMachineError::InvalidValue(s.name.clone()));
            }
            if s.events.iter().any(|e| !(0.0..=1.0).contains(&e.phase)) {
                return Err(StateMachineError::InvalidValue(s.name.clone()));
            }
            let clip_ok = |c: usize| {
                if c < clip_count {
                    Ok(())
                } else {
                    Err(StateMachineError::ClipOutOfRange {
                        clip: c,
                        library: clip_count,
                    })
                }
            };
            let float = |p: &String| match parameters.get(p) {
                Some(Parameter::Float(_)) => Ok(()),
                Some(_) => Err(StateMachineError::ParameterKind(p.clone())),
                None => Err(StateMachineError::UnknownParameter(p.clone())),
            };
            match &s.motion {
                StateMotion::Clip { clip } => clip_ok(*clip)?,
                StateMotion::Blend1D { space, parameter } => {
                    float(parameter)?;
                    for (_, c) in space.points() {
                        clip_ok(*c)?;
                    }
                }
                StateMotion::Blend2D {
                    space,
                    parameters: p,
                } => {
                    float(&p[0])?;
                    float(&p[1])?;
                    for (_, c) in space.points() {
                        clip_ok(*c)?;
                    }
                }
            }
        }
        for t in &transitions {
            for s in t.from.iter().chain(std::iter::once(&t.to)) {
                if !names.contains(s.as_str()) {
                    return Err(StateMachineError::UnknownState(s.clone()));
                }
            }
            if !(t.duration.is_finite() && t.duration >= 0.) {
                return Err(StateMachineError::InvalidValue(t.to.clone()));
            }
            if t.exit_phase.is_some_and(|p| !p.is_finite() || p < 0.) {
                return Err(StateMachineError::InvalidValue(t.to.clone()));
            }
            for c in &t.conditions {
                let (name, ok) = match c {
                    Condition::Greater { parameter, value }
                    | Condition::Less { parameter, value } => {
                        if !value.is_finite() {
                            return Err(StateMachineError::InvalidValue(parameter.clone()));
                        }
                        (
                            parameter,
                            matches!(parameters.get(parameter), Some(Parameter::Float(_))),
                        )
                    }
                    Condition::Is { parameter, .. } => (
                        parameter,
                        matches!(parameters.get(parameter), Some(Parameter::Bool(_))),
                    ),
                    Condition::Trigger { parameter } => (
                        parameter,
                        matches!(parameters.get(parameter), Some(Parameter::Trigger(_))),
                    ),
                };
                if !parameters.contains_key(name) {
                    return Err(StateMachineError::UnknownParameter(name.clone()));
                }
                if !ok {
                    return Err(StateMachineError::ParameterKind(name.clone()));
                }
            }
        }
        for (name, p) in &parameters {
            if let Parameter::Float(v) = p {
                if !v.is_finite() {
                    return Err(StateMachineError::InvalidValue(name.clone()));
                }
            }
        }
        Ok(Self {
            states,
            transitions,
            parameters,
            entry: 0,
        })
    }

    pub fn states(&self) -> &[State] {
        &self.states
    }

    pub fn state_index(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|s| s.name == name)
    }

    pub fn player(&self) -> StateMachinePlayer {
        StateMachinePlayer {
            current: Activity {
                state: self.entry,
                phase: 0.,
            },
            fade: None,
            parameters: self.parameters.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Activity {
    state: usize,
    /// Unwrapped normalised phase; looping states use its fractional part.
    phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    source: Activity,
    elapsed: f32,
    duration: f32,
}

/// What happened during one update.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepReport {
    /// Names of states entered, in order.
    pub entered: Vec<String>,
    /// Events emitted by the active state, in order.
    pub events: Vec<String>,
}

/// Per-character runtime of a [`StateMachine`].
#[derive(Clone, Debug, PartialEq)]
pub struct StateMachinePlayer {
    current: Activity,
    fade: Option<Fade>,
    parameters: BTreeMap<String, Parameter>,
}

impl StateMachinePlayer {
    pub fn current_state(&self) -> usize {
        self.current.state
    }

    /// Normalised phase of the current state in `[0, 1]`.
    pub fn phase(&self, machine: &StateMachine) -> f32 {
        wrap(&machine.states[self.current.state], self.current.phase)
    }

    /// Fade progress in `[0, 1]`, or `None` when no cross-fade runs.
    pub fn fade_progress(&self) -> Option<f32> {
        self.fade.map(|f| fade_weight(f.elapsed, f.duration))
    }

    pub fn set_float(&mut self, name: &str, value: f32) -> Result<(), StateMachineError> {
        if !value.is_finite() {
            return Err(StateMachineError::InvalidValue(name.to_owned()));
        }
        match self.parameters.get_mut(name) {
            Some(Parameter::Float(v)) => {
                *v = value;
                Ok(())
            }
            Some(_) => Err(StateMachineError::ParameterKind(name.to_owned())),
            None => Err(StateMachineError::UnknownParameter(name.to_owned())),
        }
    }

    pub fn set_bool(&mut self, name: &str, value: bool) -> Result<(), StateMachineError> {
        match self.parameters.get_mut(name) {
            Some(Parameter::Bool(v)) => {
                *v = value;
                Ok(())
            }
            Some(_) => Err(StateMachineError::ParameterKind(name.to_owned())),
            None => Err(StateMachineError::UnknownParameter(name.to_owned())),
        }
    }

    pub fn trigger(&mut self, name: &str) -> Result<(), StateMachineError> {
        match self.parameters.get_mut(name) {
            Some(Parameter::Trigger(v)) => {
                *v = true;
                Ok(())
            }
            Some(_) => Err(StateMachineError::ParameterKind(name.to_owned())),
            None => Err(StateMachineError::UnknownParameter(name.to_owned())),
        }
    }

    pub fn parameter(&self, name: &str) -> Option<Parameter> {
        self.parameters.get(name).copied()
    }

    fn float(&self, name: &str) -> f32 {
        match self.parameters.get(name) {
            Some(Parameter::Float(v)) => *v,
            _ => 0.,
        }
    }

    fn weights(&self, state: &State) -> Vec<(usize, f32)> {
        match &state.motion {
            StateMotion::Clip { clip } => vec![(*clip, 1.)],
            StateMotion::Blend1D { space, parameter } => space.weights(self.float(parameter)),
            StateMotion::Blend2D { space, parameters } => {
                space.weights([self.float(&parameters[0]), self.float(&parameters[1])])
            }
        }
    }

    fn advance(
        &self,
        machine: &StateMachine,
        clips: &[AnimationClip],
        activity: &mut Activity,
        dt: f32,
    ) -> Result<(f32, f32), StateMachineError> {
        let state = &machine.states[activity.state];
        let duration = synced_duration(clips, &self.weights(state))?;
        let before = activity.phase;
        if duration > f32::EPSILON {
            activity.phase += dt * state.speed / duration;
        } else {
            activity.phase = 1.;
        }
        if !state.looping {
            activity.phase = activity.phase.clamp(0., 1.);
        } else if activity.phase.abs() > 1.0e6 {
            // Keep precision: drop whole cycles far from the origin.
            let shift = activity.phase.floor();
            activity.phase -= shift;
            return Ok((before - shift, activity.phase));
        }
        Ok((before, activity.phase))
    }

    fn conditions_hold(&self, t: &Transition) -> bool {
        t.conditions.iter().all(|c| match c {
            Condition::Greater { parameter, value } => self.float(parameter) > *value,
            Condition::Less { parameter, value } => self.float(parameter) < *value,
            Condition::Is { parameter, value } => {
                matches!(self.parameters.get(parameter), Some(Parameter::Bool(b)) if b == value)
            }
            Condition::Trigger { parameter } => {
                matches!(
                    self.parameters.get(parameter),
                    Some(Parameter::Trigger(true))
                )
            }
        })
    }

    /// Advances by `dt` seconds, fires at most one transition and reports
    /// entered states and crossed events.
    pub fn update(
        &mut self,
        machine: &StateMachine,
        clips: &[AnimationClip],
        dt: f32,
    ) -> Result<StepReport, StateMachineError> {
        if !(dt.is_finite() && dt >= 0.) {
            return Err(AnimationError::InvalidDeltaTime.into());
        }
        let mut report = StepReport::default();
        let mut current = self.current;
        let (from, to) = self.advance(machine, clips, &mut current, dt)?;
        let state = &machine.states[current.state];
        report.events.extend(
            events_crossed(&state.events, from, to, state.looping)
                .into_iter()
                .map(|e| e.name.clone()),
        );
        self.current = current;

        if let Some(mut fade) = self.fade {
            let mut source = fade.source;
            self.advance(machine, clips, &mut source, dt)?;
            fade.source = source;
            fade.elapsed += dt;
            self.fade = (fade.elapsed < fade.duration).then_some(fade);
            return Ok(report);
        }

        let phase = wrap(state, self.current.phase);
        // A looping state may cross its exit phase without landing past it:
        // compare the unwrapped interval of this update.
        let reached = |exit: f32| {
            if state.looping {
                phase >= exit || (to - exit).floor() > (from - exit).floor()
            } else {
                phase >= exit
            }
        };
        let leaving = machine
            .transitions
            .iter()
            .filter(|t| t.from.as_deref() == Some(state.name.as_str()))
            .chain(
                machine
                    .transitions
                    .iter()
                    .filter(|t| t.from.is_none() && t.to != state.name),
            )
            .find(|t| t.exit_phase.is_none_or(reached) && self.conditions_hold(t))
            .cloned();
        if let Some(t) = leaving {
            for c in &t.conditions {
                if let Condition::Trigger { parameter } = c {
                    self.parameters
                        .insert(parameter.clone(), Parameter::Trigger(false));
                }
            }
            let to = machine
                .state_index(&t.to)
                .ok_or_else(|| StateMachineError::UnknownState(t.to.clone()))?;
            let source = self.current;
            self.current = Activity {
                state: to,
                phase: if t.sync_phase { phase } else { 0. },
            };
            self.fade = (t.duration > 0.).then_some(Fade {
                source,
                elapsed: 0.,
                duration: t.duration,
            });
            report.entered.push(t.to.clone());
        }
        Ok(report)
    }

    fn sample_activity(
        &self,
        machine: &StateMachine,
        clips: &[AnimationClip],
        skeleton: &Skeleton,
        activity: Activity,
    ) -> Result<LocalPose, StateMachineError> {
        let state = &machine.states[activity.state];
        let weights = self.weights(state);
        Ok(sample_synced(
            clips,
            &weights,
            skeleton,
            wrap(state, activity.phase),
            false,
        )?)
    }

    /// Current pose, including any running cross-fade. Sampling changes nothing.
    pub fn sample(
        &self,
        machine: &StateMachine,
        clips: &[AnimationClip],
        skeleton: &Skeleton,
    ) -> Result<LocalPose, StateMachineError> {
        let target = self.sample_activity(machine, clips, skeleton, self.current)?;
        match self.fade {
            None => Ok(target),
            Some(f) => {
                let source = self.sample_activity(machine, clips, skeleton, f.source)?;
                let w = fade_weight(f.elapsed, f.duration);
                Ok(blend_many(&[(&source, 1. - w), (&target, w)])?)
            }
        }
    }
}

fn wrap(state: &State, phase: f32) -> f32 {
    if state.looping {
        phase.rem_euclid(1.)
    } else {
        phase.clamp(0., 1.)
    }
}

/// Smooth fade weight with zero slope at both ends.
fn fade_weight(elapsed: f32, duration: f32) -> f32 {
    if duration <= 0. {
        return 1.;
    }
    let t = (elapsed / duration).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
