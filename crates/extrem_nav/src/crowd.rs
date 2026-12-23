//! Many characters steering along the navigation mesh at once.
//!
//! Each agent keeps a polygon corridor towards its target. Every update,
//! for every agent in index order:
//!
//! 1. gather up to six neighbours within the collision query range and the
//!    nearest wall segments around it;
//! 2. look up the next corners of its corridor, taking a visible shortcut
//!    when the next-but-one corner is in sight;
//! 3. steer towards the corners, slowing down when approaching the goal,
//!    and push away from close neighbours (separation);
//! 4. choose a velocity that avoids neighbours and walls, sampled around
//!    the desired velocity and scored by time to collision (velocity
//!    obstacle sampling);
//! 5. limit acceleration, integrate, resolve remaining overlaps and slide
//!    the result along the mesh surface.
//!
//! The scene owns the update rate and calls [`Crowd::update`] with a fixed
//! step. Neighbours are looked up in a grid of cells as wide as the largest
//! query range. Path searches run when a target is requested or, with
//! [`Crowd::set_path_budget`], a bounded number of search steps per update,
//! oldest request first. No throughput is claimed.

use crate::NavMesh;
use std::collections::VecDeque;

use crate::query::{CornerKind, NavMeshQuery, PathSearch, PolyPath, PolyRef, QueryFilter};

/// Neighbours considered by each agent.
pub const MAX_NEIGHBORS: usize = 6;
/// Corners looked ahead along a corridor.
const MAX_CORNERS: usize = 4;
/// Wall segments kept around each agent.
const MAX_WALLS: usize = 8;
/// Share of the overlap resolved per collision iteration.
const COLLISION_RESOLVE_FACTOR: f32 = 0.7;
const COLLISION_ITERATIONS: usize = 4;

/// Velocity sampling around the desired velocity.
#[derive(Clone, Debug, PartialEq)]
pub struct AvoidanceParams {
    /// Share of the desired velocity used as the sampling centre.
    pub velocity_bias: f32,
    pub weight_desired_velocity: f32,
    pub weight_current_velocity: f32,
    /// Preference for passing neighbours on a consistent side.
    pub weight_side: f32,
    pub weight_time_of_impact: f32,
    /// Collisions further ahead than this many seconds are ignored.
    pub horizon_time: f32,
    /// Sample directions per ring, rings and refinement passes.
    pub divisions: usize,
    pub rings: usize,
    pub depth: usize,
}

impl Default for AvoidanceParams {
    fn default() -> Self {
        Self {
            velocity_bias: 0.4,
            weight_desired_velocity: 2.0,
            weight_current_velocity: 0.75,
            weight_side: 0.75,
            weight_time_of_impact: 2.5,
            horizon_time: 2.5,
            divisions: 7,
            rings: 2,
            depth: 5,
        }
    }
}

/// Size, speed and behaviour of one agent.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentParams {
    pub radius: f32,
    pub height: f32,
    pub max_speed: f32,
    pub max_acceleration: f32,
    /// Neighbours and walls are gathered within this distance.
    pub collision_query_range: f32,
    /// Visible shortcuts are tested up to this distance.
    pub path_optimization_range: f32,
    /// Strength of the push away from close neighbours; `0.0` disables it.
    pub separation_weight: f32,
    /// Steer between the next two corners instead of straight at the next.
    pub anticipate_turns: bool,
    pub optimize_visibility: bool,
    /// `None` keeps the desired velocity and relies on collision resolution.
    pub avoidance: Option<AvoidanceParams>,
    /// Index of the crowd filter used by this agent.
    pub filter: usize,
}

impl Default for AgentParams {
    fn default() -> Self {
        Self {
            radius: 0.6,
            height: 2.0,
            max_speed: 3.5,
            max_acceleration: 8.0,
            collision_query_range: 0.6 * 12.0,
            path_optimization_range: 0.6 * 30.0,
            separation_weight: 2.0,
            anticipate_turns: true,
            optimize_visibility: true,
            avoidance: Some(AvoidanceParams::default()),
            filter: 0,
        }
    }
}

impl AgentParams {
    fn validate(&self) -> Result<(), CrowdError> {
        let positive = [
            self.radius,
            self.height,
            self.max_speed,
            self.max_acceleration,
        ];
        let non_negative = [
            self.collision_query_range,
            self.path_optimization_range,
            self.separation_weight,
        ];
        let ok = positive.iter().all(|v| v.is_finite() && *v > 0.0)
            && non_negative.iter().all(|v| v.is_finite() && *v >= 0.0)
            && self.avoidance.as_ref().is_none_or(|a| {
                [
                    a.velocity_bias,
                    a.weight_desired_velocity,
                    a.weight_current_velocity,
                    a.weight_side,
                    a.weight_time_of_impact,
                ]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.0)
                    && a.horizon_time.is_finite()
                    && a.horizon_time > 0.0
                    && (0.0..=1.0).contains(&a.velocity_bias)
            });
        if ok {
            Ok(())
        } else {
            Err(CrowdError::InvalidParams)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrowdError {
    InvalidParams,
    /// No polygon near the requested position.
    OffMesh,
    TooManyAgents,
    UnknownAgent,
    UnknownFilter,
    InvalidStep,
}

impl std::fmt::Display for CrowdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::InvalidParams => "agent parameters are not finite or out of range",
            Self::OffMesh => "position is not on the navigation mesh",
            Self::TooManyAgents => "the crowd is full",
            Self::UnknownAgent => "no such agent",
            Self::UnknownFilter => "no such query filter",
            Self::InvalidStep => "time step must be finite and positive",
        };
        f.write_str(text)
    }
}

impl std::error::Error for CrowdError {}

/// Where an agent is heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoveState {
    Idle,
    /// Following a corridor that reaches the target.
    Moving,
    /// The target cannot be reached; heading to the closest reachable point.
    Partial,
    /// Crossing an off-mesh link; see [`Agent::link`].
    OffMesh,
    /// A path to the new target is being searched over several updates; the
    /// agent keeps following its previous corridor meanwhile.
    Waiting,
}

/// A target waiting for search time.
#[derive(Clone, Debug)]
struct PathRequest {
    id: AgentId,
    end: PolyRef,
    end_pos: [f32; 3],
    search: Option<PathSearch>,
}

