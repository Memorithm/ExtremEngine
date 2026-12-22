//! Spatial and path queries on a [`NavMesh`].
//!
//! [`NavMeshQuery`] indexes the polygons of one mesh and answers:
//! nearest polygon, closest point and floor height, polygon path search
//! (A* over polygon adjacency with per-area costs), corner path along that
//! corridor (funnel), ray casts along the surface, constrained movement,
//! distance to the nearest wall, polygons within a radius and uniform
//! random points.
//!
//! Every search is bounded by [`QueryFilter`]'s exclusions and by the node
//! budget given to the query, and reports partial results instead of
//! growing without limit. Ties are broken by polygon index, so results are
//! reproducible.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};
use std::ops::Deref;
use std::sync::Arc;

use crate::NavMesh;

/// Polygon index in a [`NavMesh`].
pub type PolyRef = u32;

/// Heuristic scale keeping A* admissible against rounding.
const HEURISTIC_SCALE: f32 = 0.999;
/// Points closer than this (in XZ) are the same corner.
const SAME_POINT_SQ: f32 = (1.0 / 16384.0) * (1.0 / 16384.0);

/// Area costs and exclusions applied while searching.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryFilter {
    costs: [f32; 256],
    excluded: [u64; 4],
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            costs: [1.0; 256],
            excluded: [0; 4],
        }
    }
}

impl QueryFilter {
    /// Multiplies the travel distance across polygons of `area`. Costs below
    /// one would make the distance heuristic overestimate, so they are
    /// raised to one; non-finite costs are rejected.
    pub fn set_area_cost(&mut self, area: u8, cost: f32) -> bool {
        if !cost.is_finite() {
            return false;
        }
        self.costs[usize::from(area)] = cost.max(1.0);
        true
    }

    pub fn area_cost(&self, area: u8) -> f32 {
        self.costs[usize::from(area)]
    }

    /// Forbids or allows polygons of `area`.
    pub fn set_excluded(&mut self, area: u8, excluded: bool) {
        let (word, bit) = (usize::from(area) / 64, area % 64);
        if excluded {
            self.excluded[word] |= 1 << bit;
        } else {
            self.excluded[word] &= !(1 << bit);
        }
    }

    pub fn passes(&self, area: u8) -> bool {
        let (word, bit) = (usize::from(area) / 64, area % 64);
        self.excluded[word] & (1 << bit) == 0
    }
}

/// Polygon corridor found by [`NavMeshQuery::find_path`].
#[derive(Clone, Debug, PartialEq)]
pub struct PolyPath {
    /// Polygons from the start polygon onwards.
    pub polygons: Vec<PolyRef>,
    /// The corridor reaches the end polygon. Otherwise it ends at the
    /// explored polygon closest to the goal.
    pub complete: bool,
    /// The node budget ran out before the search finished.
    pub out_of_nodes: bool,
}

/// What a corner of a straight path marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerKind {
    Start,
    Turn,
    /// Entry of an off-mesh link; the next corner is past its exit.
    OffMeshLink,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub kind: CornerKind,
    /// Polygon entered at this corner.
    pub polygon: PolyRef,
}

/// Result of [`NavMeshQuery::raycast`].
#[derive(Clone, Debug, PartialEq)]
pub struct RaycastHit {
    /// Fraction of the segment travelled before the wall, or `None` when the
    /// segment end is reached.
    pub t: Option<f32>,
    /// Outward normal of the wall hit, on the XZ plane.
    pub normal: [f32; 3],
    /// Polygons crossed, starting with the start polygon.
    pub polygons: Vec<PolyRef>,
}

/// Result of [`NavMeshQuery::find_distance_to_wall`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallHit {
    pub distance: f32,
    pub position: [f32; 3],
    /// Direction from the wall point towards the query centre.
    pub normal: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

#[derive(Clone, Debug)]
enum QueryMesh<'a> {
    Borrowed(&'a NavMesh),
    Shared(Arc<NavMesh>),
}

impl Deref for QueryMesh<'_> {
    type Target = NavMesh;

    fn deref(&self) -> &NavMesh {
        match self {
            Self::Borrowed(mesh) => mesh,
            Self::Shared(mesh) => mesh,
        }
    }
}

/// Read-only query helper over one mesh.
#[derive(Clone, Debug)]
pub struct NavMeshQuery<'a> {
    mesh: QueryMesh<'a>,
    bounds: Vec<Bounds>,
    grid_origin: [f32; 2],
    grid_cell: f32,
    grid_size: [usize; 2],
    grid: Vec<Vec<PolyRef>>,
    /// Off-mesh links leaving each polygon.
    outgoing: Vec<Vec<PolyRef>>,
    max_nodes: usize,
}

/// A path search in progress; see [`NavMeshQuery::begin_path`].
#[derive(Clone, Debug)]
pub struct PathSearch {
    end: PolyRef,
    end_pos: [f32; 3],
    filter: QueryFilter,
    /// Polygon and link count of the mesh the search was begun on.
    slots: usize,
    nodes: Vec<Node>,
    index: Vec<Option<u32>>,
    open: BinaryHeap<Open>,
    closest: (f32, u32),
    out_of_nodes: bool,
    reached: Option<u32>,
    done: bool,
}

