struct Pixel {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
}

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) bounds: vec4f,
      @location(1) color: vec4f) -> Pixel {
    let uv = array<vec2f, 6>(vec2f(0,0), vec2f(1,0), vec2f(0,1),
                             vec2f(0,1), vec2f(1,0), vec2f(1,1));
    var p: Pixel;
    p.pos = vec4f(mix(bounds.xy, bounds.zw, uv[i]), 0.0, 1.0);
    p.color = color;
    return p;
}

@fragment
fn fs(input: Pixel) -> @location(0) vec4f {
    return input.color;
}
