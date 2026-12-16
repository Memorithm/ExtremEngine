// Photographic development of the linear scene radiance target.
// Histogram metering, adapted exposure, multi-level glow and display encoding.

struct Params {
    exposure: vec4f, // automatic flag, compensation or manual stops, min log2 luminance, max log2 luminance
    shaping: vec4f,  // adaptation blend, glow fraction, saturation, dither flag
    balance: vec4f,  // linear white balance gains, reset flag
    extent: vec4f,   // glow levels, display target already encodes sRGB, reserved, reserved
}

const BINS: u32 = 256u;
const LOG_MIN: f32 = -12.0;
const LOG_SPAN: f32 = 24.0;
// Reflectance assigned to the metered scene average.
const KEY: f32 = 0.18;
// Linear prescale placing the key near the middle of the display curve.
const FILM_SPEED: f32 = 0.8;

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 256>;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var<storage, read_write> state: array<f32, 4>;
@group(0) @binding(4) var glow: texture_2d<f32>;
@group(0) @binding(5) var linear_clamp: sampler;
@group(0) @binding(6) var<storage, read> metered: array<f32, 4>;

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Bin zero collects black and invalid samples; it never takes part in metering.
fn bin_of(y: f32) -> u32 {
    if !(y > exp2(LOG_MIN)) {
        return 0u;
    }
    let t = clamp((log2(y) - LOG_MIN) / LOG_SPAN, 0.0, 1.0);
    return 1u + u32(t * f32(BINS - 2u));
}

fn log_of_bin(i: u32) -> f32 {
    return LOG_MIN + (f32(i) - 0.5) / f32(BINS - 2u) * LOG_SPAN;
}

var<workgroup> local_bins: array<atomic<u32>, 256>;

@compute @workgroup_size(16, 16)
fn histogram(
    @builtin(global_invocation_id) id: vec3u,
    @builtin(local_invocation_index) lane: u32,
) {
    atomicStore(&local_bins[lane], 0u);
    workgroupBarrier();
    let size = textureDimensions(scene);
    if id.x < size.x && id.y < size.y {
        let c = textureLoad(scene, id.xy, 0).rgb;
        atomicAdd(&local_bins[bin_of(luminance(c))], 1u);
    }
    workgroupBarrier();
    let count = atomicLoad(&local_bins[lane]);
    if count > 0u {
        atomicAdd(&bins[lane], count);
    }
}

// Geometric mean of the metered pixels between the 10th and 90th percentiles,
// then exponential adaptation in log2 luminance.
@compute @workgroup_size(1)
fn meter() {
    var total = 0u;
    for (var i = 1u; i < BINS; i++) {
        total += atomicLoad(&bins[i]);
    }
    var target_log = state[0];
    if total > 0u {
        let low = f32(total) * 0.1;
        let high = f32(total) * 0.9;
        var seen = 0.0;
        var weight = 0.0;
        var sum = 0.0;
        for (var i = 1u; i < BINS; i++) {
            let n = f32(atomicLoad(&bins[i]));
            let kept = max(0.0, min(seen + n, high) - max(seen, low));
            sum += kept * log_of_bin(i);
            weight += kept;
            seen += n;
        }
        if weight > 0.0 {
            target_log = sum / weight;
        }
    }
    target_log = clamp(target_log, params.exposure.z, params.exposure.w);
    var adapted = target_log;
    if state[1] > 0.0 && params.balance.w == 0.0 {
        adapted = mix(state[0], target_log, params.shaping.x);
    }
    state[0] = adapted;
    state[1] = 1.0;
}

struct Screen {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_screen(@builtin(vertex_index) i: u32) -> Screen {
    let p = array<vec2f, 3>(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3))[i];
    var out: Screen;
    out.position = vec4f(p, 0, 1);
    out.uv = vec2f(0.5 * p.x + 0.5, 0.5 - 0.5 * p.y);
    return out;
}

fn tap(uv: vec2f, offset: vec2f) -> vec3f {
    let texel = 1.0 / vec2f(textureDimensions(scene));
    return textureSampleLevel(scene, linear_clamp, uv + offset * texel, 0.0).rgb;
}

