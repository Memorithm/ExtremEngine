use super::*;

fn rule(id: u16, priority: i16, yes: u64, no: u64) -> Rule {
    Rule {
        id,
        action: id + 100,
        priority,
        condition: Condition::new(yes, no).unwrap(),
    }
}

#[test]
fn unknown_observation_is_not_negative_evidence() {
    let c = Condition::new(1, 2).unwrap();
    let a = c.assess(Facts::from_masks(1, 1).unwrap());
    assert_eq!(a.missing, 2);
    assert_eq!(a.contradicted, 0);
    assert!(!a.eligible());
    let a = c.assess(Facts::from_masks(1, 0).unwrap());
    assert_eq!(a.missing, 2);
    assert_eq!(a.contradicted, 1);
    assert!(c.assess(Facts::from_masks(3, 1).unwrap()).eligible());
}

#[test]
fn validates_inputs_and_policy_limits() {
    assert_eq!(
        Facts::from_masks(1, 2),
        Err(PolicyError::ValueWithoutObservation)
    );
    assert_eq!(
        Condition::new(3, 2),
        Err(PolicyError::ContradictoryCondition)
    );
    assert!(matches!(
        Policy::new(vec![rule(1, 2, 0, 0), rule(1, 3, 0, 0)]),
        Err(PolicyError::DuplicateRuleId)
    ));
    assert!(matches!(
        Policy::new((0..65).map(|id| rule(id, 0, 0, 0)).collect()),
        Err(PolicyError::TooManyRules)
    ));
    let p = Policy::new((0..64).map(|id| rule(id, id as i16, 1 << 63, 0)).collect()).unwrap();
    let mut state = p.track(Facts::default());
    assert_eq!(state.choose(None).unwrap(), None);
    assert_eq!(
        state.observe(Facts::from_masks(1 << 63, 1 << 63).unwrap()),
        64
    );
    assert_eq!(state.choose(None).unwrap().unwrap().rule, 63);
}

#[test]
fn advisory_scores_cannot_override_gates_or_authored_priority() {
    let p = Policy::new(vec![
        rule(9, 3, 0, 0),
        rule(5, 2, 0, 0),
        rule(8, 3, 0, 0),
        rule(1, 9, 1, 0),
    ])
    .unwrap();
    let s = p.track(Facts::default());
    assert_eq!(s.choose(None).unwrap().unwrap().rule, 8);
    assert_eq!(
        s.choose(Some(&[i16::MAX, i16::MAX, i16::MIN, 1]))
            .unwrap()
            .unwrap()
            .rule,
        9
    );
    assert_eq!(
        s.choose(Some(&[1])),
        Err(PolicyError::WrongPreferenceLength)
    );
    assert_eq!(s.explain(1).unwrap().missing, 1);
    assert_eq!(s.explain(2), None);
}

fn pack(values: &[u8; 6]) -> Facts {
    let mut known = 0;
    let mut yes = 0;
    for (i, &v) in values.iter().enumerate() {
        if v != 0 {
            known |= 1 << i;
        }
        if v == 2 {
            yes |= 1 << i;
        }
    }
    Facts::from_masks(known, yes).unwrap()
}

fn oracle(v: [u8; 6]) -> u16 {
    if v[0] == 2 && v[2] == 2 && v[4] == 2 && v[1] == 1 {
        10
    } else if v[0] == 2 && v[2] == 2 {
        20
    } else if v[0] == 2 && v[1] == 2 && v[2] == 1 {
        30
    } else if v[0] == 2 {
        40
    } else if v[4] == 2 && v[5] == 2 && v[1] == 1 {
        50
    } else if v[0] == 1 {
        60
    } else {
        70
    }
}

#[test]
fn sparse_recheck_matches_independent_scalar_rules() {
    let p = Policy::new(vec![
        rule(10, 7, 0b010101, 0b000010),
        rule(20, 6, 0b000101, 0),
        rule(30, 5, 0b000011, 0b000100),
        rule(40, 4, 0b000001, 0),
        rule(50, 3, 0b110000, 0b000010),
        rule(60, 2, 0, 0b000001),
        rule(70, 1, 0, 0),
    ])
    .unwrap();
    let mut changes = 0;
    for case in 0..3_usize.pow(6) {
        let v = std::array::from_fn(|i| (case / 3_usize.pow(i as u32) % 3) as u8);
        let mut state = p.track(pack(&v));
        assert_eq!(state.choose(None).unwrap().unwrap().rule, oracle(v));
        assert_eq!(state.observe(pack(&v)), 0);
        for i in 0..6 {
            for next in 0..3 {
                if next == v[i] {
                    continue;
                }
                let mut next_v = v;
                next_v[i] = next;
                let mut fork = state.clone();
                assert!(fork.observe(pack(&next_v)) < 7);
                assert_eq!(fork.choose(None).unwrap().unwrap().rule, oracle(next_v));
                changes += 1;
            }
        }
    }
    assert_eq!(changes, 8_748);
}

#[test]
fn bounded_agenda_coalesces_without_postponing_or_evicting() {
    let mut q = WakeQueue::new(3);
    q.schedule(3, 9).unwrap();
    q.schedule(2, 5).unwrap();
    q.schedule(1, 5).unwrap();
    assert_eq!(q.schedule(4, 1), Err(WakeQueueFull));
    q.schedule(3, 4).unwrap();
    q.schedule(3, 8).unwrap();
    assert_eq!(q.pending(), 3);
    assert_eq!(q.pop_due(3), None);
    assert_eq!(q.pop_due(5), Some(3));
    assert_eq!(q.pop_due(5), Some(1));
    assert!(q.cancel(2));
    assert!(!q.cancel(2));
    assert_eq!(q.pop_due(99), None);
    assert_eq!(q.pending(), 0);
}

#[test]
fn ten_thousand_wakes_have_stable_order_under_a_fixed_dispatch_budget() {
    let mut q = WakeQueue::new(10_000);
    for id in (0..10_000u32).rev() {
        q.schedule(id, 1).unwrap();
        q.schedule(id, 2).unwrap();
    }
    let mut next = 0;
    for tick in 1..=79 {
        for _ in 0..128 {
            if let Some(id) = q.pop_due(tick) {
                assert_eq!(id, next);
                next += 1;
            }
        }
    }
    assert_eq!(next, 10_000);
    assert_eq!(q.pending(), 0);
}

#[test]
fn reservation_winners_are_independent_of_iteration_order() {
    let claims = [
        Claim {
            actor: 2,
            resource: 9,
            priority: 1,
        },
        Claim {
            actor: 3,
            resource: 9,
            priority: 7,
        },
        Claim {
            actor: 4,
            resource: 10,
            priority: 1,
        },
        Claim {
            actor: 1,
            resource: 9,
            priority: 7,
        },
    ];
    let expected = BTreeMap::from([(9, 1), (10, 4)]);
    assert_eq!(arbitrate(claims), expected);
    assert_eq!(arbitrate(claims.into_iter().rev()), expected);
}
