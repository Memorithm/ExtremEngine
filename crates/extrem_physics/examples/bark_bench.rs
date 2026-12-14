//! Paired benchmark. All initialization, checksums and comparisons are outside timed loops.
use extrem_kernels::{Backend, Line};
use extrem_physics::bark::{Bark, Olive, Tissue};
use std::hint::black_box;
use std::time::Instant;

const ROWS: usize = 256;
const TICKS: usize = 180;
const TRIALS: usize = 21;
type Times = [u128; TICKS];
fn kernel(which: Backend) -> (Times, Vec<Line>) {
    let mut state: Vec<_> = (0..ROWS)
        .map(|k| Line(std::array::from_fn(|i| (k * 1931 + i * 251) as u16)))
        .collect();
    let add = black_box(Line([191; 32]));
    let loss = black_box(Line([188; 32]));
    let mut measurements = [0; TICKS];
    for ns in &mut measurements {
        let t = Instant::now();
        for v in &mut state {
            *v = which.transport(v, &add, &loss);
        }
        black_box(&state);
        *ns = t.elapsed().as_nanos();
    }
    (measurements, state)
}
fn model(which: Backend) -> (Times, Vec<Bark>) {
    let mut trees: Vec<_> = (0..ROWS)
        .map(|j| {
            let mut b = Bark::new(Tissue {
                moisture: (j * 43) as u8,
                cavity: (j % 2 == 0).then_some((j % 21) as u8),
            })
            .unwrap();
            b.strike((j * 67) as u8);
            b
        })
        .collect();
    let mut measurements = [0; TICKS];
    for (i, ns) in measurements.iter_mut().enumerate() {
        let t = Instant::now();
        for b in &mut trees {
            b.tick(if i >= 126 { 255 } else { 0 }, (i * 5) as u8, false, which);
        }
        black_box(&trees);
        *ns = t.elapsed().as_nanos();
    }
    (measurements, trees)
}
fn olive(which: Backend) -> (Times, Vec<Olive>) {
    let mut trees: Vec<_> = (0..ROWS)
        .map(|j| {
            let mut b = Olive::new(Tissue {
                moisture: (j * 43) as u8,
                cavity: (j % 2 == 0).then_some((j % 21) as u8),
            })
            .unwrap();
            b.strike(255, (j * 67) as u8);
            b
        })
        .collect();
    let mut measurements = [0; TICKS];
    for (i, ns) in measurements.iter_mut().enumerate() {
        let t = Instant::now();
        for b in &mut trees {
            b.tick(if i >= 126 { 255 } else { 0 }, (i * 5) as u8, false, which);
        }
        black_box(&trees);
        *ns = t.elapsed().as_nanos();
    }
    (measurements, trees)
}
fn report<T: Eq>(what: &str, run: fn(Backend) -> (Times, T)) {
    use Backend::*;
    let mut rows = [
        Vec::with_capacity(TRIALS * TICKS),
        Vec::with_capacity(TRIALS * TICKS),
    ];
    let mut paired = [0.0f64; TRIALS];
    for i in 0..=TRIALS {
        let (a, b) = if i % 2 == 0 {
            (Portable, Native)
        } else {
            (Native, Portable)
        };
        let (first, l) = run(a);
        let (second, r) = run(b);
        assert!(l == r, "backend divergence in {what}");
        if i == 0 {
            continue;
        }
        let (rust, native) = if a == Portable {
            (first, second)
        } else {
            (second, first)
        };
        rows[0].extend_from_slice(&rust);
        rows[1].extend_from_slice(&native);
        paired[i - 1] =
            rust.iter().sum::<u128>() as f64 / native.iter().sum::<u128>().max(1) as f64;
    }
    for (backend, mut durations) in [Portable, Native].into_iter().zip(rows) {
        if std::env::var_os("BARK_RAW").is_some() {
            for (i, t) in durations.iter().enumerate() {
                eprintln!("{what},{},{},{},{t}", backend.name(), i / TICKS, i % TICKS);
            }
        }
        let count = durations.len();
        durations.sort_unstable();
        let pct = |p: usize| durations[(count * p).div_ceil(100) - 1];
        let rate = (ROWS * count) as f64 * 1e9 / durations.iter().sum::<u128>().max(1) as f64;
        println!(
            "{what} {} p50_ns={} p95_ns={} p99_ns={} iqr_ns={} rows_s={rate:.0}",
            backend.name(),
            pct(50),
            pct(95),
            pct(99),
            pct(75) - pct(25)
        );
    }
    paired.sort_by(f64::total_cmp);
    println!("{what} median_paired_ratio={:.4}", paired[TRIALS / 2]);
}
fn main() {
    println!("rows={ROWS} ticks={TICKS} paired_trials={TRIALS} warmup_pairs=1");
    report("transport", kernel);
    report("bark", model);
    println!("olive_bytes={}", size_of::<Olive>());
    report("olive", olive);
}