impl PathSearch {
    /// The search reached the end polygon or ran out of polygons to explore.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// The end polygon was reached.
    pub fn reached_end(&self) -> bool {
        self.reached.is_some()
    }

    /// Search nodes in use.
    pub fn nodes_used(&self) -> usize {
        self.nodes.len()
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    poly: PolyRef,
    parent: Option<u32>,
    pos: [f32; 3],
    cost: f32,
    total: f32,
    closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Open {
    total: f32,
    node: u32,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap on total cost, then on node creation order.
        other
            .total
            .total_cmp(&self.total)
            .then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn dist_sq_2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    dx * dx + dz * dz
}

/// Twice the signed XZ area of `a`, `b`, `c`.
fn tri_area2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
    let (acx, acz) = (c[0] - a[0], c[2] - a[2]);
    acx * abz - abx * acz
}

/// Squared XZ distance from `p` to segment `a`–`b`, and the segment parameter.
fn dist_pt_seg_2d(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> (f32, f32) {
    let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
    let (dx, dz) = (p[0] - a[0], p[2] - a[2]);
    let len = abx * abx + abz * abz;
    let mut t = abx * dx + abz * dz;
    if len > 0.0 {
        t /= len;
    }
    let t = t.clamp(0.0, 1.0);
    let (ex, ez) = (a[0] + t * abx - p[0], a[2] + t * abz - p[2]);
    (ex * ex + ez * ez, t)
}

fn point_in_polygon(p: [f32; 3], verts: &[[f32; 3]]) -> bool {
    let n = verts.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (vi, vj) = (verts[i], verts[j]);
        if (vi[2] > p[2]) != (vj[2] > p[2])
            && p[0] < (vj[0] - vi[0]) * (p[2] - vi[2]) / (vj[2] - vi[2]) + vi[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

impl<'a> NavMeshQuery<'a> {
    /// Node budget of one path search.
    pub fn max_nodes(&self) -> usize {
        self.max_nodes
    }

    /// Indexes `mesh`. `max_nodes` bounds the polygons a single search may
    /// visit (at least 1).
    pub fn new(mesh: &'a NavMesh, max_nodes: usize) -> Self {
        Self::index(QueryMesh::Borrowed(mesh), max_nodes)
    }

    /// Keeps the mesh alive without tying the query to an external borrow.
    pub fn shared(mesh: Arc<NavMesh>, max_nodes: usize) -> NavMeshQuery<'static> {
        NavMeshQuery::index(QueryMesh::Shared(mesh), max_nodes)
    }

    fn index(mesh: QueryMesh<'a>, max_nodes: usize) -> Self {
        let bounds: Vec<Bounds> = (0..mesh.polygons().len())
            .map(|p| {
                let mut min = [f32::INFINITY; 3];
                let mut max = [f32::NEG_INFINITY; 3];
                for v in mesh.detail(p).vertices {
                    for a in 0..3 {
                        min[a] = min[a].min(v[a]);
                        max[a] = max[a].max(v[a]);
                    }
                }
                Bounds { min, max }
            })
            .collect();
        let (bmin, bmax) = mesh.bounds();
        let area = (bmax[0] - bmin[0]).max(0.0) * (bmax[2] - bmin[2]).max(0.0);
        let cell = (area / bounds.len().max(1) as f32).sqrt().max(0.5);
        let size = [
            (((bmax[0] - bmin[0]) / cell).ceil() as usize).clamp(1, 1024),
            (((bmax[2] - bmin[2]) / cell).ceil() as usize).clamp(1, 1024),
        ];
        let cell = ((bmax[0] - bmin[0]) / size[0] as f32)
            .max((bmax[2] - bmin[2]) / size[1] as f32)
            .max(f32::EPSILON);
        let polygon_count = mesh.polygons().len();
        let mut outgoing = vec![Vec::new(); polygon_count];
        for (i, link) in mesh.links().iter().enumerate() {
            let r = (polygon_count + i) as PolyRef;
            outgoing[link.start_polygon as usize].push(r);
            if link.bidirectional {
                outgoing[link.end_polygon as usize].push(r);
            }
        }
        let mut query = Self {
            outgoing,
            mesh,
            bounds,
            grid_origin: [bmin[0], bmin[2]],
            grid_cell: cell,
            grid_size: size,
            grid: vec![Vec::new(); size[0] * size[1]],
            max_nodes: max_nodes.max(1),
        };
        for p in 0..query.bounds.len() {
            let b = query.bounds[p];
            let (x0, z0) = query.cell_of(b.min[0], b.min[2]);
            let (x1, z1) = query.cell_of(b.max[0], b.max[2]);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    query.grid[x + z * size[0]].push(p as PolyRef);
                }
            }
        }
        query
    }

    pub fn mesh(&self) -> &NavMesh {
        &self.mesh
    }

    fn cell_of(&self, x: f32, z: f32) -> (usize, usize) {
        let cx = ((x - self.grid_origin[0]) / self.grid_cell).floor();
        let cz = ((z - self.grid_origin[1]) / self.grid_cell).floor();
        (
            (cx.max(0.0) as usize).min(self.grid_size[0] - 1),
            (cz.max(0.0) as usize).min(self.grid_size[1] - 1),
        )
    }

    fn poly_verts(&self, poly: PolyRef) -> Vec<[f32; 3]> {
        self.mesh.polygons()[poly as usize]
            .vertices
            .iter()
            .map(|&v| self.mesh.vertices()[v as usize])
            .collect()
    }

    fn area(&self, poly: PolyRef) -> u8 {
        match self.mesh.link(poly) {
            Some(link) => link.area,
            None => self.mesh.polygons()[poly as usize].area,
        }
    }

    /// Entry point, exit point and exit polygon of link `link` entered from
    /// polygon `from`.
    pub fn link_traversal(
        &self,
        link: PolyRef,
        from: PolyRef,
    ) -> Option<([f32; 3], [f32; 3], PolyRef)> {
        let l = self.mesh.link(link)?;
        if from == l.start_polygon {
            Some((l.start, l.end, l.end_polygon))
        } else if l.bidirectional && from == l.end_polygon {
            Some((l.end, l.start, l.start_polygon))
        } else {
            None
        }
    }

    fn valid(&self, poly: PolyRef) -> bool {
        (poly as usize) < self.mesh.polygons().len()
    }

    /// Polygons passing `filter` whose bounds overlap the box around
    /// `center`, in index order.
    pub fn query_polygons(
        &self,
        center: [f32; 3],
        half_extents: [f32; 3],
        filter: &QueryFilter,
    ) -> Vec<PolyRef> {
        let qmin = sub(center, half_extents);
        let qmax = [
            center[0] + half_extents[0],
            center[1] + half_extents[1],
            center[2] + half_extents[2],
        ];
        let (x0, z0) = self.cell_of(qmin[0], qmin[2]);
        let (x1, z1) = self.cell_of(qmax[0], qmax[2]);
        let mut found = Vec::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                for &p in &self.grid[x + z * self.grid_size[0]] {
                    let b = self.bounds[p as usize];
                    let overlaps = (0..3).all(|a| b.min[a] <= qmax[a] && b.max[a] >= qmin[a]);
                    if overlaps && filter.passes(self.area(p)) {
                        found.push(p);
                    }
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Floor height of `poly` under `(x, z)`.
    pub fn polygon_height(&self, poly: PolyRef, x: f32, z: f32) -> Option<f32> {
        if !self.valid(poly) {
            return None;
        }
        self.mesh.height_at(poly as usize, x, z)
    }

    /// Point of `poly` closest to `point`, on its detail surface, and
    /// whether `point` lies over the polygon.
    pub fn closest_point_on_polygon(
        &self,
        poly: PolyRef,
        point: [f32; 3],
    ) -> Option<([f32; 3], bool)> {
        if !self.valid(poly) {
            return None;
        }
        let verts = self.poly_verts(poly);
        let inside = point_in_polygon(point, &verts);
        let mut flat = point;
        if !inside {
            let n = verts.len();
            let mut best = f32::MAX;
            for i in 0..n {
                let (a, b) = (verts[(i + n - 1) % n], verts[i]);
                let (d, t) = dist_pt_seg_2d(point, a, b);
                if d < best {
                    best = d;
                    flat = lerp(a, b, t);
                }
            }
        }
        let y = self
            .mesh
            .height_at(poly as usize, flat[0], flat[2])
            .unwrap_or(flat[1]);
        Some(([flat[0], y, flat[2]], inside))
    }

    /// Polygon nearest to `center` within the box, with the closest point on
    /// it. A polygon right under or over the point wins over one beside it.
    pub fn find_nearest_polygon(
        &self,
        center: [f32; 3],
        half_extents: [f32; 3],
        filter: &QueryFilter,
    ) -> Option<(PolyRef, [f32; 3])> {
        let mut best: Option<(f32, PolyRef, [f32; 3])> = None;
        for p in self.query_polygons(center, half_extents, filter) {
            let Some((closest, over)) = self.closest_point_on_polygon(p, center) else {
                continue;
            };
            let d = if over {
                let dy = (center[1] - closest[1]).abs();
                dy * dy
            } else {
                let d = sub(center, closest);
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
            };
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, p, closest));
            }
        }
        best.map(|(_, p, c)| (p, c))
    }