/// An off-mesh link being crossed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Traversal {
    link: PolyRef,
    from: [f32; 3],
    to: [f32; 3],
    exit: PolyRef,
    elapsed: f32,
    duration: f32,
    /// State to return to at the exit.
    resume: MoveState,
}

/// Handle of an agent in a [`Crowd`].
pub type AgentId = usize;

/// Polygon corridor from the agent's polygon towards its target.
#[derive(Clone, Debug, Default, PartialEq)]
struct Corridor {
    position: [f32; 3],
    target: [f32; 3],
    /// Target as requested, before snapping or a partial path.
    requested: [f32; 3],
    path: Vec<PolyRef>,
}

#[derive(Clone, Debug)]
pub struct Agent {
    params: AgentParams,
    corridor: Corridor,
    state: MoveState,
    position: [f32; 3],
    velocity: [f32; 3],
    desired_velocity: [f32; 3],
    new_velocity: [f32; 3],
    new_position: [f32; 3],
    neighbors: Vec<(AgentId, f32)>,
    walls: Vec<([f32; 3], [f32; 3])>,
    walls_center: Option<[f32; 3]>,
    corners: Vec<([f32; 3], CornerKind)>,
    traversal: Option<Traversal>,
}

impl Agent {
    /// The off-mesh link being crossed and the fraction crossed, from 0
    /// to 1. The link's `user_id` tells the game which animation to play.
    pub fn link(&self) -> Option<(PolyRef, f32)> {
        self.traversal
            .map(|t| (t.link, (t.elapsed / t.duration).min(1.0)))
    }

    pub fn params(&self) -> &AgentParams {
        &self.params
    }

    pub fn position(&self) -> [f32; 3] {
        self.position
    }

    pub fn velocity(&self) -> [f32; 3] {
        self.velocity
    }

    pub fn desired_velocity(&self) -> [f32; 3] {
        self.desired_velocity
    }

    pub fn state(&self) -> MoveState {
        self.state
    }

    /// Polygon the agent stands on.
    pub fn polygon(&self) -> PolyRef {
        self.corridor.path[0]
    }

    pub fn corridor(&self) -> &[PolyRef] {
        &self.corridor.path
    }

    /// Next corners towards the target, nearest first.
    pub fn corners(&self) -> impl Iterator<Item = [f32; 3]> + '_ {
        self.corners.iter().map(|c| c.0)
    }

    /// Neighbours seen during the last update, nearest first.
    pub fn neighbors(&self) -> impl Iterator<Item = AgentId> + '_ {
        self.neighbors.iter().map(|n| n.0)
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn len2d(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[2] * a[2]).sqrt()
}

fn dist2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    len2d(sub(a, b))
}

fn dot2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[2] * b[2]
}

fn perp2d(u: [f32; 3], v: [f32; 3]) -> f32 {
    u[2] * v[0] - u[0] * v[2]
}

fn tri_area2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
    let (acx, acz) = (c[0] - a[0], c[2] - a[2]);
    acx * abz - abx * acz
}

fn dist_pt_seg_2d_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
    let (dx, dz) = (p[0] - a[0], p[2] - a[2]);
    let len = abx * abx + abz * abz;
    let mut t = abx * dx + abz * dz;
    if len > 0.0 {
        t /= len;
    }
    let t = t.clamp(0.0, 1.0);
    let (ex, ez) = (a[0] + t * abx - p[0], a[2] + t * abz - p[2]);
    ex * ex + ez * ez
}

/// Keeps the polygons of `visited` up to the furthest one shared with
/// `path`, then the rest of `path`: the corridor after a move.
fn merge_start_moved(path: &[PolyRef], visited: &[PolyRef]) -> Vec<PolyRef> {
    let shared = (0..path.len()).rev().find_map(|i| {
        (0..visited.len())
            .rev()
            .find(|&j| path[i] == visited[j])
            .map(|j| (i, j))
    });
    let Some((fp, fv)) = shared else {
        return path.to_vec();
    };
    let mut merged: Vec<PolyRef> = visited[fv..].iter().rev().copied().collect();
    merged.extend_from_slice(&path[fp + 1..]);
    merged
}

/// Replaces the start of `path` by the shortcut `visited` when they meet.
fn merge_start_shortcut(path: &[PolyRef], visited: &[PolyRef]) -> Vec<PolyRef> {
    let shared = (0..path.len()).rev().find_map(|i| {
        (0..visited.len())
            .rev()
            .find(|&j| path[i] == visited[j])
            .map(|j| (i, j))
    });
    match shared {
        Some((fp, fv)) if fv > 0 => {
            let mut merged = visited[..fv].to_vec();
            merged.extend_from_slice(&path[fp..]);
            merged
        }
        _ => path.to_vec(),
    }
}

struct Circle {
    position: [f32; 3],
    velocity: [f32; 3],
    radius: f32,
    /// Direction to the neighbour and the preferred passing side.
    dp: [f32; 3],
    np: [f32; 3],
}

struct Segment {
    p: [f32; 3],
    q: [f32; 3],
    touch: bool,
}

fn sweep_circle_circle(
    c0: [f32; 3],
    r0: f32,
    v: [f32; 3],
    c1: [f32; 3],
    r1: f32,
) -> Option<(f32, f32)> {
    const EPS: f32 = 0.0001;
    let s = sub(c1, c0);
    let r = r0 + r1;
    let c = dot2d(s, s) - r * r;
    let a = dot2d(v, v);
    if a < EPS {
        return None;
    }
    let b = dot2d(v, s);
    let d = b * b - a * c;
    if d < 0.0 {
        return None;
    }
    let inv = 1.0 / a;
    let rd = d.sqrt();
    Some(((b - rd) * inv, (b + rd) * inv))
}

fn ray_hits_segment(origin: [f32; 3], dir: [f32; 3], p: [f32; 3], q: [f32; 3]) -> Option<f32> {
    let v = sub(q, p);
    let w = sub(origin, p);
    let d = perp2d(dir, v);
    if d.abs() < 1e-6 {
        return None;
    }
    let inv = 1.0 / d;
    let t = perp2d(v, w) * inv;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let s = perp2d(dir, w) * inv;
    (0.0..=1.0).contains(&s).then_some(t)
}

struct Avoidance<'a> {
    params: &'a AvoidanceParams,
    circles: Vec<Circle>,
    segments: Vec<Segment>,
    position: [f32; 3],
    radius: f32,
    velocity: [f32; 3],
    desired: [f32; 3],
    inv_max_speed: f32,
}

