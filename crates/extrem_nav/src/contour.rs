//! Region outlines traced along cell edges, then simplified.

use crate::NULL_AREA;
use crate::compact::CompactHeightfield;

pub(crate) const REGION_MASK: i32 = 0xffff;
pub(crate) const AREA_BORDER: i32 = 0x2_0000;

/// Outline vertex in voxel units: `[x, y, z, flags]`. The low 16 flag bits
/// hold the region across the edge that starts at this vertex (0 for a wall).
pub(crate) type ContourVertex = [i32; 4];

#[derive(Clone, Debug)]
pub(crate) struct Contour {
    pub vertices: Vec<ContourVertex>,
    pub region: u16,
    pub area: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ContourSet {
    pub contours: Vec<Contour>,
    /// Outlines discarded because they wound the wrong way.
    pub skipped: usize,
}

pub(crate) fn build_contours(
    chf: &CompactHeightfield,
    max_error: f32,
    max_edge_len: i32,
) -> ContourSet {
    let mut flags = vec![0u8; chf.spans.len()];
    for z in 0..chf.depth {
        for x in 0..chf.width {
            for i in chf.column(x, z) {
                let reg = chf.spans[i].reg;
                if reg == 0 {
                    continue;
                }
                let mut same = 0u8;
                for dir in 0..4 {
                    let r = chf
                        .neighbor(x, z, i, dir)
                        .map_or(0, |(_, _, ai)| chf.spans[ai].reg);
                    if r == reg {
                        same |= 1 << dir;
                    }
                }
                flags[i] = same ^ 0xf;
            }
        }
    }

    let mut set = ContourSet::default();
    for z in 0..chf.depth {
        for x in 0..chf.width {
            for i in chf.column(x, z) {
                if flags[i] == 0 || flags[i] == 0xf {
                    flags[i] = 0;
                    continue;
                }
                let reg = chf.spans[i].reg;
                if reg == 0 || chf.areas[i] == NULL_AREA {
                    continue;
                }
                let raw = walk_contour(chf, x, z, i, &mut flags);
                let mut simplified = simplify_contour(&raw, max_error, max_edge_len);
                remove_degenerate_segments(&mut simplified);
                if simplified.len() < 3 {
                    continue;
                }
                if signed_area2(&simplified) < 0 {
                    set.skipped += 1;
                    continue;
                }
                set.contours.push(Contour {
                    vertices: simplified,
                    region: reg,
                    area: chf.areas[i],
                });
            }
        }
    }
    set
}

fn walk_contour(
    chf: &CompactHeightfield,
    mut x: usize,
    mut z: usize,
    mut i: usize,
    flags: &mut [u8],
) -> Vec<ContourVertex> {
    let mut points = Vec::new();
    let mut dir = 0usize;
    while flags[i] & (1 << dir) == 0 {
        dir += 1;
    }
    let start_dir = dir;
    let start_i = i;
    let area = chf.areas[i];
    // Every step consumes an edge flag or moves to a neighbour; the bound
    // only guards against corrupted connectivity.
    let limit = chf.spans.len().saturating_mul(8).max(64);

    for _ in 0..limit {
        if flags[i] & (1 << dir) != 0 {
            let y = corner_height(chf, x, z, i, dir);
            let (mut px, mut pz) = (x as i32, z as i32);
            match dir {
                0 => pz += 1,
                1 => {
                    px += 1;
                    pz += 1;
                }
                2 => px += 1,
                _ => {}
            }
            let mut r = 0i32;
            if let Some((_, _, ai)) = chf.neighbor(x, z, i, dir) {
                r = i32::from(chf.spans[ai].reg);
                if chf.areas[ai] != area {
                    r |= AREA_BORDER;
                }
            }
            points.push([px, y, pz, r]);
            flags[i] &= !(1 << dir);
            dir = (dir + 1) & 3;
        } else {
            let Some((nx, nz, ni)) = chf.neighbor(x, z, i, dir) else {
                break;
            };
            x = nx;
            z = nz;
            i = ni;
            dir = (dir + 3) & 3;
        }
        if i == start_i && dir == start_dir {
            break;
        }
    }
    points
}

/// Highest floor among the up to four spans sharing the corner.
fn corner_height(chf: &CompactHeightfield, x: usize, z: usize, i: usize, dir: usize) -> i32 {
    let mut height = i32::from(chf.spans[i].y);
    let dir_p = (dir + 1) & 3;
    for (first, second) in [(dir, dir_p), (dir_p, dir)] {
        if let Some((ax, az, ai)) = chf.neighbor(x, z, i, first) {
            height = height.max(i32::from(chf.spans[ai].y));
            if let Some((_, _, ai2)) = chf.neighbor(ax, az, ai, second) {
                height = height.max(i32::from(chf.spans[ai2].y));
            }
        }
    }
    height
}

fn dist_pt_seg_sq(x: i32, z: i32, px: i32, pz: i32, qx: i32, qz: i32) -> f32 {
    let pqx = (qx - px) as f32;
    let pqz = (qz - pz) as f32;
    let dx = (x - px) as f32;
    let dz = (z - pz) as f32;
    let d = pqx * pqx + pqz * pqz;
    let mut t = pqx * dx + pqz * dz;
    if d > 0.0 {
        t /= d;
    }
    let t = t.clamp(0.0, 1.0);
    let ex = px as f32 + t * pqx - x as f32;
    let ez = pz as f32 + t * pqz - z as f32;
    ex * ex + ez * ez
}

/// Keeps the vertices where the neighbouring region changes, then adds raw
/// vertices back until walls deviate less than `max_error` cells and no wall
/// edge is longer than `max_edge_len` cells. The fourth component of each
/// simplified vertex temporarily holds its raw index.
fn simplify_contour(
    points: &[ContourVertex],
    max_error: f32,
    max_edge_len: i32,
) -> Vec<ContourVertex> {
    let pn = points.len();
    let mut simplified: Vec<ContourVertex> = Vec::new();
    if pn == 0 {
        return simplified;
    }
    let has_connections = points.iter().any(|p| p[3] & REGION_MASK != 0);
    if has_connections {
        for i in 0..pn {
            let ii = (i + 1) % pn;
            let different_regions = points[i][3] & REGION_MASK != points[ii][3] & REGION_MASK;
            let area_borders = points[i][3] & AREA_BORDER != points[ii][3] & AREA_BORDER;
            if different_regions || area_borders {
                simplified.push([points[i][0], points[i][1], points[i][2], i as i32]);
            }
        }
    }
    if simplified.is_empty() {
        // A closed wall: seed with the lower-left and upper-right vertices.
        let mut ll = 0;
        let mut ur = 0;
        for (i, p) in points.iter().enumerate() {
            let (l, u) = (points[ll], points[ur]);
            if p[0] < l[0] || (p[0] == l[0] && p[2] < l[2]) {
                ll = i;
            }
            if p[0] > u[0] || (p[0] == u[0] && p[2] > u[2]) {
                ur = i;
            }
        }
        simplified.push([points[ll][0], points[ll][1], points[ll][2], ll as i32]);
        simplified.push([points[ur][0], points[ur][1], points[ur][2], ur as i32]);
    }

    let max_error_sq = max_error * max_error;
    let mut i = 0;
    while i < simplified.len() {
        let ii = (i + 1) % simplified.len();
        let [mut ax, _, mut az, ai] = simplified[i];
        let [mut bx, _, mut bz, bi] = simplified[ii];
        let (ai, bi) = (ai as usize, bi as usize);
        // Walk the raw segment in a fixed lexical order so that shared
        // edges simplify identically from both sides.
        let (mut ci, cinc, endi) = if bx > ax || (bx == ax && bz > az) {
            ((ai + 1) % pn, 1, bi)
        } else {
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut az, &mut bz);
            ((bi + pn - 1) % pn, pn - 1, ai)
        };
        let mut max_d = 0.0f32;
        let mut max_i = None;
        if points[ci][3] & REGION_MASK == 0 || points[ci][3] & AREA_BORDER != 0 {
            while ci != endi {
                let d = dist_pt_seg_sq(points[ci][0], points[ci][2], ax, az, bx, bz);
                if d > max_d {
                    max_d = d;
                    max_i = Some(ci);
                }
                ci = (ci + cinc) % pn;
            }
        }
        match max_i {
            Some(m) if max_d > max_error_sq => {
                simplified.insert(i + 1, [points[m][0], points[m][1], points[m][2], m as i32]);
            }
            _ => i += 1,
        }
    }

