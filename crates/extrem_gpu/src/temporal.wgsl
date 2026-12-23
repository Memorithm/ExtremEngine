// Temporal reconstruction of jittered linear radiance.
//
// The resolve runs once per output pixel. It takes the jittered sample of
// the current frame (possibly rendered at a lower resolution) nearest to the
// pixel centre, trusts it according to its distance, measures the colour
// statistics of the 3 x 3 samples around it, reprojects the accumulated history along the motion of the closest
// surface, clips that history to the statistics of the current
// neighbourhood and blends. Work happens on radiance compressed by
// c / (1 + max(c)), a reversible map that keeps isolated bright samples
// from dominating the average; the stored history is linear radiance.

struct Resolve {
    output_size: vec2f,
    render_size: vec2f,
    // Sample offset of the current frame, in render pixels, Y down.
    jitter: vec2f,
    // Fraction of the current frame mixed into history at full confidence.
    feedback: f32,
    // Half extent of the clipping box in standard deviations.
    clip_extent: f32,
    // 1 when the history texture holds an earlier frame.
    history_valid: f32,
    sharpness: f32,
    reserved: vec2f,
}

@group(0) @binding(0) var current: texture_2d<f32>;
@group(0) @binding(1) var history: texture_2d<f32>;
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var depth: texture_depth_2d;
@group(0) @binding(4) var linear_clamp: sampler;
@group(0) @binding(5) var<uniform> params: Resolve;
// Alpha: coverage of surfaces without motion of their own (particles, arcs,
// transparent surfaces). Where it is high the current sample is trusted.
@group(0) @binding(6) var reactive: texture_2d<f32>;

struct Screen {
    @builtin(position) position: vec4f,
}

@vertex
fn vs_screen(@builtin(vertex_index) index: u32) -> Screen {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Screen;
    out.position = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    return out;
}

fn finite(c: vec3f) -> vec3f {
    // Negative values, NaN and infinities become zero, as in the scene pass.
    let ok = c >= vec3f(0.0) & c <= vec3f(65504.0);
    return select(vec3f(0.0), c, ok);
}

fn compress(c: vec3f) -> vec3f {
    return c / (1.0 + max(c.r, max(c.g, c.b)));
}

fn expand(c: vec3f) -> vec3f {
    return c / max(1.0 - max(c.r, max(c.g, c.b)), 1.0 / 65505.0);
}

fn to_ycocg(c: vec3f) -> vec3f {
    return vec3f(
        0.25 * c.r + 0.5 * c.g + 0.25 * c.b,
        0.5 * c.r - 0.5 * c.b,
        -0.25 * c.r + 0.5 * c.g - 0.25 * c.b,
    );
}