    /// Shared edge of `from` and `to`, as `(left, right)` seen when moving
    /// from `from` into `to`.
    /// Through an off-mesh link the portal is a single point: the link end
    /// at `to` or `from`.
    pub fn portal(&self, from: PolyRef, to: PolyRef) -> Option<([f32; 3], [f32; 3])> {
        if self.mesh.link(to).is_some() {
            let (entry, _, _) = self.link_traversal(to, from)?;
            return Some((entry, entry));
        }
        if let Some(l) = self.mesh.link(from) {
            let exit = if to == l.end_polygon {
                l.end
            } else if l.bidirectional && to == l.start_polygon {
                l.start
            } else {
                return None;
            };
            return Some((exit, exit));
        }
        if !self.valid(from) {
            return None;
        }
        let poly = &self.mesh.polygons()[from as usize];
        let n = poly.vertices.len();
        let e = (0..n).find(|&e| poly.neighbors[e] == Some(to))?;
        let a = self.mesh.vertices()[poly.vertices[e] as usize];
        let b = self.mesh.vertices()[poly.vertices[(e + 1) % n] as usize];
        Some((a, b))
    }

    fn edge_mid(&self, from: PolyRef, to: PolyRef) -> [f32; 3] {
        let (l, r) = self.portal(from, to).unwrap_or(([0.0; 3], [0.0; 3]));
        lerp(l, r, 0.5)
    }