impl Avoidance<'_> {
    fn penalty(&self, candidate: [f32; 3], min_penalty: f32) -> f32 {
        let p = self.params;
        let vpen = p.weight_desired_velocity * dist2d(candidate, self.desired) * self.inv_max_speed;
        let vcpen =
            p.weight_current_velocity * dist2d(candidate, self.velocity) * self.inv_max_speed;
        let budget = min_penalty - vpen - vcpen;
        let threshold = (p.weight_time_of_impact / budget - 0.1) * p.horizon_time;
        if threshold - p.horizon_time > -f32::EPSILON {
            return min_penalty;
        }
        let mut tmin = p.horizon_time;
        let mut side = 0.0;
        let mut sides = 0;
        for c in &self.circles {
            // Reciprocal: each agent takes half of the avoidance.
            let vab = sub(sub(scale(candidate, 2.0), self.velocity), c.velocity);
            side += (dot2d(c.dp, vab) * 0.5 + 0.5)
                .min(dot2d(c.np, vab) * 2.0)
                .clamp(0.0, 1.0);
            sides += 1;
            let Some((mut htmin, htmax)) =
                sweep_circle_circle(self.position, self.radius, vab, c.position, c.radius)
            else {
                continue;
            };
            if htmin < 0.0 && htmax > 0.0 {
                // Already overlapping: favour separating velocities.
                htmin = -htmin * 0.5;
            }
            if htmin >= 0.0 && htmin < tmin {
                tmin = htmin;
                if tmin < threshold {
                    return min_penalty;
                }
            }
        }
        for s in &self.segments {
            let htmin = if s.touch {
                let dir = sub(s.q, s.p);
                let normal = [-dir[2], 0.0, dir[0]];
                if dot2d(normal, candidate) < 0.0 {
                    continue;
                }
                0.0
            } else {
                match ray_hits_segment(self.position, candidate, s.p, s.q) {
                    Some(t) => t,
                    None => continue,
                }
            };
            // Walls are approached closer than other agents.
            let htmin = htmin * 2.0;
            if htmin < tmin {
                tmin = htmin;
                if tmin < threshold {
                    return min_penalty;
                }
            }
        }
        if sides > 0 {
            side /= sides as f32;
        }
        let spen = p.weight_side * side;
        let tpen = p.weight_time_of_impact / (0.1 + tmin / p.horizon_time);
        vpen + vcpen + spen + tpen
    }

    /// Best velocity found by refining a polar sample pattern aligned with
    /// the desired velocity.
    fn sample(&self, max_speed: f32) -> [f32; 3] {
        let p = self.params;
        let divisions = p.divisions.clamp(1, 32);
        let rings = p.rings.clamp(1, 4);
        let depth = p.depth.clamp(1, 5);
        let da = std::f32::consts::TAU / divisions as f32;
        let (ca, sa) = (da.cos(), da.sin());
        let len = len2d(self.desired);
        let d0 = if len > 1e-6 {
            [self.desired[0] / len, self.desired[2] / len]
        } else {
            [1.0, 0.0]
        };
        let half = da * 0.5;
        let d1 = [
            d0[0] * half.cos() - d0[1] * half.sin(),
            d0[0] * half.sin() + d0[1] * half.cos(),
        ];
        let mut pattern: Vec<[f32; 2]> = vec![[0.0, 0.0]];
        for j in 0..rings {
            let r = (rings - j) as f32 / rings as f32;
            let dir = if j % 2 == 0 { d0 } else { d1 };
            let first = [dir[0] * r, dir[1] * r];
            pattern.push(first);
            let (mut right, mut left) = (first, first);
            for _ in 0..(divisions - 1) / 2 {
                right = [
                    right[0] * ca + right[1] * sa,
                    -right[0] * sa + right[1] * ca,
                ];
                left = [left[0] * ca - left[1] * sa, left[0] * sa + left[1] * ca];
                pattern.push(right);
                pattern.push(left);
            }
            if divisions.is_multiple_of(2) {
                pattern.push([left[0] * ca - left[1] * sa, left[0] * sa + left[1] * ca]);
            }
        }

        let mut radius = max_speed * (1.0 - p.velocity_bias);
        let mut centre = [
            self.desired[0] * p.velocity_bias,
            0.0,
            self.desired[2] * p.velocity_bias,
        ];
        let limit = (max_speed + 0.001) * (max_speed + 0.001);
        for _ in 0..depth {
            let mut best = (f32::MAX, [0.0f32; 3]);
            for offset in &pattern {
                let candidate = [
                    centre[0] + offset[0] * radius,
                    0.0,
                    centre[2] + offset[1] * radius,
                ];
                if candidate[0] * candidate[0] + candidate[2] * candidate[2] > limit {
                    continue;
                }
                let penalty = self.penalty(candidate, best.0);
                if penalty < best.0 {
                    best = (penalty, candidate);
                }
            }
            centre = best.1;
            radius *= 0.5;
        }
        centre
    }
}

/// Agents bucketed by square cells at least as wide as the largest
/// collision query range, so that every neighbour of an agent lies in the
/// 3 × 3 cells around it.
struct NeighborGrid {
    cell: f32,
    buckets: std::collections::BTreeMap<(i64, i64), Vec<usize>>,
}

impl NeighborGrid {
    fn new(snapshot: &[Snapshot], cell: f32) -> Self {
        let mut grid = Self {
            cell: cell.max(0.01),
            buckets: std::collections::BTreeMap::new(),
        };
        for (k, s) in snapshot.iter().enumerate() {
            let key = grid.key(s.position);
            grid.buckets.entry(key).or_default().push(k);
        }
        grid
    }

    fn key(&self, p: [f32; 3]) -> (i64, i64) {
        (
            (p[0] / self.cell).floor() as i64,
            (p[2] / self.cell).floor() as i64,
        )
    }

    /// Snapshot indices of the agents in the 3 × 3 cells around `p`.
    fn around(&self, p: [f32; 3]) -> impl Iterator<Item = usize> + '_ {
        let (cx, cz) = self.key(p);
        (cz - 1..=cz + 1).flat_map(move |z| {
            (cx - 1..=cx + 1).flat_map(move |x| {
                self.buckets
                    .get(&(x, z))
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .copied()
            })
        })
    }
}