fn from_ycocg(c: vec3f) -> vec3f {
    return vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// Moves `sample` towards `centre` until it lies in the box centre +- extent.
fn clip_to_box(sample: vec3f, centre: vec3f, extent: vec3f) -> vec3f {
    let offset = sample - centre;
    let units = abs(offset / max(extent, vec3f(1e-6)));
    let largest = max(units.x, max(units.y, units.z));
    if largest > 1.0 {
        return centre + offset / largest;
    }
    return sample;
}

// Five-tap bicubic (Catmull-Rom) history fetch from bilinear samples.
fn sample_history(uv: vec2f) -> vec3f {
    let size = params.output_size;
    let position = uv * size;
    let centre = floor(position - 0.5) + 0.5;
    let f = position - centre;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = -0.5 * f3 + f2 - 0.5 * f;
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w2 = -1.5 * f3 + 2.0 * f2 + 0.5 * f;
    let w3 = 0.5 * f3 - 0.5 * f2;
    let w12 = w1 + w2;
    let tc0 = (centre - 1.0) / size;
    let tc3 = (centre + 2.0) / size;
    let tc12 = (centre + w2 / w12) / size;
    var sum = textureSampleLevel(history, linear_clamp, vec2f(tc12.x, tc0.y), 0.0).rgb * (w12.x * w0.y);
    sum += textureSampleLevel(history, linear_clamp, vec2f(tc0.x, tc12.y), 0.0).rgb * (w0.x * w12.y);
    sum += textureSampleLevel(history, linear_clamp, vec2f(tc12.x, tc12.y), 0.0).rgb * (w12.x * w12.y);
    sum += textureSampleLevel(history, linear_clamp, vec2f(tc3.x, tc12.y), 0.0).rgb * (w3.x * w12.y);
    sum += textureSampleLevel(history, linear_clamp, vec2f(tc12.x, tc3.y), 0.0).rgb * (w12.x * w3.y);
    let weight = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    // The negative lobes can undershoot near strong edges.
    return finite(sum / weight);
}

@fragment
fn fs_resolve(input: Screen) -> @location(0) vec4f {
    let uv = input.position.xy / params.output_size;
    let ratio = params.output_size / params.render_size;
    // Sample k of the current frame lies at k + 0.5 + jitter render pixels.
    let q = uv * params.render_size;
    let nearest = vec2i(floor(q - params.jitter));
    let last = vec2i(params.render_size) - 1;
    var now = vec3f(0.0);
    var confidence = 0.0;
    var m1 = vec3f(0.0);
    var m2 = vec3f(0.0);
    var closest = 2.0;
    var closest_texel = clamp(nearest, vec2i(0), last);
    var reactivity = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let texel = clamp(nearest + vec2i(dx, dy), vec2i(0), last);
            let c = compress(finite(textureLoad(current, texel, 0).rgb));
            if dx == 0 && dy == 0 {
                // The nearest sample is the new estimate; its distance to the
                // pixel centre, in output pixels, sets how much it is trusted.
                let d = (vec2f(texel) + 0.5 + params.jitter - q) * ratio;
                now = c;
                confidence = exp(-2.29 * dot(d, d));
            }
            let y = to_ycocg(c);
            m1 += y;
            m2 += y * y;
            reactivity = max(reactivity, textureLoad(reactive, texel, 0).a);
            let z = textureLoad(depth, texel, 0);
            if z < closest {
                closest = z;
                closest_texel = texel;
            }
        }
    }
    if params.history_valid == 0.0 {
        return vec4f(expand(now), 1.0);
    }
    let velocity = textureLoad(motion, closest_texel, 0).xy;
    let previous_uv = uv - velocity;
    if any(previous_uv < vec2f(0.0)) || any(previous_uv > vec2f(1.0)) {
        return vec4f(expand(now), 1.0);
    }
    let mean = m1 / 9.0;
    let deviation = sqrt(max(m2 / 9.0 - mean * mean, vec3f(0.0)));
    let past = to_ycocg(compress(sample_history(previous_uv)));
    let kept = from_ycocg(clip_to_box(past, mean, deviation * params.clip_extent));
    // A distant nearest sample says little about this pixel's centre.
    // Each reprojection resamples the history and softens it a little; a
    // moving pixel therefore leans more on its fresh sample.
    let speed = min(length(velocity * params.output_size), 2.0);
    let steady = clamp(params.feedback * max(confidence, 0.25) * (1.0 + speed), 0.0, 1.0);
    let alpha = mix(steady, 1.0, reactivity);
    let blended = mix(clamp(kept, vec3f(0.0), vec3f(0.99998)), now, alpha);
    return vec4f(expand(blended), 1.0);
}

// Contrast-adaptive sharpening of the resolved image, which feeds the
// lens but never the history. Weights shrink where the local range is
// already wide, so edges do not ring and flat areas stay untouched.
@fragment
fn fs_sharpen(input: Screen) -> @location(0) vec4f {
    let p = vec2i(input.position.xy);
    let centre = finite(textureLoad(history, p, 0).rgb);
    if params.sharpness == 0.0 {
        return vec4f(centre, 1.0);
    }
    let last = vec2i(params.output_size) - 1;
    let c = compress(centre);
    let n = compress(finite(textureLoad(history, clamp(p + vec2i(0, -1), vec2i(0), last), 0).rgb));
    let s = compress(finite(textureLoad(history, clamp(p + vec2i(0, 1), vec2i(0), last), 0).rgb));
    let w = compress(finite(textureLoad(history, clamp(p + vec2i(-1, 0), vec2i(0), last), 0).rgb));
    let e = compress(finite(textureLoad(history, clamp(p + vec2i(1, 0), vec2i(0), last), 0).rgb));
    let low = min(c, min(min(n, s), min(w, e)));
    let high = max(c, max(max(n, s), max(w, e)));
    // Compressed values lie in [0, 1): room to 0 and to 1 bounds the gain.
    let room = min(low, vec3f(1.0) - high) / max(high, vec3f(1e-5));
    let amplitude = sqrt(clamp(room, vec3f(0.0), vec3f(1.0)));
    let lobe = -amplitude * mix(0.125, 0.2, params.sharpness);
    let sharpened = (c + lobe * (n + s + w + e)) / (1.0 + 4.0 * lobe);
    return vec4f(expand(clamp(sharpened, vec3f(0.0), vec3f(0.99998))), 1.0);
}