    /// Cheapest polygon corridor from `start` to `end`. Positions are where
    /// the character stands in each end polygon. Distances are scaled by the
    /// filter's area costs.
    ///
    /// The same search can be spread over several frames with
    /// [`Self::begin_path`], [`Self::continue_path`] and
    /// [`Self::finish_path`]; it gives the same corridor.
    pub fn find_path(
        &self,
        start: PolyRef,
        end: PolyRef,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        filter: &QueryFilter,
    ) -> Option<PolyPath> {
        let mut search = self.begin_path(start, end, start_pos, end_pos, filter)?;
        self.continue_path(&mut search, usize::MAX);
        Some(self.finish_path(&search))
    }

    /// Starts a path search that [`Self::continue_path`] advances a bounded
    /// number of steps at a time. The search owns its state and a copy of
    /// `filter`, so it can be kept between frames; it must be continued and
    /// finished with a query on the same mesh. `None` if either polygon does
    /// not exist.
    pub fn begin_path(
        &self,
        start: PolyRef,
        end: PolyRef,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        filter: &QueryFilter,
    ) -> Option<PathSearch> {
        if !self.valid(start) || !self.valid(end) {
            return None;
        }
        let slots = self.mesh.polygons().len() + self.mesh.links().len();
        let mut search = PathSearch {
            end,
            end_pos,
            filter: filter.clone(),
            slots,
            nodes: Vec::new(),
            index: vec![None; slots],
            open: BinaryHeap::new(),
            closest: (0.0, 0),
            out_of_nodes: false,
            reached: None,
            done: false,
        };
        let h0 = dist(start_pos, end_pos) * HEURISTIC_SCALE;
        search.nodes.push(Node {
            poly: start,
            parent: None,
            pos: start_pos,
            cost: 0.0,
            total: h0,
            closed: false,
        });
        search.index[start as usize] = Some(0);
        search.closest = (h0, 0);
        if start == end {
            search.reached = Some(0);
            search.done = true;
        } else {
            search.open.push(Open { total: h0, node: 0 });
        }
        Some(search)
    }

    /// Closes up to `max_steps` polygons of `search` and returns the number
    /// closed. Once [`PathSearch::is_done`], further calls do nothing. A
    /// search begun on another mesh stops at once with what it has.
    pub fn continue_path(&self, search: &mut PathSearch, max_steps: usize) -> usize {
        if search.slots != self.mesh.polygons().len() + self.mesh.links().len() {
            search.done = true;
        }
        let mut steps = 0;
        while !search.done && steps < max_steps {
            let Some(Open { total, node }) = search.open.pop() else {
                search.done = true;
                break;
            };
            let current = search.nodes[node as usize];
            if current.closed || total > current.total {
                continue;
            }
            steps += 1;
            search.nodes[node as usize].closed = true;
            if current.poly == search.end {
                search.reached = Some(node);
                search.done = true;
                break;
            }
            self.expand(search, node, current);
        }
        steps
    }

    fn expand(&self, search: &mut PathSearch, node: u32, current: Node) {
        let PathSearch {
            end,
            end_pos,
            filter,
            nodes,
            index,
            open,
            closest,
            out_of_nodes,
            ..
        } = search;
        let (end, end_pos) = (*end, *end_pos);
        let area_cost = filter.area_cost(self.area(current.poly));
        let parent_poly = current.parent.map(|p| nodes[p as usize].poly);
        let successors: Vec<PolyRef> = if self.mesh.link(current.poly).is_some() {
            parent_poly
                .and_then(|from| self.link_traversal(current.poly, from))
                .map(|(_, _, exit)| exit)
                .into_iter()
                .collect()
        } else {
            let poly = &self.mesh.polygons()[current.poly as usize];
            poly.neighbors
                .iter()
                .flatten()
                .chain(&self.outgoing[current.poly as usize])
                .copied()
                .collect()
        };
        for neighbor in successors {
            if Some(neighbor) == parent_poly || !filter.passes(self.area(neighbor)) {
                continue;
            }
            let existing = index[neighbor as usize];
            let pos = match existing {
                Some(k) => nodes[k as usize].pos,
                None => self.edge_mid(current.poly, neighbor),
            };
            let (cost, heuristic) = if neighbor == end {
                let step = dist(current.pos, pos) * area_cost;
                let finish = dist(pos, end_pos) * filter.area_cost(self.area(neighbor));
                (current.cost + step + finish, 0.0)
            } else {
                let step = dist(current.pos, pos) * area_cost;
                (current.cost + step, dist(pos, end_pos) * HEURISTIC_SCALE)
            };
            let total = cost + heuristic;
            let k = match existing {
                Some(k) => {
                    if total >= nodes[k as usize].total {
                        continue;
                    }
                    k
                }
                None => {
                    if nodes.len() >= self.max_nodes {
                        *out_of_nodes = true;
                        continue;
                    }
                    nodes.push(Node {
                        poly: neighbor,
                        parent: None,
                        pos,
                        cost: 0.0,
                        total: 0.0,
                        closed: false,
                    });
                    let k = (nodes.len() - 1) as u32;
                    index[neighbor as usize] = Some(k);
                    k
                }
            };
            let n = &mut nodes[k as usize];
            n.parent = Some(node);
            n.cost = cost;
            n.total = total;
            n.closed = false;
            open.push(Open { total, node: k });
            if heuristic < closest.0 {
                *closest = (heuristic, k);
            }
        }
    }

