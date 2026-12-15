//! Exact predicates on the XZ plane for outline vertices in voxel units.
//! "Left" follows the outline winding: `area2 < 0`.

use crate::contour::ContourVertex;

pub(crate) fn area2(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> i64 {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[2]) - i64::from(a[2]))
        - (i64::from(c[0]) - i64::from(a[0])) * (i64::from(b[2]) - i64::from(a[2]))
}

pub(crate) fn left(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) < 0
}

pub(crate) fn left_on(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) <= 0
}

pub(crate) fn collinear(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    area2(a, b, c) == 0
}

pub(crate) fn same_xz(a: &ContourVertex, b: &ContourVertex) -> bool {
    a[0] == b[0] && a[2] == b[2]
}

pub(crate) fn intersect_prop(
    a: &ContourVertex,
    b: &ContourVertex,
    c: &ContourVertex,
    d: &ContourVertex,
) -> bool {
    if collinear(a, b, c) || collinear(a, b, d) || collinear(c, d, a) || collinear(c, d, b) {
        return false;
    }
    (left(a, b, c) ^ left(a, b, d)) && (left(c, d, a) ^ left(c, d, b))
}

pub(crate) fn between(a: &ContourVertex, b: &ContourVertex, c: &ContourVertex) -> bool {
    if !collinear(a, b, c) {
        return false;
    }
    let axis = if a[0] != b[0] { 0 } else { 2 };
    (a[axis] <= c[axis] && c[axis] <= b[axis]) || (a[axis] >= c[axis] && c[axis] >= b[axis])
}

pub(crate) fn intersect(
    a: &ContourVertex,
    b: &ContourVertex,
    c: &ContourVertex,
    d: &ContourVertex,
) -> bool {
    intersect_prop(a, b, c, d)
        || between(a, b, c)
        || between(a, b, d)
        || between(c, d, a)
        || between(c, d, b)
}
