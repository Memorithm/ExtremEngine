// Skeletal skinning compute pass: linear blend or dual quaternion.
// Output: two vec4 per vertex (position, normal), w unused.

struct Params {
    count: u32,
    method: u32,
    joints: u32,
    row: u32,
}

struct Vertex {
    position: vec4f,
    normal: vec4f,
    joints: vec4u,
    weights: vec4f,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<storage, read> palette: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> skinned: array<vec4f>;
// Rejected vertices: singular blends keep their rest attributes.
@group(0) @binding(4) var<storage, read_write> status: array<atomic<u32>, 4>;

// Morph targets: per vertex a (start, count) range of offsets, each tagged
// with its target; weights per target.
struct MorphDelta {
    position: vec3f,
    target_index: u32,
    normal: vec3f,
    pad: u32,
}
@group(0) @binding(5) var<storage, read> morph_table: array<vec2u>;
@group(0) @binding(6) var<storage, read> morph_deltas: array<MorphDelta>;
@group(0) @binding(7) var<storage, read> morph_weights: array<f32>;

const SINGULAR_EPSILON: f32 = 1e-6;

struct Skinned {
    position: vec3f,
    normal: vec3f,
    valid: bool,
}

fn rotate(q: vec4f, v: vec3f) -> vec3f {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn linear(v: Vertex) -> Skinned {
    var c0 = vec3f(0.0);
    var c1 = vec3f(0.0);
    var c2 = vec3f(0.0);
    var t = vec3f(0.0);
    for (var k = 0u; k < 4u; k++) {
        let w = v.weights[k];
        if (w > 0.0) {
            let base = v.joints[k] * 4u;
            c0 += palette[base].xyz * w;
            c1 += palette[base + 1u].xyz * w;
            c2 += palette[base + 2u].xyz * w;
            t += palette[base + 3u].xyz * w;
        }
    }
    let p = v.position.xyz;
    let n = v.normal.xyz;
    let position = c0 * p.x + c1 * p.y + c2 * p.z + t;
    // Inverse transpose of the blended linear part, through cofactors.
    let bc = cross(c1, c2);
    let det = dot(c0, bc);
    let scale = length(c0) * length(c1) * length(c2);
    if (abs(det) <= SINGULAR_EPSILON * scale || scale == 0.0) {
        return Skinned(p, n, false);
    }
    let normal = normalize((bc * n.x + cross(c2, c0) * n.y + cross(c0, c1) * n.z) / det);
    return Skinned(position, normal, true);
}

fn dual_quaternion(v: Vertex) -> Skinned {
    var real = vec4f(0.0);
    var dual = vec4f(0.0);
    var pivot = vec4f(0.0);
    var first = true;
    for (var k = 0u; k < 4u; k++) {
        let w = v.weights[k];
        if (w > 0.0) {
            let base = v.joints[k] * 2u;
            let r = palette[base];
            let d = palette[base + 1u];
            if (first) {
                pivot = r;
                first = false;
            }
            let s = select(w, -w, dot(pivot, r) < 0.0);
            real += r * s;
            dual += d * s;
        }
    }
    let len = length(real);
    if (len <= 1e-6) {
        return Skinned(v.position.xyz, v.normal.xyz, false);
    }
    real /= len;
    dual /= len;
    let t = 2.0 * (real.w * dual.xyz - dual.w * real.xyz + cross(real.xyz, dual.xyz));
    let position = rotate(real, v.position.xyz) + t;
    let normal = normalize(rotate(real, v.normal.xyz));
    return Skinned(position, normal, true);
}

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x + id.y * params.row;
    if (index >= params.count) {
        return;
    }
    var v = vertices[index];
    let range = morph_table[index];
    if (range.y > 0u) {
        var p = v.position.xyz;
        var n = v.normal.xyz;
        var touched = false;
        for (var k = range.x; k < range.x + range.y; k++) {
            let d = morph_deltas[k];
            let w = morph_weights[d.target_index];
            if (w != 0.0) {
                p += d.position * w;
                n += d.normal * w;
                touched = true;
            }
        }
        if (touched) {
            v.position = vec4f(p, 1.0);
            if (dot(n, n) > 1e-12) {
                v.normal = vec4f(normalize(n), 0.0);
            }
        }
    }
    var out: Skinned;
    if (params.method == 1u) {
        out = dual_quaternion(v);
    } else {
        out = linear(v);
    }
    if (!out.valid) {
        atomicAdd(&status[0], 1u);
    }
    skinned[index * 2u] = vec4f(out.position, 1.0);
    skinned[index * 2u + 1u] = vec4f(out.normal, 0.0);
}