    /// Corridor found so far by `search`: complete once the end polygon is
    /// reached, otherwise up to the explored polygon closest to the goal.
    pub fn finish_path(&self, search: &PathSearch) -> PolyPath {
        let (last, complete) = match search.reached {
            Some(k) => (k, true),
            None => (search.closest.1, false),
        };
        let nodes = &search.nodes;
        let mut polygons = Vec::new();
        let mut cursor = Some(last);
        while let Some(k) = cursor {
            polygons.push(nodes[k as usize].poly);
            cursor = nodes[k as usize].parent;
            if polygons.len() > nodes.len() {
                break;
            }
        }
        polygons.reverse();
        PolyPath {
            polygons,
            complete,
            out_of_nodes: search.out_of_nodes,
        }
    }

    /// Corners of the shortest path through `corridor` from `start_pos` to
    /// `end_pos` (both clamped to their end polygons), by pulling a string
    /// through the shared edges.
    ///
    /// An off-mesh link in the corridor gives a corner of kind
    /// [`CornerKind::OffMeshLink`] at its entry, whose polygon is the link;
    /// the path resumes at its exit.
    pub fn find_straight_path(
        &self,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        corridor: &[PolyRef],
    ) -> Option<Vec<Corner>> {
        let Some(k) = corridor.iter().position(|&p| self.mesh.link(p).is_some()) else {
            return self.straight_segment(start_pos, end_pos, corridor);
        };
        if k == 0 || k + 1 >= corridor.len() {
            return None;
        }
        let (entry, exit, exit_poly) = self.link_traversal(corridor[k], corridor[k - 1])?;
        if exit_poly != corridor[k + 1] {
            return None;
        }
        let mut corners = self.straight_segment(start_pos, entry, &corridor[..k])?;
        let last = corners.last_mut()?;
        last.kind = CornerKind::OffMeshLink;
        last.polygon = corridor[k];
        last.position = entry;
        let rest = self.find_straight_path(exit, end_pos, &corridor[k + 1..])?;
        corners.extend(rest.into_iter().map(|mut c| {
            if c.kind == CornerKind::Start {
                c.kind = CornerKind::Turn;
            }
            c
        }));
        Some(corners)
    }

    fn straight_segment(
        &self,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        corridor: &[PolyRef],
    ) -> Option<Vec<Corner>> {
        let (&first, &last) = (corridor.first()?, corridor.last()?);
        let (start, _) = self.closest_point_on_polygon(first, start_pos)?;
        let (end, _) = self.closest_point_on_polygon(last, end_pos)?;
        let mut corners = vec![Corner {
            position: start,
            kind: CornerKind::Start,
            polygon: first,
        }];
        let push = |corners: &mut Vec<Corner>, position: [f32; 3], polygon: PolyRef| {
            if corners
                .last()
                .is_some_and(|c| dist_sq_2d(c.position, position) < SAME_POINT_SQ)
            {
                return;
            }
            corners.push(Corner {
                position,
                kind: CornerKind::Turn,
                polygon,
            });
        };

        let (mut apex, mut left, mut right) = (start, start, start);
        let (mut left_index, mut right_index) = (0usize, 0usize);
        let (mut left_poly, mut right_poly) = (first, first);
        let mut i = 0usize;
        while i < corridor.len() {
            let (pl, pr, next_poly) = if i + 1 < corridor.len() {
                let (l, r) = self.portal(corridor[i], corridor[i + 1])?;
                if i == 0 && dist_pt_seg_2d(apex, l, r).0 < SAME_POINT_SQ {
                    i += 1;
                    continue;
                }
                (l, r, corridor[i + 1])
            } else {
                (end, end, last)
            };

            // Tighten the right side of the funnel.
            if tri_area2(apex, right, pr) <= 0.0 {
                if dist_sq_2d(apex, right) < SAME_POINT_SQ || tri_area2(apex, left, pr) > 0.0 {
                    right = pr;
                    right_index = i;
                    right_poly = next_poly;
                } else {
                    apex = left;
                    let apex_index = left_index;
                    push(&mut corners, apex, left_poly);
                    left = apex;
                    right = apex;
                    left_index = apex_index;
                    right_index = apex_index;
                    i = apex_index + 1;
                    continue;
                }
            }
            // Tighten the left side.
            if tri_area2(apex, left, pl) >= 0.0 {
                if dist_sq_2d(apex, left) < SAME_POINT_SQ || tri_area2(apex, right, pl) < 0.0 {
                    left = pl;
                    left_index = i;
                    left_poly = next_poly;
                } else {
                    apex = right;
                    let apex_index = right_index;
                    push(&mut corners, apex, right_poly);
                    left = apex;
                    right = apex;
                    left_index = apex_index;
                    right_index = apex_index;
                    i = apex_index + 1;
                    continue;
                }
            }
            i += 1;
        }
        if corners.last().is_some_and(|c| {
            c.kind != CornerKind::Start && dist_sq_2d(c.position, end) < SAME_POINT_SQ
        }) {
            corners.pop();
        }
        corners.push(Corner {
            position: end,
            kind: CornerKind::End,
            polygon: last,
        });
        Some(corners)
    }