// Luminance-weighted average keeps single very bright texels from flickering.
fn tame(a: vec3f, b: vec3f, c: vec3f, d: vec3f) -> vec3f {
    let wa = 1.0 / (1.0 + luminance(a));
    let wb = 1.0 / (1.0 + luminance(b));
    let wc = 1.0 / (1.0 + luminance(c));
    let wd = 1.0 / (1.0 + luminance(d));
    return (a * wa + b * wb + c * wc + d * wd) / (wa + wb + wc + wd);
}

fn reduce(uv: vec2f, first: bool) -> vec3f {
    let a = tap(uv, vec2f(-2, -2));
    let b = tap(uv, vec2f(0, -2));
    let c = tap(uv, vec2f(2, -2));
    let d = tap(uv, vec2f(-1, -1));
    let e = tap(uv, vec2f(1, -1));
    let f = tap(uv, vec2f(-2, 0));
    let g = tap(uv, vec2f(0, 0));
    let h = tap(uv, vec2f(2, 0));
    let i = tap(uv, vec2f(-1, 1));
    let j = tap(uv, vec2f(1, 1));
    let k = tap(uv, vec2f(-2, 2));
    let l = tap(uv, vec2f(0, 2));
    let m = tap(uv, vec2f(2, 2));
    if first {
        return tame(d, e, i, j) * 0.5
            + tame(a, b, f, g) * 0.125
            + tame(b, c, g, h) * 0.125
            + tame(f, g, k, l) * 0.125
            + tame(g, h, l, m) * 0.125;
    }
    return (d + e + i + j) * 0.125
        + (a + c + k + m) * 0.03125
        + (b + f + h + l) * 0.0625
        + g * 0.125;
}

@fragment
fn fs_reduce_first(s: Screen) -> @location(0) vec4f {
    return vec4f(reduce(s.uv, true), 1);
}

@fragment
fn fs_reduce(s: Screen) -> @location(0) vec4f {
    return vec4f(reduce(s.uv, false), 1);
}

// Three-by-three tent, added onto the next finer level by fixed-function blending.
@fragment
fn fs_expand(s: Screen) -> @location(0) vec4f {
    var c = tap(s.uv, vec2f(0, 0)) * 4.0;
    c += (tap(s.uv, vec2f(-1, 0)) + tap(s.uv, vec2f(1, 0))
        + tap(s.uv, vec2f(0, -1)) + tap(s.uv, vec2f(0, 1))) * 2.0;
    c += tap(s.uv, vec2f(-1, -1)) + tap(s.uv, vec2f(1, -1))
        + tap(s.uv, vec2f(-1, 1)) + tap(s.uv, vec2f(1, 1));
    return vec4f(c / 16.0, 1);
}

// Rational display curve: linear toe, smooth shoulder, white reached asymptotically.
fn film(x: vec3f) -> vec3f {
    let v = max(x, vec3f(0)) * FILM_SPEED;
    return clamp(v * (2.51 * v + 0.03) / (v * (2.43 * v + 0.59) + 0.14), vec3f(0), vec3f(1));
}

fn encode_srgb(c: vec3f) -> vec3f {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3f(0.0031308));
}

fn decode_srgb(c: vec3f) -> vec3f {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3f(2.4));
    return select(high, low, c <= vec3f(0.04045));
}

fn exposure_scale() -> f32 {
    if params.exposure.x > 0.0 {
        return exp2(params.exposure.y) * KEY / exp2(metered[0]);
    }
    return exp2(params.exposure.y);
}

// Interleaved gradient noise, stable per pixel.
fn grain(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

@fragment
fn fs_develop(s: Screen) -> @location(0) vec4f {
    var c = textureLoad(scene, vec2i(s.position.xy), 0).rgb;
    let levels = max(params.extent.x, 1.0);
    let spread = textureSampleLevel(glow, linear_clamp, s.uv, 0.0).rgb / levels;
    c = mix(c, spread, params.shaping.y);
    c *= exposure_scale() * params.balance.rgb;
    let y = luminance(c);
    c = max(mix(vec3f(y), c, params.shaping.z), vec3f(0));
    var encoded = encode_srgb(film(c));
    if params.shaping.w > 0.0 {
        encoded = clamp(encoded + (grain(s.position.xy) - 0.5) / 255.0, vec3f(0), vec3f(1));
    }
    if params.extent.y > 0.0 {
        return vec4f(decode_srgb(encoded), 1);
    }
    return vec4f(encoded, 1);
}
