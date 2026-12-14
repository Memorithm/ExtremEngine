use extrem_render::{RenderGraph, RenderGraphError};
use std::sync::Arc;

#[test]
fn shared_inputs_and_optional_readback() -> Result<(), RenderGraphError> {
    let mut g = RenderGraph::new();
    let display = g.add_pass("display");
    let capture = g.add_pass("readback");
    let reflection = g.add_pass("reflection");
    let depth = g.add_pass("depth");
    g.add_dependency(display, reflection)?;
    g.add_dependency(display, depth)?;
    g.add_dependency(reflection, depth)?;
    g.add_dependency(capture, depth)?;

    let full = g.compile_shared()?;
    assert_eq!(g.required_passes(&[capture])?, [depth, capture]);
    assert_eq!(g.required_passes(&[display])?, [depth, reflection, display]);
    assert_eq!(
        g.required_passes(&[capture, display, capture])?,
        full.execution_order
    );
    assert!(g.required_passes(&[])?.is_empty());
    assert!(Arc::ptr_eq(&full, &g.compile_shared()?));

    g.remove_dependency(display, reflection)?;
    assert_eq!(g.required_passes(&[display])?, [depth, display]);
    assert_eq!(full.execution_order, [depth, reflection, display, capture]);
    Ok(())
}

#[test]
fn discarded_cycles_and_unknown_roots_are_errors() -> Result<(), RenderGraphError> {
    let mut g = RenderGraph::new();
    let screen = g.add_pass("screen");
    let unused = g.add_pass("unused");
    let mut other = g.clone();
    let missing = other.add_pass("foreign");
    g.add_dependency(unused, unused)?;
    let cycle = Err(RenderGraphError::Cycle(unused));
    assert_eq!(g.required_passes(&[screen]), cycle);
    assert_eq!(g.required_passes(&[]), cycle);
    assert!(g.cached_plan().is_none());
    g.remove_dependency(unused, unused)?;
    assert_eq!(
        g.required_passes(&[screen, missing]),
        Err(RenderGraphError::MissingPass(missing))
    );
    assert_eq!(g.required_passes(&[screen])?, [screen]);
    Ok(())
}

#[test]
fn every_four_pass_dag_in_a_fixed_topological_order() -> Result<(), RenderGraphError> {
    // All six possible edges, with insertion order opposite to dependency order.
    let edges = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
    for mask in 0..64 {
        let mut g = RenderGraph::new();
        let ids = ["a", "b", "c", "d"].map(|name| g.add_pass(name));
        let mut inputs = [0_u32; 4];
        for (bit, (to, from)) in edges.into_iter().enumerate() {
            if mask & (1 << bit) != 0 {
                g.add_dependency(ids[to], ids[from])?;
                inputs[to] |= 1 << from;
            }
        }
        let plan = g.compile_shared()?;
        for roots in 0_u32..16 {
            // Independent oracle using a fixed point on four-bit masks.
            let mut live = roots;
            loop {
                let before = live;
                for (i, &deps) in inputs.iter().enumerate() {
                    if before & (1 << i) != 0 {
                        live |= deps;
                    }
                }
                if before == live {
                    break;
                }
            }
            let mut selected = Vec::new();
            let mut expected = Vec::new();
            for (i, &id) in ids.iter().enumerate() {
                if roots & (1 << i) != 0 {
                    selected.push(id);
                }
                if live & (1 << i) != 0 {
                    expected.push(id);
                }
            }
            let mut ordered = plan.execution_order.clone();
            ordered.retain(|id| expected.contains(id));
            assert_eq!(g.required_passes(&selected)?, ordered);
        }
    }
    Ok(())
}
