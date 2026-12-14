//! Bounded simulation DAG. Each bit is a task id. All earlier waves must retire
//! before the next one is exposed. Graph compilation and claim queues own no heap.
//! Plugs into caller-owned workers; rendering retains its own RenderGraph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    TooMany,
    UnknownDependency,
    Cycle,
}
#[derive(Clone, Debug)]
pub struct TaskPlan {
    masks: [u64; 64],
    len: usize,
}
impl TaskPlan {
    pub fn compile(deps: &[u64]) -> Result<Self, PlanError> {
        if deps.len() > 64 {
            return Err(PlanError::TooMany);
        }
        let mut todo = if deps.len() == 64 {
            u64::MAX
        } else {
            (1u64 << deps.len()) - 1
        };
        if deps.iter().any(|d| d & !todo != 0) {
            return Err(PlanError::UnknownDependency);
        }
        let mut plan = Self {
            masks: [0; 64],
            len: 0,
        };
        while todo != 0 {
            let mut candidates = todo;
            let mut ready = 0;
            while candidates != 0 {
                let id = candidates.trailing_zeros();
                candidates &= candidates - 1;
                if deps[id as usize] & todo == 0 {
                    ready |= 1u64 << id;
                }
            }
            if ready == 0 {
                return Err(PlanError::Cycle);
            }
            plan.masks[plan.len] = ready;
            plan.len += 1;
            todo &= !ready;
        }
        Ok(plan)
    }
    pub fn waves(&self) -> &[u64] {
        &self.masks[..self.len]
    }
    pub fn serial(&self, mut visit: impl FnMut(usize)) {
        for &mask in self.waves() {
            let mut bits = mask;
            while bits != 0 {
                visit(bits.trailing_zeros() as usize);
                bits &= bits - 1;
            }
        }
    }
}

#[cfg(target_has_atomic = "64")]
mod stealing {
    use std::sync::atomic::{AtomicU64, Ordering};
    #[repr(C, align(64))]
    struct Queue(AtomicU64);
    /// A wave, not a completion barrier. Join or fence every worker before
    /// consuming outputs. A worker claims from its low end, thieves from the high end.
    pub struct Claims<const W: usize>([Queue; W]);
    impl<const W: usize> Claims<W> {
        pub fn new(mut ready: u64) -> Option<Self> {
            if W == 0 || W > 64 {
                return None;
            }
            let mut queues = [0u64; W];
            let mut owner = 0;
            while ready != 0 {
                queues[owner] |= 1u64 << ready.trailing_zeros();
                ready &= ready - 1;
                owner = (owner + 1) % W;
            }
            Some(Self(queues.map(|mask| Queue(AtomicU64::new(mask)))))
        }
        pub fn claim(&self, worker: usize) -> Option<usize> {
            if worker >= W {
                return None;
            }
            for offset in 0..W {
                let queue = &self.0[(worker + offset) % W].0;
                let mut pending = queue.load(Ordering::Relaxed);
                while pending != 0 {
                    let bit = if offset == 0 {
                        pending.trailing_zeros()
                    } else {
                        63 - pending.leading_zeros()
                    };
                    // Only the bit is handed off. Output publication belongs to the join.
                    match queue.compare_exchange_weak(
                        pending,
                        pending & !(1u64 << bit),
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => return Some(bit as usize),
                        Err(retry) => pending = retry,
                    }
                }
            }
            None
        }
    }
}
#[cfg(target_has_atomic = "64")]
pub use stealing::Claims;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_levels() {
        let g = TaskPlan::compile(&[0, 0, 3, 1, 12]).unwrap();
        assert_eq!(g.waves(), &[3, 12, 16]);
        let mut order = Vec::new();
        g.serial(|i| order.push(i));
        assert_eq!(order, [0, 1, 2, 3, 4]);
        assert_eq!(TaskPlan::compile(&[2, 1]).unwrap_err(), PlanError::Cycle);
        assert_eq!(
            TaskPlan::compile(&[2]).unwrap_err(),
            PlanError::UnknownDependency
        );
        assert_eq!(TaskPlan::compile(&[1]).unwrap_err(), PlanError::Cycle);
        assert_eq!(TaskPlan::compile(&[0; 65]).unwrap_err(), PlanError::TooMany);
        assert_eq!(TaskPlan::compile(&[0; 64]).unwrap().waves(), &[u64::MAX]);
    }
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn other_workers_can_take_an_idle_queue() {
        assert!(Claims::<0>::new(0).is_none());
        let q = Claims::<2>::new(15).unwrap();
        assert_eq!(q.claim(2), None);
        assert_eq!(
            [q.claim(0), q.claim(0), q.claim(0), q.claim(0), q.claim(0)],
            [Some(0), Some(2), Some(3), Some(1), None]
        );
    }
}
