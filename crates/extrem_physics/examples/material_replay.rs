//! Paired material replays with one removed contact and the same weather.
use extrem_physics::bark::{Axis, Backend, Trial};
use extrem_physics::impact::Material;

fn main() {
    let mut args = std::env::args().skip(1);
    let resume = match args.next().as_deref() {
        None => false,
        Some("--resume") if args.next().is_none() => true,
        _ => panic!("expected material_replay [--resume]"),
    };
    println!(
        "material,connected,step,tree,insert_1,insert_2,east_flux,east_used,stem_flame,east_flame,input,reaction,cooling,boundary,clipped"
    );
    for material in [
        Material::Steel,
        Material::Glass,
        Material::Masonry,
        Material::Soil,
    ] {
        for connected in [false, true] {
            let mut t = Trial::bridge(material, connected).unwrap();
            let mut flow = None;
            let mut stem = None;
            let mut east = None;
            for step in 1..=360 {
                if step == 66 && resume {
                    let bytes = t.checkpoint().unwrap();
                    let mut fresh = Trial::bridge(material, connected).unwrap();
                    fresh.restore(&bytes, Backend::Portable).unwrap();
                    assert_eq!(fresh, t);
                    t = fresh;
                }
                let before = if step == 1 { 0 } else { t.heat() };
                assert!(t.advance(Backend::Native));
                let b = t.budget();
                assert!(b.closes(before, t.heat()));
                let trunk = t.response(Axis::Stem).flame;
                let branch = t.response(Axis::East).flame;
                if b.east_flux > 0 {
                    flow.get_or_insert(step);
                }
                if trunk > 0 {
                    stem.get_or_insert(step);
                }
                if branch > 0 {
                    east.get_or_insert(step);
                }
                if step < 3 || !connected {
                    assert_eq!((b.east_flux, t.east_used(), branch), (0, 0, 0));
                }
                println!(
                    "{material:?},{},{}",
                    u8::from(connected),
                    t.material_record()
                );
            }
            assert_eq!(flow.is_some(), connected);
            eprintln!(
                "{material:?} connected={connected} flow={flow:?} stem={stem:?} east={east:?} used={}",
                t.east_used()
            );
        }
    }
}