    /// Entering and leaving parameters of segment `p0`–`p1` through a convex
    /// polygon, and the edge through which it leaves (`None` when the end
    /// lies inside). Edge `e` runs from vertex `e` to vertex `e + 1`.
    fn clip_segment(
        p0: [f32; 3],
        p1: [f32; 3],
        verts: &[[f32; 3]],
    ) -> Option<(f32, f32, Option<usize>)> {
        const EPS: f32 = 1e-6;
        let n = verts.len();
        let centroid = verts
            .iter()
            .fold([0.0f32; 3], |c, v| [c[0] + v[0], 0.0, c[2] + v[2]])
            .map(|c| c / n as f32);
        let dir = sub(p1, p0);
        let (mut tmin, mut tmax) = (0.0f32, 1.0f32);
        let mut leave = None;
        for e in 0..n {
            let (a, b) = (verts[e], verts[(e + 1) % n]);
            let mut normal = [b[2] - a[2], -(b[0] - a[0])];
            if normal[0] * (centroid[0] - a[0]) + normal[1] * (centroid[2] - a[2]) > 0.0 {
                normal = [-normal[0], -normal[1]];
            }
            let len = (normal[0] * normal[0] + normal[1] * normal[1]).sqrt();
            if len <= f32::EPSILON {
                continue;
            }
            let normal = [normal[0] / len, normal[1] / len];
            let outside = normal[0] * (p0[0] - a[0]) + normal[1] * (p0[2] - a[2]);
            let den = normal[0] * dir[0] + normal[1] * dir[2];
            if den.abs() < EPS {
                if outside > EPS {
                    return None;
                }
                continue;
            }
            let t = -outside / den;
            if den < 0.0 {
                tmin = tmin.max(t);
            } else if t < tmax {
                tmax = t;
                leave = Some(e);
            }
            if tmin > tmax + EPS {
                return None;
            }
        }
        Some((tmin, tmax, leave))
    }

    /// Walks the straight segment from `start_pos` towards `end_pos` across
    /// polygons until it leaves the mesh or reaches the end.
    pub fn raycast(
        &self,
        start: PolyRef,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        filter: &QueryFilter,
    ) -> Option<RaycastHit> {
        if !self.valid(start) {
            return None;
        }
        let mut hit = RaycastHit {
            t: None,
            normal: [0.0; 3],
            polygons: Vec::new(),
        };
        let mut current = start;
        let mut previous: Option<PolyRef> = None;
        for _ in 0..self.max_nodes {
            hit.polygons.push(current);
            let verts = self.poly_verts(current);
            let Some((_, tmax, leave)) = Self::clip_segment(start_pos, end_pos, &verts) else {
                // The segment misses the polygon: report a hit at the start.
                hit.t = Some(0.0);
                return Some(hit);
            };
            let Some(edge) = leave else {
                return Some(hit);
            };
            let poly = &self.mesh.polygons()[current as usize];
            let next = poly.neighbors[edge]
                .filter(|&n| filter.passes(self.area(n)) && Some(n) != previous);
            match next {
                Some(n) => {
                    previous = Some(current);
                    current = n;
                }
                None => {
                    hit.t = Some(tmax);
                    let (a, b) = (verts[edge], verts[(edge + 1) % verts.len()]);
                    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
                    let len = (dx * dx + dz * dz).sqrt().max(f32::EPSILON);
                    let mut normal = [dz / len, 0.0, -dx / len];
                    let dir = sub(end_pos, start_pos);
                    if normal[0] * dir[0] + normal[2] * dir[2] > 0.0 {
                        normal = [-normal[0], 0.0, -normal[2]];
                    }
                    hit.normal = normal;
                    return Some(hit);
                }
            }
        }
        hit.t = Some(0.0);
        Some(hit)
    }

