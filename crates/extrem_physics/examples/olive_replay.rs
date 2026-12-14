//! Reproducible, renderer-independent trace. One CSV record per 30 Hz tick.
//! The first 192 ticks cover the 128 captured frames starting at impact.
use extrem_physics::bark::{Backend, Olive, Tissue};
use std::io::{self, Write};

#[derive(Clone, Copy)]
struct Trial {
    name: &'static str,
    impulse: u8,
    cavity: Option<u8>,
    continuing: u8,
    shower: u32,
}

const WET: Trial = Trial {
    name: "wet",
    impulse: 80,
    cavity: None,
    continuing: 0,
    shower: 0,
};
const DRY: Trial = Trial {
    name: "dry",
    impulse: 80,
    cavity: Some(8),
    continuing: 250,
    shower: 111,
};
const TRIALS: [Trial; 6] = [
    WET,
    Trial {
        name: "split",
        impulse: 255,
        ..WET
    },
    DRY,
    Trial {
        name: "dry-short",
        continuing: 0,
        ..DRY
    },
    Trial {
        name: "dry-no-rain",
        shower: u32::MAX,
        ..DRY
    },
    Trial {
        name: "no-pocket",
        cavity: None,
        ..DRY
    },
];

fn run(trial: Trial, out: &mut impl Write) -> io::Result<Olive> {
    let mut t = Olive::new(Tissue {
        moisture: 156,
        cavity: trial.cavity,
    })
    .unwrap();
    let dose = t.strike(trial.impulse, trial.continuing);
    assert!(dose.closes(0, t.heat()));
    let initial = t.fuel();
    for i in 0..360 {
        let rain = if i < trial.shower {
            0
        } else if trial.shower == 0 {
            85
        } else {
            255
        };
        let old = t.heat();
        let fuel = t.fuel();
        let b = t.tick(rain, 20, false, Backend::Native);
        assert!(b.closes(old, t.heat()) && t.fuel() <= fuel);
        let r = t.response();
        writeln!(
            out,
            "{},{},{rain},{},{},{},{},{},{},{},{},{},{},{},{}",
            trial.name,
            i + 1,
            t.opening()[6],
            t.heat(),
            initial - t.fuel(),
            r.vapour,
            r.smoke,
            r.flame,
            if i == 0 { dose.input } else { 0 },
            b.reaction,
            b.cooling,
            b.boundary,
            b.clipped + if i == 0 { dose.clipped } else { 0 },
            t.source_position()[1]
        )?;
    }
    Ok(t)
}

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "case,tick,rain,gap6,heat,used,vapour,smoke,flame,input,reaction,cooling,boundary,clip,y"
    )?;
    for trial in TRIALS {
        run(trial, &mut out)?;
    }
    out.flush()
}

#[test]
fn wet_and_split_csv_differ_only_in_name_and_opening() {
    let mut a = Vec::new();
    let mut b = Vec::new();
    let wet = run(TRIALS[0], &mut a).unwrap();
    let split = run(TRIALS[1], &mut b).unwrap();
    assert_ne!(wet.opening(), split.opening());
    let a = String::from_utf8(a).unwrap();
    let b = String::from_utf8(b).unwrap();
    assert_eq!(a.lines().count(), 360);
    assert_eq!(b.lines().count(), 360);
    for (x, y) in a.lines().zip(b.lines()) {
        let weather = x.split(',').skip(1).take(2);
        assert!(weather.eq(y.split(',').skip(1).take(2)));
        assert!(x.split(',').skip(4).eq(y.split(',').skip(4)));
    }
}

#[test]
fn controls_cover_all_six_traces_and_post_strike_budgets() {
    for trial in TRIALS {
        let mut csv = Vec::new();
        let tree = run(trial, &mut csv).unwrap();
        let text = std::str::from_utf8(&csv).unwrap();
        let mut heat = 0_u32;
        let mut consumed = 0;
        let mut peak = 0;
        assert_eq!(text.lines().count(), 360);
        for (index, line) in text.lines().enumerate() {
            let mut fields = line.split(',');
            assert_eq!(fields.next(), Some(trial.name));
            let v: Vec<u32> = fields.map(|x| x.parse().unwrap()).collect();
            assert_eq!(v.len(), 14);
            assert_eq!(v[0] as usize, index + 1);
            assert_eq!(heat + v[8] + v[9], v[3] + v[10] + v[11] + v[12]);
            assert!(v[4] >= consumed);
            heat = v[3];
            consumed = v[4];
            peak = peak.max(v[7]);
        }
        assert_eq!(tree.heat(), heat);
        match trial.name {
            "wet" | "split" | "dry-short" => assert_eq!(peak, 0),
            "dry" => {
                assert!(peak > 0);
                assert_eq!(tree.response().flame, 0);
            }
            "dry-no-rain" => assert!(peak > 0),
            "no-pocket" => assert_eq!(tree.position(extrem_physics::bark::Axis::Pocket, 0), None),
            _ => unreachable!(),
        }
    }
}
