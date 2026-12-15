//! Reproducible, renderer-independent workshop negative. Metres, Y up.
//! A record is a literal tag and fixed numeric fields, never executable code.
use super::*;
use extrem_gpu::{ParticleKind, PbrMaterial, SurfacePattern};
use extrem_physics::{
    environment::{COLS, ROWS, STEP},
    impact::Material,
};
use std::io::Write;

pub(super) fn export(path: Option<String>, tick: Option<String>) -> Result<()> {
    let path = path.ok_or("missing output file")?;
    let tick = tick.as_deref().unwrap_or("104").parse::<u32>()?;
    let bytes = develop(tick)?;
    // Refuse to truncate an existing scene, export or symlink.
    let mut file = std::fs::File::create_new(path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}
fn develop(tick: u32) -> Result<Vec<u8>> {
    if tick > 1200 {
        return Err("tick outside 0..=1200".into());
    }
    let mut w = World::new();
    let scene = model::workshop(&mut w)?;
    let dir = std::env::current_exe()?
        .parent()
        .ok_or("missing studio folder")?
        .join("Scenes");
    let studio = Studio::install(&mut w, scene, dir)?;
    studio.sync_lighting(&mut w)?;
    let (mut run, mut w) = play::Session::start(&studio, &w)?;
    run.workshop();
    for _ in 0..tick {
        run.update(&mut w, &Input::default(), STEP, false)
    }
    if run.tick != u64::from(tick) {
        return Err("simulation desynchronised".into());
    }
    let mut out = Vec::new();
    let p = run.climate.pool.as_ref().ok_or("missing pool")?;
    let c = p.center;
    let wind = run.climate.front().wind_at(c);
    writeln!(
        out,
        "EX14 {tick} {COLS} {ROWS} {} {} {} {} {} {} {}",
        c.x, c.y, c.z, p.size.x, p.size.z, wind.x, wind.z
    )?;
    for z in 0..ROWS {
        write!(out, "H")?;
        for x in 0..COLS {
            let y = p
                .field
                .height(x as f32 / (COLS - 1) as f32, z as f32 / (ROWS - 1) as f32)
                .ok_or("invalid height")?;
            write!(out, " {y}")?;
        }
        writeln!(out)?;
    }
    let mut solids: Vec<_> = w.iter::<Material>().collect();
    solids.sort_by_key(|&(id, _)| id.index());
    for (id, m) in solids {
        let t = w.get::<Transform>(id).ok_or("missing transform")?;
        let pos = t.translation;
        let s = t.scale;
        let q = t.rotation;
        let kind = if w
            .get::<PbrMaterial>(id)
            .is_some_and(|s| s.pattern == SurfacePattern::Foliage)
        {
            "Olive"
        } else {
            match m {
                Material::Wood => "Wood",
                Material::Masonry => "Stone",
                Material::Steel => "Steel",
                Material::Soil => "Sand",
                Material::Glass => "Glass",
            }
        };
        let moving = u8::from(w.get::<extrem_engine::Velocity>(id).is_some());
        writeln!(
            out,
            "{kind} {moving} {} {} {} {} {} {} {} {} {} {}",
            pos.x, pos.y, pos.z, s.x, s.y, s.z, q.w, q.x, q.y, q.z
        )?;
    }
    for drop in run.impacts.particles() {
        let kind = match drop.kind {
            ParticleKind::Crown if drop.phase == 0. => "Crown",
            ParticleKind::Splash => "Drop",
            _ => continue,
        };
        let [x, y, z] = drop.position;
        writeln!(
            out,
            "{kind} {x} {y} {z} {} {} {}",
            drop.radius, drop.age, drop.opacity
        )?;
    }
    // One shared mesh for every tree. Indices are local, zero-based.
    for v in studio.olive.vertices() {
        let [x, y, z] = v.position;
        let [r, g, b] = v.color;
        writeln!(out, "V {x} {y} {z} {r} {g} {b}")?;
    }
    for tri in studio.olive.indices().chunks_exact(3) {
        writeln!(out, "F {} {} {}", tri[0], tri[1], tri[2])?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_tick_has_the_two_entries_and_all_solids() -> Result<()> {
        let bytes = develop(104)?;
        let snap = std::str::from_utf8(&bytes)?;
        let count = |prefix: &str| snap.lines().filter(|l| l.starts_with(prefix)).count();
        assert_eq!(count("H "), ROWS);
        assert!(
            snap.lines()
                .filter(|l| l.starts_with("H "))
                .all(|l| l.split_whitespace().count() == COLS + 1)
        );
        assert_eq!(count("Crown "), 2);
        assert!(count("Drop ") > 80);
        assert_eq!(count("Olive "), 13);
        assert_eq!(count("Wood 1 "), 1);
        assert_eq!(count("Steel 1 "), 3);
        assert_eq!(count("Stone 1 "), 1);
        assert!(snap.lines().all(|l| {
            l.split_whitespace()
                .skip(1)
                .all(|s| s.parse::<f32>().is_ok_and(f32::is_finite))
        }));
        assert_eq!(bytes, develop(104)?);
        assert!(develop(1201).is_err());
        Ok(())
    }
}