/// The nearest agents within `range` horizontally and half the height
/// vertically, closest first, ties by id, at most [`MAX_NEIGHBORS`].
fn nearest_neighbors(
    candidates: impl Iterator<Item = usize>,
    snapshot: &[Snapshot],
    id: AgentId,
    position: [f32; 3],
    height: f32,
    range: f32,
) -> Vec<(AgentId, f32)> {
    let mut neighbors: Vec<(AgentId, f32)> = candidates
        .map(|k| &snapshot[k])
        .filter(|other| other.id != id)
        .filter_map(|other| {
            let d = sub(other.position, position);
            if d[1].abs() >= (height + 0.01) * 0.5 + 0.01 {
                return None;
            }
            let dist = d[0] * d[0] + d[2] * d[2];
            (dist <= range * range).then_some((other.id, dist))
        })
        .collect();
    neighbors.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    neighbors.truncate(MAX_NEIGHBORS);
    neighbors
}

/// Agent state read by others during one update.
struct Snapshot {
    id: AgentId,
    position: [f32; 3],
    velocity: [f32; 3],
    desired: [f32; 3],
    radius: f32,
}

/// Agents and filters of a [`Crowd`] without its mesh.
#[derive(Clone, Debug)]
pub struct DetachedCrowd {
    max_nodes: usize,
    path_budget: Option<usize>,
    filters: Vec<QueryFilter>,
    agents: Vec<Option<Agent>>,
    max_agents: usize,
}

impl DetachedCrowd {
    /// Places the agents on `mesh` again and plans their moves anew. An
    /// agent is snapped to the nearest polygon within a few radii; when none
    /// is found (the floor under it was removed), it is taken out of the
    /// crowd and returned with its id.
    pub fn attach(self, mesh: &NavMesh) -> (Crowd<'_>, Vec<(AgentId, Agent)>) {
        let mut crowd = Crowd {
            query: NavMeshQuery::new(mesh, self.max_nodes),
            filters: self.filters,
            agents: self.agents,
            max_agents: self.max_agents,
            path_budget: self.path_budget,
            requests: VecDeque::new(),
        };
        let mut lost = Vec::new();
        for id in 0..crowd.agents.len() {
            let Some(agent) = crowd.agents[id].as_ref() else {
                continue;
            };
            let filter = crowd.filters[agent.params.filter].clone();
            let (r, h) = (agent.params.radius, agent.params.height);
            let found = [2.0f32, 8.0].iter().find_map(|&k| {
                crowd
                    .query
                    .find_nearest_polygon(agent.position, [r * k, h * 0.75, r * k], &filter)
            });
            let Some((poly, snapped)) = found else {
                lost.push((id, crowd.agents[id].take().expect("checked above")));
                continue;
            };
            let agent = crowd.agents[id].as_mut().expect("checked above");
            let (state, requested) = match agent.traversal {
                Some(t) => (t.resume, agent.corridor.requested),
                None => (agent.state, agent.corridor.requested),
            };
            agent.position = snapped;
            agent.new_position = snapped;
            agent.corridor = Corridor {
                position: snapped,
                target: snapped,
                requested: snapped,
                path: vec![poly],
            };
            agent.neighbors.clear();
            agent.walls.clear();
            agent.walls_center = None;
            agent.corners.clear();
            agent.traversal = None;
            agent.state = MoveState::Idle;
            if state != MoveState::Idle && crowd.request_move_target(id, requested).is_err() {
                crowd.agents[id].as_mut().expect("checked above").velocity = [0.0; 3];
            }
        }
        (crowd, lost)
    }
}

/// Agents sharing one navigation mesh.
#[derive(Clone, Debug)]
pub struct Crowd<'a> {
    query: NavMeshQuery<'a>,
    filters: Vec<QueryFilter>,
    agents: Vec<Option<Agent>>,
    max_agents: usize,
    path_budget: Option<usize>,
    requests: VecDeque<PathRequest>,
}

impl<'a> Crowd<'a> {
    /// A crowd of at most `max_agents` agents with one default filter.
    pub fn new(query: NavMeshQuery<'a>, max_agents: usize) -> Self {
        Self {
            query,
            filters: vec![QueryFilter::default()],
            agents: Vec::new(),
            max_agents,
            path_budget: None,
            requests: VecDeque::new(),
        }
    }

    /// Spreads path searches over updates: each [`Self::update`] closes at
    /// most `steps` search nodes, serving requests oldest first, and
    /// [`Self::request_move_target`] answers [`MoveState::Waiting`]. `None`
    /// (the default) searches at once. A budget of zero counts as one.
    pub fn set_path_budget(&mut self, steps: Option<usize>) {
        self.path_budget = steps.map(|s| s.max(1));
    }

    /// Requests still waiting for search time.
    pub fn pending_paths(&self) -> usize {
        self.requests.len()
    }

