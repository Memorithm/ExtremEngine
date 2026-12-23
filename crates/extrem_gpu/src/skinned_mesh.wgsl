// Copies skinned positions and normals (two vec4 per vertex) into the
// renderer's mesh vertex buffer (position, colour, normal: nine floats),
// keeping the authored colours, and the previous frame's positions into the
// buffer the geometry prepass reads for motion.
struct Params {
    count: u32,
    row: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<storage, read> skinned: array<vec4f>;
@group(0) @binding(1) var<storage, read> before: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> vertices: array<f32>;
@group(0) @binding(3) var<storage, read_write> previous: array<f32>;
@group(0) @binding(4) var<uniform> params: Params;

@compute @workgroup_size(64)
fn cs_repack(@builtin(global_invocation_id) id: vec3u) {
    let i = id.y * params.row + id.x;
    if i >= params.count {
        return;
    }
    let position = skinned[2u * i].xyz;
    let normal = skinned[2u * i + 1u].xyz;
    let past = before[2u * i].xyz;
    let o = 9u * i;
    vertices[o] = position.x;
    vertices[o + 1u] = position.y;
    vertices[o + 2u] = position.z;
    vertices[o + 6u] = normal.x;
    vertices[o + 7u] = normal.y;
    vertices[o + 8u] = normal.z;
    previous[o] = past.x;
    previous[o + 1u] = past.y;
    previous[o + 2u] = past.z;
}