    /// Moves from `start_pos` towards `end_pos` along the surface, sliding
    /// along walls, without leaving polygons that pass `filter`. Returns the
    /// reached position and the polygons from `start` to the final one.
    pub fn move_along_surface(
        &self,
        start: PolyRef,
        start_pos: [f32; 3],
        end_pos: [f32; 3],
        filter: &QueryFilter,
    ) -> Option<([f32; 3], Vec<PolyRef>)> {
        if !self.valid(start) {
            return None;
        }
        let search = lerp(start_pos, end_pos, 0.5);
        let radius = dist(start_pos, end_pos) * 0.5 + 0.001;
        let radius_sq = radius * radius;
        let mut parent: Vec<Option<PolyRef>> = vec![None; self.mesh.polygons().len()];
        let mut visited = vec![false; self.mesh.polygons().len()];
        visited[start as usize] = true;
        let mut queue = VecDeque::from([start]);
        let mut best = (f32::MAX, start, start_pos);
        let mut expanded = 0;
        while let Some(current) = queue.pop_front() {
            expanded += 1;
            let verts = self.poly_verts(current);
            if point_in_polygon(end_pos, &verts) {
                best = (0.0, current, end_pos);
                break;
            }
            let poly = &self.mesh.polygons()[current as usize];
            let n = verts.len();
            for e in 0..n {
                let (a, b) = (verts[e], verts[(e + 1) % n]);
                let neighbor = poly.neighbors[e].filter(|&nb| filter.passes(self.area(nb)));
                match neighbor {
                    None => {
                        let (d, t) = dist_pt_seg_2d(end_pos, a, b);
                        if d < best.0 {
                            best = (d, current, lerp(a, b, t));
                        }
                    }
                    Some(nb) => {
                        if visited[nb as usize] || dist_pt_seg_2d(search, a, b).0 > radius_sq {
                            continue;
                        }
                        if expanded + queue.len() >= self.max_nodes {
                            continue;
                        }
                        visited[nb as usize] = true;
                        parent[nb as usize] = Some(current);
                        queue.push_back(nb);
                    }
                }
            }
        }
        let (_, poly, mut position) = best;
        if let Some(y) = self.mesh.height_at(poly as usize, position[0], position[2]) {
            position[1] = y;
        }
        let mut path = vec![poly];
        let mut cursor = parent[poly as usize];
        while let Some(p) = cursor {
            path.push(p);
            cursor = parent[p as usize];
        }
        path.reverse();
        Some((position, path))
    }

    /// Polygons reachable from `start` without leaving the circle, each with
    /// its parent and travel cost, nearest first.
    pub fn find_polygons_around_circle(
        &self,
        start: PolyRef,
        center: [f32; 3],
        radius: f32,
        filter: &QueryFilter,
    ) -> Vec<(PolyRef, Option<PolyRef>, f32)> {
        self.dijkstra(start, center, radius, filter)
            .into_iter()
            .map(|n| (n.poly, n.parent, n.cost))
            .collect()
    }

    fn dijkstra(
        &self,
        start: PolyRef,
        center: [f32; 3],
        radius: f32,
        filter: &QueryFilter,
    ) -> Vec<CircleNode> {
        if !self.valid(start) {
            return Vec::new();
        }
        let radius_sq = radius * radius;
        let mut nodes = vec![CircleNode {
            poly: start,
            parent: None,
            pos: center,
            cost: 0.0,
            closed: false,
        }];
        let mut index: Vec<Option<u32>> = vec![None; self.mesh.polygons().len()];
        index[start as usize] = Some(0);
        let mut open = BinaryHeap::from([Open {
            total: 0.0,
            node: 0,
        }]);
        let mut order = Vec::new();
        while let Some(Open { total, node }) = open.pop() {
            let current = nodes[node as usize];
            if current.closed || total > current.cost {
                continue;
            }
            nodes[node as usize].closed = true;
            order.push(node);
            let poly = &self.mesh.polygons()[current.poly as usize];
            let n = poly.vertices.len();
            for e in 0..n {
                let Some(nb) = poly.neighbors[e] else {
                    continue;
                };
                if !filter.passes(self.area(nb)) || Some(nb) == current.parent {
                    continue;
                }
                let a = self.mesh.vertices()[poly.vertices[e] as usize];
                let b = self.mesh.vertices()[poly.vertices[(e + 1) % n] as usize];
                if dist_pt_seg_2d(center, a, b).0 > radius_sq {
                    continue;
                }
                let pos = lerp(a, b, 0.5);
                let cost = current.cost + dist(current.pos, pos) * filter.area_cost(poly.area);
                let k = match index[nb as usize] {
                    Some(k) => {
                        if nodes[k as usize].closed || cost >= nodes[k as usize].cost {
                            continue;
                        }
                        k
                    }
                    None => {
                        if nodes.len() >= self.max_nodes {
                            continue;
                        }
                        nodes.push(CircleNode {
                            poly: nb,
                            parent: None,
                            pos,
                            cost: 0.0,
                            closed: false,
                        });
                        let k = (nodes.len() - 1) as u32;
                        index[nb as usize] = Some(k);
                        k
                    }
                };
                let node_ref = &mut nodes[k as usize];
                node_ref.parent = Some(current.poly);
                node_ref.cost = cost;
                node_ref.pos = pos;
                open.push(Open {
                    total: cost,
                    node: k,
                });
            }
        }
        order.into_iter().map(|k| nodes[k as usize]).collect()
    }