    pub fn query(&self) -> &NavMeshQuery<'a> {
        &self.query
    }

    /// Adds or replaces the filter at `index` (at most 16 filters).
    pub fn set_filter(&mut self, index: usize, filter: QueryFilter) -> Result<(), CrowdError> {
        if index >= 16 {
            return Err(CrowdError::UnknownFilter);
        }
        if self.filters.len() <= index {
            self.filters.resize(index + 1, QueryFilter::default());
        }
        self.filters[index] = filter;
        Ok(())
    }

    fn filter(&self, params: &AgentParams) -> Result<&QueryFilter, CrowdError> {
        self.filters
            .get(params.filter)
            .ok_or(CrowdError::UnknownFilter)
    }

    /// Places an agent on the polygon nearest to `position`.
    pub fn add_agent(
        &mut self,
        position: [f32; 3],
        params: AgentParams,
    ) -> Result<AgentId, CrowdError> {
        params.validate()?;
        let filter = self.filter(&params)?;
        let extents = [
            params.radius * 2.0,
            params.height * 0.75,
            params.radius * 2.0,
        ];
        let (poly, snapped) = self
            .query
            .find_nearest_polygon(position, extents, filter)
            .ok_or(CrowdError::OffMesh)?;
        let agent = Agent {
            corridor: Corridor {
                position: snapped,
                target: snapped,
                requested: snapped,
                path: vec![poly],
            },
            params,
            state: MoveState::Idle,
            position: snapped,
            velocity: [0.0; 3],
            desired_velocity: [0.0; 3],
            new_velocity: [0.0; 3],
            new_position: snapped,
            neighbors: Vec::new(),
            walls: Vec::new(),
            walls_center: None,
            corners: Vec::new(),
            traversal: None,
        };
        if let Some(slot) = self.agents.iter().position(Option::is_none) {
            self.agents[slot] = Some(agent);
            return Ok(slot);
        }
        if self.agents.len() >= self.max_agents {
            return Err(CrowdError::TooManyAgents);
        }
        self.agents.push(Some(agent));
        Ok(self.agents.len() - 1)
    }

    pub fn remove_agent(&mut self, id: AgentId) -> Result<Agent, CrowdError> {
        self.requests.retain(|r| r.id != id);
        self.agents
            .get_mut(id)
            .and_then(Option::take)
            .ok_or(CrowdError::UnknownAgent)
    }

    pub fn agent(&self, id: AgentId) -> Option<&Agent> {
        self.agents.get(id).and_then(Option::as_ref)
    }

    /// Live agents in id order.
    pub fn agents(&self) -> impl Iterator<Item = (AgentId, &Agent)> {
        self.agents
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.as_ref().map(|a| (i, a)))
    }

    /// Plans a corridor from the agent to the polygon nearest to `target`.
    /// With a path budget the search is queued and the answer is
    /// [`MoveState::Waiting`]; a new request replaces a waiting one.
    pub fn request_move_target(
        &mut self,
        id: AgentId,
        target: [f32; 3],
    ) -> Result<MoveState, CrowdError> {
        let agent = self.agent(id).ok_or(CrowdError::UnknownAgent)?;
        let filter = self.filter(&agent.params)?.clone();
        let extents = [
            agent.params.radius * 2.0,
            agent.params.height * 0.75,
            agent.params.radius * 2.0,
        ];
        let (end, end_pos) = self
            .query
            .find_nearest_polygon(target, extents, &filter)
            .ok_or(CrowdError::OffMesh)?;
        self.requests.retain(|r| r.id != id);
        if self.path_budget.is_some() {
            self.requests.push_back(PathRequest {
                id,
                end,
                end_pos,
                search: None,
            });
            let agent = self.agents[id].as_mut().ok_or(CrowdError::UnknownAgent)?;
            agent.corridor.requested = target;
            match agent.traversal.as_mut() {
                Some(t) => t.resume = MoveState::Waiting,
                None => agent.state = MoveState::Waiting,
            }
            return Ok(MoveState::Waiting);
        }
        let (start, start_pos) = self.path_start(id).ok_or(CrowdError::UnknownAgent)?;
        let path = self
            .query
            .find_path(start, end, start_pos, end_pos, &filter)
            .ok_or(CrowdError::UnknownAgent)?;
        self.apply_path(id, target, end_pos, path)
            .ok_or(CrowdError::UnknownAgent)
    }

    /// Where a new corridor of the agent starts: its polygon, or the exit
    /// of the link it is crossing.
    fn path_start(&self, id: AgentId) -> Option<(PolyRef, [f32; 3])> {
        let agent = self.agent(id)?;
        Some(match agent.traversal {
            Some(t) => (t.exit, t.to),
            None => (agent.polygon(), agent.position),
        })
    }

    /// Makes `path` the agent's corridor. `None` when the path no longer
    /// starts where the agent is (it moved on during a spread search).
    fn apply_path(
        &mut self,
        id: AgentId,
        requested: [f32; 3],
        end_pos: [f32; 3],
        mut path: PolyPath,
    ) -> Option<MoveState> {
        let agent = self.agent(id)?;
        match agent.traversal {
            // While crossing a link, plan from its exit and keep the link.
            Some(t) => {
                if path.polygons.first() != Some(&t.exit) {
                    return None;
                }
                path.polygons.splice(0..0, [agent.polygon(), t.link]);
            }
            None => {
                let k = path.polygons.iter().position(|&p| p == agent.polygon())?;
                path.polygons.drain(..k);
            }
        }
        let last = *path.polygons.last()?;
        let reached_target = if path.complete {
            end_pos
        } else {
            self.query
                .closest_point_on_polygon(last, end_pos)
                .map_or(end_pos, |(p, _)| p)
        };
        let state = if path.complete {
            MoveState::Moving
        } else {
            MoveState::Partial
        };
        let agent = self.agents[id].as_mut()?;
        agent.corridor.path = path.polygons;
        agent.corridor.target = reached_target;
        agent.corridor.requested = requested;
        match agent.traversal.as_mut() {
            Some(t) => t.resume = state,
            None => agent.state = state,
        }
        Some(state)
    }

    /// Spends the path budget on waiting requests, oldest first.
    fn serve_requests(&mut self) {
        let mut left = self.path_budget.unwrap_or(usize::MAX);
        // A request whose agent moved off the found path starts again,
        // at most once per request and update.
        let mut restarts = self.requests.len();
        while left > 0 {
            let Some(request) = self.requests.front_mut() else {
                break;
            };
            let id = request.id;
            let Some(agent) = self.agents.get(id).and_then(Option::as_ref) else {
                self.requests.pop_front();
                continue;
            };
            if request.search.is_none() {
                let filter = &self.filters[agent.params.filter];
                let (start, start_pos) = match agent.traversal {
                    Some(t) => (t.exit, t.to),
                    None => (agent.polygon(), agent.position),
                };
                request.search =
                    self.query
                        .begin_path(start, request.end, start_pos, request.end_pos, filter);
            }
            let Some(search) = request.search.as_mut() else {
                self.requests.pop_front();
                continue;
            };
            left -= self.query.continue_path(search, left).min(left);
            if !search.is_done() {
                break;
            }
            let path = self.query.finish_path(search);
            let request = self.requests.pop_front().expect("front checked above");
            let requested = self.agents[id]
                .as_ref()
                .map_or(request.end_pos, |a| a.corridor.requested);
            if self
                .apply_path(id, requested, request.end_pos, path)
                .is_none()
            {
                if restarts == 0 {
                    self.requests.push_front(PathRequest {
                        search: None,
                        ..request
                    });
                    break;
                }
                restarts -= 1;
                self.requests.push_back(PathRequest {
                    search: None,
                    ..request
                });
            }
        }
    }

    /// Releases the mesh, keeping the agents and filters, so that the mesh
    /// can be rebuilt (for instance by
    /// [`crate::TiledNavMesh::update`]). Polygon references are only
    /// meaningful again after [`DetachedCrowd::attach`].
    pub fn detach(self) -> DetachedCrowd {
        DetachedCrowd {
            max_nodes: self.query.max_nodes(),
            path_budget: self.path_budget,
            filters: self.filters,
            agents: self.agents,
            max_agents: self.max_agents,
        }
    }

    /// Stops the agent where it stands.
    pub fn reset_move_target(&mut self, id: AgentId) -> Result<(), CrowdError> {
        self.requests.retain(|r| r.id != id);
        let agent = self
            .agents
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or(CrowdError::UnknownAgent)?;
        match agent.traversal.as_mut() {
            // Finish the crossing, then stop at the exit.
            Some(t) => {
                t.resume = MoveState::Idle;
                agent.corridor.target = t.to;
            }
            None => {
                agent.corridor.path.truncate(1);
                agent.corridor.target = agent.position;
                agent.state = MoveState::Idle;
            }
        }
        Ok(())
    }

    /// Advances every agent by `dt` seconds.
    pub fn update(&mut self, dt: f32) -> Result<(), CrowdError> {
        if !(dt.is_finite() && dt > 0.0) {
            return Err(CrowdError::InvalidStep);
        }
        self.serve_requests();
        let ids: Vec<AgentId> = self.agents().map(|(i, _)| i).collect();
        let snapshot: Vec<Snapshot> = ids
            .iter()
            .map(|&i| {
                let a = self.agents[i].as_ref().expect("live agent");
                Snapshot {
                    id: i,
                    position: a.position,
                    velocity: a.velocity,
                    desired: a.desired_velocity,
                    radius: a.params.radius,
                }
            })
            .collect();
        // Snapshot index of each agent id.
        let mut slot = vec![usize::MAX; self.agents.len()];
        for (k, s) in snapshot.iter().enumerate() {
            slot[s.id] = k;
        }
        let widest = ids
            .iter()
            .map(|&i| {
                self.agents[i]
                    .as_ref()
                    .expect("live agent")
                    .params
                    .collision_query_range
            })
            .fold(0.0f32, f32::max);
        let grid = NeighborGrid::new(&snapshot, widest);

        // Neighbours, walls, corners and steering.
        for &id in &ids {
            let mut agent = self.agents[id].take().expect("live agent");
            let filter = self.filters[agent.params.filter].clone();
            let range = agent.params.collision_query_range;
            let neighbors = nearest_neighbors(
                grid.around(agent.position),
                &snapshot,
                id,
                agent.position,
                agent.params.height,
                range,
            );
            agent.neighbors = neighbors;
            if agent.traversal.is_some() {
                self.agents[id] = Some(agent);
                continue;
            }

            let stale = agent
                .walls_center
                .is_none_or(|c| dist2d(c, agent.position) > range * 0.25);
            if stale {
                agent.walls = self.query.wall_segments(
                    agent.polygon(),
                    agent.position,
                    range,
                    &filter,
                    MAX_WALLS,
                );
                agent.walls_center = Some(agent.position);
            }

            self.update_corners(&mut agent, &filter);
            if self.start_traversal(&mut agent) {
                self.agents[id] = Some(agent);
                continue;
            }
            agent.desired_velocity = Self::steer(&agent);

            if agent.params.separation_weight > 0.0 && agent.state != MoveState::Idle {
                let separation = range;
                let mut push = [0.0f32; 3];
                let mut weight = 0.0f32;
                for &(other, _) in &agent.neighbors {
                    let o = &snapshot[slot[other]];
                    let mut diff = sub(agent.position, o.position);
                    diff[1] = 0.0;
                    let d2 = dot2d(diff, diff);
                    if d2 < 0.00001 || d2 > separation * separation {
                        continue;
                    }
                    let d = d2.sqrt();
                    let w = agent.params.separation_weight * (1.0 - (d / separation).powi(2));
                    push = add(push, scale(diff, w / d));
                    weight += 1.0;
                }
                if weight > 0.0001 {
                    // Fade the push with the arrival slowdown so that close
                    // neighbours cannot hold an agent short of its goal.
                    let arrival = len2d(agent.desired_velocity) / agent.params.max_speed;
                    let mut dv = add(agent.desired_velocity, scale(push, arrival / weight));
                    let speed = len2d(dv);
                    if speed > agent.params.max_speed {
                        dv = scale(dv, agent.params.max_speed / speed);
                    }
                    agent.desired_velocity = dv;
                }
            }

            agent.new_velocity = match &agent.params.avoidance {
                Some(params) if agent.state != MoveState::Idle => {
                    let circles = agent
                        .neighbors
                        .iter()
                        .map(|&(other, _)| {
                            let o = &snapshot[slot[other]];
                            let dvel_rel = sub(o.desired, agent.desired_velocity);
                            let mut dp = sub(o.position, agent.position);
                            dp[1] = 0.0;
                            let l = len2d(dp);
                            if l > 1e-6 {
                                dp = scale(dp, 1.0 / l);
                            }
                            let np = if tri_area2([0.0; 3], dp, dvel_rel) < 0.01 {
                                [-dp[2], 0.0, dp[0]]
                            } else {
                                [dp[2], 0.0, -dp[0]]
                            };
                            Circle {
                                position: o.position,
                                velocity: o.velocity,
                                radius: o.radius,
                                dp,
                                np,
                            }
                        })
                        .collect();
                    let segments = agent
                        .walls
                        .iter()
                        .map(|&(p, q)| Segment {
                            p,
                            q,
                            touch: dist_pt_seg_2d_sq(agent.position, p, q) < 0.01 * 0.01,
                        })
                        .collect();
                    let avoidance = Avoidance {
                        params,
                        circles,
                        segments,
                        position: agent.position,
                        radius: agent.params.radius,
                        velocity: agent.velocity,
                        desired: agent.desired_velocity,
                        inv_max_speed: 1.0 / agent.params.max_speed,
                    };
                    avoidance.sample(agent.params.max_speed)
                }
                _ => agent.desired_velocity,
            };
            self.agents[id] = Some(agent);
        }

        // Integrate with the acceleration limit.
        for &id in &ids {
            let agent = self.agents[id].as_mut().expect("live agent");
            if let Some(t) = agent.traversal.as_mut() {
                t.elapsed += dt;
                let f = (t.elapsed / t.duration).min(1.0);
                agent.new_position = lerp(t.from, t.to, f);
                continue;
            }
            let mut dv = sub(agent.new_velocity, agent.velocity);
            dv[1] = 0.0;
            let ds = len2d(dv);
            let max_delta = agent.params.max_acceleration * dt;
            if ds > max_delta {
                dv = scale(dv, max_delta / ds);
            }
            agent.velocity = add(agent.velocity, dv);
            if len2d(agent.velocity) > 0.0001 {
                agent.new_position = add(agent.position, scale(agent.velocity, dt));
            } else {
                agent.velocity = [0.0; 3];
                agent.new_position = agent.position;
            }
        }

        // Resolve overlaps between agents.
        for _ in 0..COLLISION_ITERATIONS {
            let positions: Vec<[f32; 3]> = ids
                .iter()
                .map(|&i| self.agents[i].as_ref().expect("live agent").new_position)
                .collect();
            let mut displacements = Vec::with_capacity(ids.len());
            for (k, &id) in ids.iter().enumerate() {
                let agent = self.agents[id].as_ref().expect("live agent");
                let mut disp = [0.0f32; 3];
                let mut weight = 0.0f32;
                for &(other, _) in &agent.neighbors {
                    let j = slot[other];
                    let nei = self.agents[other].as_ref().expect("live agent");
                    let mut diff = sub(positions[k], positions[j]);
                    diff[1] = 0.0;
                    let reach = agent.params.radius + nei.params.radius;
                    let d2 = dot2d(diff, diff);
                    if d2 > reach * reach {
                        continue;
                    }
                    let d = d2.sqrt();
                    let pen = if d < 0.0001 {
                        let dv = agent.desired_velocity;
                        diff = if id > other {
                            [-dv[2], 0.0, dv[0]]
                        } else {
                            [dv[2], 0.0, -dv[0]]
                        };
                        0.01
                    } else {
                        (1.0 / d) * ((reach - d) * 0.5) * COLLISION_RESOLVE_FACTOR
                    };
                    disp = add(disp, scale(diff, pen));
                    weight += 1.0;
                }
                if weight > 0.0001 {
                    disp = scale(disp, 1.0 / weight);
                }
                displacements.push(disp);
            }
            for (k, &id) in ids.iter().enumerate() {
                let agent = self.agents[id].as_mut().expect("live agent");
                if agent.traversal.is_none() {
                    agent.new_position = add(agent.new_position, displacements[k]);
                }
            }
        }

        // Slide along the surface and update corridors.
        for &id in &ids {
            let mut agent = self.agents[id].take().expect("live agent");
            if let Some(t) = agent.traversal {
                agent.position = agent.new_position;
                if t.elapsed >= t.duration {
                    self.finish_traversal(&mut agent, t);
                }
                self.agents[id] = Some(agent);
                continue;
            }
            let to = agent.new_position;
            self.slide_agent(&mut agent, to);
            self.agents[id] = Some(agent);
        }
        Ok(())
    }

    /// Slides the agent along the surface towards `to`, keeping its corridor.
    fn slide_agent(&self, agent: &mut Agent, to: [f32; 3]) {
        let filter = &self.filters[agent.params.filter];
        let Some((reached, visited)) =
            self.query
                .move_along_surface(agent.polygon(), agent.position, to, filter)
        else {
            return;
        };
        agent.corridor.path = merge_start_moved(&agent.corridor.path, &visited);
        let poly = agent.corridor.path[0];
        let mut position = reached;
        if let Some(y) = self.query.polygon_height(poly, position[0], position[2]) {
            position[1] = y;
        }
        agent.position = position;
        agent.corridor.position = position;
    }

    /// Displaces an agent to where something outside the crowd, such as a
    /// physics engine, left it. The agent slides along the mesh towards
    /// `position`, keeps its target and stops at walls; the point reached is
    /// returned. An agent crossing a link is not displaced. Use this for
    /// small corrections: a distant position may be out of reach, or be
    /// reached around the end of a wall.
    pub fn displace_agent(
        &mut self,
        id: AgentId,
        position: [f32; 3],
    ) -> Result<[f32; 3], CrowdError> {
        if position.iter().any(|v| !v.is_finite()) {
            return Err(CrowdError::OffMesh);
        }
        let mut agent = self
            .agents
            .get_mut(id)
            .and_then(Option::take)
            .ok_or(CrowdError::UnknownAgent)?;
        if agent.traversal.is_none() {
            self.slide_agent(&mut agent, position);
        }
        let reached = agent.position;
        self.agents[id] = Some(agent);
        Ok(reached)
    }

    /// Starts crossing the link whose entry the agent has reached.
    fn start_traversal(&self, agent: &mut Agent) -> bool {
        let Some(&(entry, CornerKind::OffMeshLink)) = agent.corners.first() else {
            return false;
        };
        if dist2d(entry, agent.position) > agent.params.radius {
            return false;
        }
        let path = &agent.corridor.path;
        let Some(k) = path
            .iter()
            .position(|&p| self.query.mesh().link(p).is_some())
            .filter(|&k| k > 0)
        else {
            return false;
        };
        let Some((_, to, exit)) = self.query.link_traversal(path[k], path[k - 1]) else {
            return false;
        };
        // Leave the corridor polygons before the link behind.
        agent.corridor.path.drain(..k - 1);
        let from = agent.position;
        let length = sub(to, from);
        let length = (length[0] * length[0] + length[1] * length[1] + length[2] * length[2]).sqrt();
        let duration = (length / agent.params.max_speed).max(0.05);
        let velocity = scale(sub(to, from), 1.0 / duration);
        agent.traversal = Some(Traversal {
            link: agent.corridor.path[1],
            from,
            to,
            exit,
            elapsed: 0.0,
            duration,
            resume: agent.state,
        });
        agent.state = MoveState::OffMesh;
        agent.velocity = velocity;
        agent.desired_velocity = velocity;
        agent.new_velocity = velocity;
        agent.corners.clear();
        true
    }

    /// Lands the agent at the link exit and resumes its corridor there.
    fn finish_traversal(&self, agent: &mut Agent, t: Traversal) {
        let path = &agent.corridor.path;
        agent.corridor.path = match path.iter().position(|&p| p == t.link) {
            Some(k) if k + 1 < path.len() => path[k + 1..].to_vec(),
            _ => vec![t.exit],
        };
        let mut position = t.to;
        if let Some(y) = self.query.polygon_height(t.exit, position[0], position[2]) {
            position[1] = y;
        }
        agent.position = position;
        agent.new_position = position;
        agent.corridor.position = position;
        agent.traversal = None;
        agent.state = t.resume;
        if t.resume == MoveState::Idle {
            agent.corridor.path.truncate(1);
            agent.corridor.target = position;
        }
        agent.velocity = [0.0; 3];
        agent.walls_center = None;
    }

    fn update_corners(&self, agent: &mut Agent, filter: &QueryFilter) {
        agent.corners.clear();
        if agent.state == MoveState::Idle {
            return;
        }
        let mut corners = self.corners_of(agent);
        if agent.params.optimize_visibility && !corners.is_empty() {
            let reach = if corners[0].1 == CornerKind::OffMeshLink {
                1
            } else {
                corners.len().min(2)
            };
            let target = corners[reach - 1].0;
            if dist2d(target, agent.position) > 0.01 {
                let range = agent.params.path_optimization_range;
                let mut goal = target;
                let d = dist2d(target, agent.position);
                if d > range {
                    goal = add(
                        agent.position,
                        scale(sub(target, agent.position), range / d),
                    );
                }
                if let Some(hit) = self
                    .query
                    .raycast(agent.polygon(), agent.position, goal, filter)
                {
                    let clear = hit.t.is_none_or(|t| t > 0.99);
                    if hit.polygons.len() > 1 && clear {
                        agent.corridor.path =
                            merge_start_shortcut(&agent.corridor.path, &hit.polygons);
                        corners = self.corners_of(agent);
                    }
                }
            }
        }
        agent.corners = corners;
    }

    fn corners_of(&self, agent: &Agent) -> Vec<([f32; 3], CornerKind)> {
        let Some(path) = self.query.find_straight_path(
            agent.position,
            agent.corridor.target,
            &agent.corridor.path,
        ) else {
            return Vec::new();
        };
        let mut corners = path
            .into_iter()
            .filter(|c| c.kind != CornerKind::Start)
            .filter(|c| {
                matches!(c.kind, CornerKind::End | CornerKind::OffMeshLink)
                    || dist2d(c.position, agent.position) > 0.01
            })
            .take(MAX_CORNERS)
            .map(|c| (c.position, c.kind))
            .collect::<Vec<_>>();
        // Steer no further than the entry of the next link.
        if let Some(k) = corners.iter().position(|c| c.1 == CornerKind::OffMeshLink) {
            corners.truncate(k + 1);
        }
        corners
    }

    fn steer(agent: &Agent) -> [f32; 3] {
        let Some(&(first, _)) = agent.corners.first() else {
            return [0.0; 3];
        };
        let mut dir = if agent.params.anticipate_turns && agent.corners.len() > 1 {
            let second = agent.corners[1].0;
            let mut d0 = sub(first, agent.position);
            let mut d1 = sub(second, agent.position);
            d0[1] = 0.0;
            d1[1] = 0.0;
            let l0 = len2d(d0);
            let l1 = len2d(d1);
            if l1 > 0.001 {
                d1 = scale(d1, 1.0 / l1);
            }
            sub(d0, scale(d1, l0 * 0.5))
        } else {
            let mut d = sub(first, agent.position);
            d[1] = 0.0;
            d
        };
        let l = len2d(dir);
        if l < 1e-6 {
            return [0.0; 3];
        }
        dir = scale(dir, 1.0 / l);
        // Slow down within two radii of the goal.
        let slow = agent.params.radius * 2.0;
        let scale_factor = match agent.corners.last() {
            Some(&(_, CornerKind::End | CornerKind::OffMeshLink)) => {
                let total: f32 = std::iter::once(agent.position)
                    .chain(agent.corners.iter().map(|c| c.0))
                    .collect::<Vec<_>>()
                    .windows(2)
                    .map(|w| dist2d(w[0], w[1]))
                    .sum();
                (total / slow).min(1.0)
            }
            _ => 1.0,
        };
        scale(dir, agent.params.max_speed * scale_factor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_neighbours_match_a_full_scan() {
        let mut state = 7u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f32 / (1u64 << 31) as f32
        };
        let snapshot: Vec<Snapshot> = (0..400)
            .map(|id| Snapshot {
                id,
                position: [next() * 60.0 - 30.0, next() * 3.0, next() * 60.0 - 30.0],
                velocity: [0.0; 3],
                desired: [0.0; 3],
                radius: 0.4,
            })
            .collect();
        let ranges: Vec<f32> = (0..400).map(|_| 0.5 + next() * 4.5).collect();
        let grid = NeighborGrid::new(&snapshot, 5.0);
        for (k, s) in snapshot.iter().enumerate() {
            let fast = nearest_neighbors(
                grid.around(s.position),
                &snapshot,
                s.id,
                s.position,
                1.8,
                ranges[k],
            );
            let full = nearest_neighbors(
                0..snapshot.len(),
                &snapshot,
                s.id,
                s.position,
                1.8,
                ranges[k],
            );
            assert_eq!(fast, full, "agent {k}");
        }
    }

    #[test]
    fn moved_corridor_keeps_the_rest_of_the_path() {
        assert_eq!(merge_start_moved(&[1, 2, 3, 4], &[1, 2, 3]), vec![3, 4]);
        // Moving back onto a polygon before the corridor.
        assert_eq!(merge_start_moved(&[1, 2, 3], &[1, 9]), vec![9, 1, 2, 3]);
        assert_eq!(merge_start_moved(&[1, 2, 3], &[7, 8]), vec![1, 2, 3]);
    }

    #[test]
    fn shortcut_replaces_the_corridor_start() {
        assert_eq!(
            merge_start_shortcut(&[1, 2, 3, 4, 5], &[1, 6, 4]),
            vec![1, 6, 4, 5]
        );
        assert_eq!(merge_start_shortcut(&[1, 2, 3], &[1]), vec![1, 2, 3]);
    }

    #[test]
    fn sweep_reports_entry_and_exit_times() {
        let (t0, t1) =
            sweep_circle_circle([0.0; 3], 0.5, [1.0, 0.0, 0.0], [5.0, 0.0, 0.0], 0.5).unwrap();
        assert!((t0 - 4.0).abs() < 1e-5 && (t1 - 6.0).abs() < 1e-5);
        assert!(
            sweep_circle_circle([0.0; 3], 0.5, [0.0, 0.0, 1.0], [5.0, 0.0, 0.0], 0.5).is_none()
        );
    }
}
