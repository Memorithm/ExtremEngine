// Copies the opaque scene into the background capture, texel for texel.
@group(0) @binding(0) var blit_source: texture_2d<f32>;

@vertex
fn vs_blit(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((v << 1u) & 2u), f32(v & 2u)) * 2.0 - 1.0;
    return vec4f(p, 0.0, 1.0);
}

@fragment
fn fs_blit(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(blit_source, vec2i(position.xy), 0);
}