    /// Nearest wall edge to `center` among polygons reachable within
    /// `max_radius`. `None` when no wall lies within the radius.
    pub fn find_distance_to_wall(
        &self,
        start: PolyRef,
        center: [f32; 3],
        max_radius: f32,
        filter: &QueryFilter,
    ) -> Option<WallHit> {
        let mut best: Option<(f32, [f32; 3])> = None;
        let radius_sq = max_radius * max_radius;
        for node in self.dijkstra(start, center, max_radius, filter) {
            let poly = &self.mesh.polygons()[node.poly as usize];
            let n = poly.vertices.len();
            for e in 0..n {
                if poly.neighbors[e].is_some_and(|nb| filter.passes(self.area(nb))) {
                    continue;
                }
                let a = self.mesh.vertices()[poly.vertices[e] as usize];
                let b = self.mesh.vertices()[poly.vertices[(e + 1) % n] as usize];
                let (d, t) = dist_pt_seg_2d(center, a, b);
                if d <= radius_sq && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, lerp(a, b, t)));
                }
            }
        }
        best.map(|(d, position)| {
            let distance = d.sqrt();
            let (dx, dz) = (center[0] - position[0], center[2] - position[2]);
            let len = (dx * dx + dz * dz).sqrt();
            let normal = if len > f32::EPSILON {
                [dx / len, 0.0, dz / len]
            } else {
                [0.0; 3]
            };
            WallHit {
                distance,
                position,
                normal,
            }
        })
    }

    /// Wall edges of the polygons reachable from `start` within `radius`
    /// of `center`, nearest first, at most `max` of them. A wall is an edge
    /// without a neighbour passing `filter`.
    pub fn wall_segments(
        &self,
        start: PolyRef,
        center: [f32; 3],
        radius: f32,
        filter: &QueryFilter,
        max: usize,
    ) -> Vec<([f32; 3], [f32; 3])> {
        let radius_sq = radius * radius;
        let mut walls: Vec<(f32, usize, [f32; 3], [f32; 3])> = Vec::new();
        for node in self.dijkstra(start, center, radius, filter) {
            let poly = &self.mesh.polygons()[node.poly as usize];
            let n = poly.vertices.len();
            for e in 0..n {
                if poly.neighbors[e].is_some_and(|nb| filter.passes(self.area(nb))) {
                    continue;
                }
                let a = self.mesh.vertices()[poly.vertices[e] as usize];
                let b = self.mesh.vertices()[poly.vertices[(e + 1) % n] as usize];
                let (d, _) = dist_pt_seg_2d(center, a, b);
                if d <= radius_sq {
                    walls.push((d, walls.len(), a, b));
                }
            }
        }
        walls.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        walls
            .into_iter()
            .take(max)
            .map(|(_, _, a, b)| (a, b))
            .collect()
    }

    /// Uniformly distributed point over the polygons passing `filter`.
    /// `random` must return values in `[0, 1)`; the caller owns the seed.
    pub fn find_random_point(
        &self,
        filter: &QueryFilter,
        mut random: impl FnMut() -> f32,
    ) -> Option<(PolyRef, [f32; 3])> {
        let mut chosen: Option<PolyRef> = None;
        let mut total = 0.0f32;
        for p in 0..self.mesh.polygons().len() {
            let poly = p as PolyRef;
            if !filter.passes(self.area(poly)) {
                continue;
            }
            let area = self.mesh.polygon_area_xz(p);
            if area <= 0.0 {
                continue;
            }
            total += area;
            if random() * total <= area {
                chosen = Some(poly);
            }
        }
        let poly = chosen?;
        let verts = self.poly_verts(poly);
        let point = random_point_in_convex(&verts, random(), random(), random());
        let y = self
            .mesh
            .height_at(poly as usize, point[0], point[2])
            .unwrap_or(point[1]);
        Some((poly, [point[0], y, point[2]]))
    }
}

#[derive(Clone, Copy, Debug)]
struct CircleNode {
    poly: PolyRef,
    parent: Option<PolyRef>,
    pos: [f32; 3],
    cost: f32,
    closed: bool,
}

/// Uniform point in a convex polygon from three uniform numbers.
fn random_point_in_convex(verts: &[[f32; 3]], s: f32, t: f32, u: f32) -> [f32; 3] {
    let n = verts.len();
    let areas: Vec<f32> = (2..n)
        .map(|i| tri_area2(verts[0], verts[i - 1], verts[i]).abs())
        .collect();
    let total: f32 = areas.iter().sum();
    let threshold = s * total;
    let mut acc = 0.0;
    let mut tri = n - 1;
    for (k, &a) in areas.iter().enumerate() {
        if threshold <= acc + a {
            tri = k + 2;
            break;
        }
        acc += a;
    }
    let (a, b, c) = (verts[0], verts[tri - 1], verts[tri]);
    let (mut r1, mut r2) = (t, u);
    if r1 + r2 > 1.0 {
        r1 = 1.0 - r1;
        r2 = 1.0 - r2;
    }
    [
        a[0] + (b[0] - a[0]) * r1 + (c[0] - a[0]) * r2,
        a[1] + (b[1] - a[1]) * r1 + (c[1] - a[1]) * r2,
        a[2] + (b[2] - a[2]) * r1 + (c[2] - a[2]) * r2,
    ]
}
