//! Headless rehearsal: alert, unknown passage, then an exclusive crossing.

use extrem_engine::npc::{
    Claim, Condition, DecisionState, Facts, Policy, Rule, WakeQueue, arbitrate,
};
use extrem_engine::{Engine, Entity, Stage};

const ALERT: u64 = 1;
const PASSAGE_OPEN: u64 = 2;
const CROSS: u16 = 10;
const INSPECT: u16 = 20;
const WAIT: u16 = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Report {
    decisions: Vec<(Entity, u16, u64)>,
    crossing: Option<Entity>,
}

fn rehearsal(passages: Option<bool>) -> Report {
    let mut engine = Engine::new();
    let policy = Policy::new(vec![
        Rule {
            id: 1,
            action: CROSS,
            priority: 3,
            condition: Condition::new(ALERT | PASSAGE_OPEN, 0).unwrap(),
        },
        Rule {
            id: 2,
            action: INSPECT,
            priority: 2,
            condition: Condition::new(ALERT, 0).unwrap(),
        },
        Rule {
            id: 3,
            action: WAIT,
            priority: 1,
            condition: Condition::new(0, 0).unwrap(),
        },
    ])
    .unwrap();
    let known = ALERT | if passages.is_some() { PASSAGE_OPEN } else { 0 };
    let values = ALERT
        | if passages == Some(true) {
            PASSAGE_OPEN
        } else {
            0
        };
    let snapshot = Facts::from_masks(known, values).unwrap();
    for _ in 0..3 {
        let actor = engine.world_mut().spawn(policy.track(Facts::default()));
        engine.world_mut().insert(actor, snapshot).unwrap();
    }
    engine.world_mut().insert_resource(Report::default());
    engine
        .app_mut()
        .add_systems(Stage::FixedUpdate, move |world, time| {
            let mut work = WakeQueue::new(3);
            for (actor, _) in world.iter::<Facts>() {
                work.schedule(actor, time.fixed_step).unwrap();
            }
            let mut claims = Vec::new();
            let mut report = Report::default();
            for _ in 0..3 {
                let Some(actor) = work.pop_due(time.fixed_step) else {
                    break;
                };
                let facts = *world.get::<Facts>(actor).unwrap();
                let state = world.get_mut::<DecisionState>(actor).unwrap();
                state.observe(facts);
                let intent = state.choose(None).unwrap().unwrap();
                let missing = state.explain(1).unwrap().missing;
                report.decisions.push((actor, intent.action, missing));
                if intent.action == CROSS {
                    claims.push(Claim {
                        actor,
                        resource: 1,
                        priority: intent.priority,
                    });
                }
            }
            report.crossing = arbitrate(claims).get(&1).copied();
            world.insert_resource(report);
        });
    let dt = engine.config().fixed_delta_seconds;
    engine
        .tick(dt)
        .expect("one headless fixed step must succeed");
    engine.world().get_resource::<Report>().unwrap().clone()
}

fn main() {
    for value in [None, Some(false), Some(true)] {
        let report = rehearsal(value);
        println!(
            "open={value:?} decisions={:?} passage_reserved={}",
            report.decisions,
            report.crossing.is_some()
        );
    }
}

#[test]
fn fixed_step_rehearsal_preserves_uncertainty_and_arbitrates_crossing() {
    let unknown = rehearsal(None);
    assert_eq!(unknown.decisions.len(), 3);
    assert!(
        unknown
            .decisions
            .iter()
            .all(|d| d.1 == INSPECT && d.2 == PASSAGE_OPEN)
    );
    assert_eq!(unknown.crossing, None);
    let closed = rehearsal(Some(false));
    assert!(closed.decisions.iter().all(|d| d.1 == INSPECT && d.2 == 0));
    assert_eq!(closed.crossing, None);
    let open = rehearsal(Some(true));
    assert!(open.decisions.iter().all(|d| d.1 == CROSS && d.2 == 0));
    assert_eq!(open.crossing, Some(open.decisions[0].0));
    assert_eq!(open, rehearsal(Some(true)));
}
