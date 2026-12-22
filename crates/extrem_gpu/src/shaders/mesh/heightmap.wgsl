// Heightmap terrain expansion: writes the vertices and indices of every drawn patch in the
// regular mesh vertex format (position, linear colour, normal), so terrain goes through the
// same pipelines as any other mesh. Quads and skirts follow the CPU patch mesher: diagonal
// from the minimum to the maximum corner, central-difference normals at the patch stride,
// whole quads removed when they hold a hole or miss a corner, skirts on solid border quads.

struct HeightmapLayerUniforms {
    // Quads per patch side, vertices per patch, indices per patch, reserved.
    counts: vec4u,
    // Skirt depth, reserved.
    skirt: vec4f,
}

struct HeightmapTileUniforms {
    // World X/Z of sample (0, 0), vertex spacing, reserved.
    placement: vec4f,
    // Quads per side, apron width, first patch slot of this tile, reserved.
    grid_layout: vec4u,
}

@group(0) @binding(0) var<uniform> layer: HeightmapLayerUniforms;
// Minimum sample X/Z inside the tile, stride, reserved; one entry per patch slot.
@group(0) @binding(1) var<storage, read> patches: array<vec4u>;
@group(0) @binding(2) var<storage, read_write> vertices: array<f32>;
@group(0) @binding(3) var<storage, read_write> indices: array<u32>;

@group(1) @binding(0) var<uniform> tile: HeightmapTileUniforms;
// (size + 1 + 2 * apron)^2 heights; sample (x, z) is texel (x + apron, z + apron).
@group(1) @binding(1) var heights: texture_2d<f32>;
// (size + 1)^2 sRGB colours, one per sample, read back as linear values.
@group(1) @binding(2) var colors: texture_2d<f32>;
// size^2 quads; level k marks aligned 2^k blocks holding an open quad.
@group(1) @binding(3) var holes: texture_2d<u32>;

fn height_at(x: i32, z: i32) -> f32 {
    let apron = i32(tile.grid_layout.y);
    let last = i32(tile.grid_layout.x) + 2 * apron;
    let texel = clamp(vec2i(x + apron, z + apron), vec2i(0), vec2i(last));
    return textureLoad(heights, texel, 0).x;
}

// Grid position of vertex `v` of a patch: (column, row, skirt flag). Skirt vertices come
// in pairs per border segment, edges in the order near Z, far Z, near X, far X.
fn grid_vertex(v: u32) -> vec3u {
    let cells = layer.counts.x;
    let n = cells + 1u;
    if v < n * n {
        return vec3u(v % n, v / n, 0u);
    }
    let s = v - n * n;
    let segment = s / 2u;
    let second = s % 2u == 1u;
    let edge = segment / cells;
    let k = segment % cells;
    var first_end: vec2u;
    var second_end: vec2u;
    switch edge {
        case 0u: { first_end = vec2u(k, 0u); second_end = vec2u(k + 1u, 0u); }
        case 1u: { first_end = vec2u(k + 1u, cells); second_end = vec2u(k, cells); }
        case 2u: { first_end = vec2u(0u, k + 1u); second_end = vec2u(0u, k); }
        default: { first_end = vec2u(cells, k); second_end = vec2u(cells, k + 1u); }
    }
    return vec3u(select(first_end, second_end, second), 1u);
}

@compute @workgroup_size(64)
fn expand_vertices(@builtin(global_invocation_id) id: vec3u) {
    let v = id.x;
    if v >= layer.counts.y {
        return;
    }
    let slot = tile.grid_layout.z + id.y;
    let entry = patches[slot];
    let g = grid_vertex(v);
    let size = i32(tile.grid_layout.x);
    let stride = i32(entry.z);
    let x = min(i32(entry.x) + i32(g.x) * stride, size);
    let z = min(i32(entry.y) + i32(g.y) * stride, size);
    let spacing = tile.placement.z;
    let dx = height_at(x + stride, z) - height_at(x - stride, z);
    let dz = height_at(x, z + stride) - height_at(x, z - stride);
    let normal = normalize(vec3f(-dx, 2.0 * spacing * f32(stride), -dz));
    var y = height_at(x, z);
    if g.z != 0u {
        y -= layer.skirt.x;
    }
    let color = textureLoad(colors, vec2i(x, z), 0).rgb;
    let base = (slot * layer.counts.y + v) * 9u;
    vertices[base] = tile.placement.x + f32(x) * spacing;
    vertices[base + 1u] = y;
    vertices[base + 2u] = tile.placement.y + f32(z) * spacing;
    vertices[base + 3u] = color.r;
    vertices[base + 4u] = color.g;
    vertices[base + 5u] = color.b;
    vertices[base + 6u] = normal.x;
    vertices[base + 7u] = normal.y;
    vertices[base + 8u] = normal.z;
}

// One invocation per quad, then one per skirt segment.
@compute @workgroup_size(64)
fn expand_indices(@builtin(global_invocation_id) id: vec3u) {
    let cells = layer.counts.x;
    let n = cells + 1u;
    let item = id.x;
    if item >= cells * cells + 4u * cells {
        return;
    }
    let slot = tile.grid_layout.z + id.y;
    let entry = patches[slot];
    let stride = entry.z;
    let level = firstTrailingBit(stride);
    let first = slot * layer.counts.y;
    let out = slot * layer.counts.z + item * 6u;
    let skirt = item >= cells * cells;
    var quad: vec2u;
    var tri: array<u32, 6>;
    if !skirt {
        quad = vec2u(item % cells, item / cells);
        let a = first + quad.y * n + quad.x;
        let c = a + n;
        tri = array(a, c, c + 1u, a, c + 1u, a + 1u);
    } else {
        let segment = item - cells * cells;
        let edge = segment / cells;
        let k = segment % cells;
        switch edge {
            case 0u: { quad = vec2u(k, 0u); }
            case 1u: { quad = vec2u(k, cells - 1u); }
            case 2u: { quad = vec2u(0u, k); }
            default: { quad = vec2u(cells - 1u, k); }
        }
        let e0 = grid_vertex(n * n + segment * 2u);
        let e1 = grid_vertex(n * n + segment * 2u + 1u);
        let a = first + e0.y * n + e0.x;
        let b = first + e1.y * n + e1.x;
        let lowered = first + n * n + segment * 2u;
        tri = array(a, b, lowered + 1u, a, lowered + 1u, lowered);
    }
    let qx = i32(entry.x + quad.x * stride);
    let qz = i32(entry.y + quad.y * stride);
    let open = textureLoad(holes, vec2i(qx, qz) >> vec2u(level), i32(level)).x != 0u;
    // Removed quads, their skirts and skirts of depth zero become degenerate triangles.
    let keep = !open && (!skirt || layer.skirt.x > 0.0);
    for (var i = 0u; i < 6u; i++) {
        indices[out + i] = select(first, tri[i], keep);
    }
}
