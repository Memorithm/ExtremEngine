//! Deterministic material indices. Emit one row per complete 30 Hz update.
use extrem_physics::bark::{Axis, Backend, Case, Trial};

fn main() {
    eprintln!(
        "backend={} steps=360 hz=30 seed=none",
        Backend::Native.name()
    );
    println!(
        "case,step,rain,gap6,heat,water,fuel,input,reaction,cooling,boundary,clip,water_in,evaporated,consumed,east_flux,east_used,stem_flame,east_flame,smoke,vapour,flame"
    );
    for case in Case::ALL {
        let mut trial = Trial::new(case);
        let mut stem = None;
        let mut east = None;
        let mut first_flow = None;
        let mut last = 0;
        for step in 1..=360 {
            assert!(trial.advance(Backend::Native));
            if trial.budget().east_flux > 0 {
                first_flow.get_or_insert(step);
            }
            if trial.response(Axis::Stem).flame > 0 {
                stem.get_or_insert(step);
            }
            if trial.response(Axis::East).flame > 0 {
                east.get_or_insert(step);
            }
            if trial.tree().response().flame > 0 {
                last = step;
            }
            if step == 192 || step == 360 {
                eprintln!(
                    "{case:?} step={step} gap={} flux={first_flow:?} stem={stem:?} east={east:?} last={last} east_used={}",
                    trial.tree().opening()[6],
                    trial.east_used()
                );
            }
            println!("{}", trial.record());
        }
    }
}