    if max_edge_len > 0 {
        let max_sq = i64::from(max_edge_len) * i64::from(max_edge_len);
        let mut i = 0;
        while i < simplified.len() {
            let ii = (i + 1) % simplified.len();
            let [ax, _, az, ai] = simplified[i];
            let [bx, _, bz, bi] = simplified[ii];
            let (ai, bi) = (ai as usize, bi as usize);
            let ci = (ai + 1) % pn;
            let mut split = None;
            let is_wall = points[ci][3] & REGION_MASK == 0;
            let dx = i64::from(bx - ax);
            let dz = i64::from(bz - az);
            if is_wall && dx * dx + dz * dz > max_sq {
                let n = if bi < ai { bi + pn - ai } else { bi - ai };
                if n > 1 {
                    split = Some(if bx > ax || (bx == ax && bz > az) {
                        (ai + n / 2) % pn
                    } else {
                        (ai + n.div_ceil(2)) % pn
                    });
                }
            }
            match split {
                Some(m) => {
                    simplified.insert(i + 1, [points[m][0], points[m][1], points[m][2], m as i32]);
                }
                None => i += 1,
            }
        }
    }

    // Each vertex carries the flags of the raw edge that leaves it.
    for v in &mut simplified {
        let ai = (v[3] as usize + 1) % pn;
        v[3] = points[ai][3] & (REGION_MASK | AREA_BORDER);
    }
    simplified
}

fn remove_degenerate_segments(vertices: &mut Vec<ContourVertex>) {
    let mut i = 0;
    while i < vertices.len() && vertices.len() > 1 {
        let ni = (i + 1) % vertices.len();
        if vertices[i][0] == vertices[ni][0] && vertices[i][2] == vertices[ni][2] {
            vertices.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Twice the signed area on the XZ plane; outer outlines are positive.
pub(crate) fn signed_area2(vertices: &[ContourVertex]) -> i64 {
    let n = vertices.len();
    let mut area = 0i64;
    for i in 0..n {
        let vi = vertices[i];
        let vj = vertices[(i + n - 1) % n];
        area += i64::from(vi[0]) * i64::from(vj[2]) - i64::from(vj[0]) * i64::from(vi[2]);
    }
    area
}
