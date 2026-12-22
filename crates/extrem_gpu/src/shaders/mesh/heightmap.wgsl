// Heightmap terrain: a shared patch grid displaced in the vertex stage by a
// per-tile height texture, in the main opaque pass and the geometry prepass.
// Appended after the forward source; group 1 bindings start at 16 so they
// never collide with the forward declarations.
// Motion compares the previous view with the current one without the
// sub-pixel jitter of temporal anti-aliasing; rasterization stays jittered.
struct HeightmapMotionCameras {
    previous: mat4x4f,
    current: mat4x4f,
}
@group(0) @binding(1) var<uniform> heightmap_motion_cameras: HeightmapMotionCameras;

struct HeightmapTileUniforms {
    // World X/Z of sample (0, 0), vertex spacing, skirt depth.
    placement: vec4f,
    // Samples per side minus one, apron width, patch cells, reserved.
    grid_layout: vec4u,
}

@group(1) @binding(16) var<uniform> heightmap_tile: HeightmapTileUniforms;
// (size + 1 + 2 * apron)^2 heights; sample (x, z) is texel (x + apron, z + apron).
@group(1) @binding(17) var heightmap_heights: texture_2d<f32>;
// (size + 1)^2 sRGB colours, one per sample.
@group(1) @binding(18) var heightmap_colors: texture_2d<f32>;
// size^2 quads; non-zero removes the quad whose minimum corner is (x, z). Mip level k
// marks aligned 2^k blocks holding an open quad.
@group(1) @binding(19) var heightmap_holes: texture_2d<u32>;

struct HeightmapVertex {
    @builtin(position) clip_position: vec4f,
    @location(0) world_position: vec3f,
    @location(1) world_normal: vec3f,
    @location(2) color: vec3f,
    @location(3) current: vec4f,
    @location(4) previous: vec4f,
    // log2 of the patch stride: the hole mip level of one drawn quad.
    @location(5) @interpolate(flat) level: u32,
}

fn heightmap_height(x: i32, z: i32) -> f32 {
    let apron = i32(heightmap_tile.grid_layout.y);
    let last = i32(heightmap_tile.grid_layout.x) + 2 * apron;
    let texel = clamp(vec2i(x + apron, z + apron), vec2i(0), vec2i(last));
    return textureLoad(heightmap_heights, texel, 0).x;
}

@vertex
fn vs_heightmap(
    // Grid column, grid row, skirt flag (1 for the lowered copy of an edge vertex).
    @location(0) grid: vec4u,
    // Patch minimum sample X/Z inside the tile, stride, reserved.
    @location(1) placement: vec4u,
) -> HeightmapVertex {
    let size = i32(heightmap_tile.grid_layout.x);
    let stride = i32(placement.z);
    let x = min(i32(placement.x) + i32(grid.x) * stride, size);
    let z = min(i32(placement.y) + i32(grid.y) * stride, size);
    let spacing = heightmap_tile.placement.z;
    let center = heightmap_height(x, z);
    // Same central difference as the CPU patch mesher, at the patch stride.
    let dx = heightmap_height(x + stride, z) - heightmap_height(x - stride, z);
    let dz = heightmap_height(x, z + stride) - heightmap_height(x, z - stride);
    let normal = safe_unit(vec3f(-dx, 2.0 * spacing * f32(stride), -dz));
    var y = center;
    if grid.z != 0u {
        y -= heightmap_tile.placement.w;
    }
    let world = vec3f(
        heightmap_tile.placement.x + f32(x) * spacing,
        y,
        heightmap_tile.placement.y + f32(z) * spacing,
    );
    var out: HeightmapVertex;
    out.clip_position = frame.view_projection * vec4f(world, 1.0);
    out.world_position = world;
    out.world_normal = normal;
    out.color = textureLoad(heightmap_colors, vec2i(x, z), 0).rgb;
    out.current = heightmap_motion_cameras.current * vec4f(world, 1.0);
    out.previous = heightmap_motion_cameras.previous * vec4f(world, 1.0);
    out.level = firstTrailingBit(placement.z);
    return out;
}

// Removes whole drawn quads that hold a hole or miss a corner, at the patch stride.
fn heightmap_clip(world: vec3f, level: u32) {
    let size = i32(heightmap_tile.grid_layout.x);
    let local = (world.xz - heightmap_tile.placement.xy) / heightmap_tile.placement.z;
    let quad = clamp(vec2i(floor(local)), vec2i(0), vec2i(size - 1));
    if textureLoad(heightmap_holes, quad >> vec2u(level), i32(level)).x != 0u {
        discard;
    }
}

// Hemispherical fill matching the legacy forward ambient.
fn heightmap_fill(dir: vec3f) -> vec3f {
    return frame.light_color_ambient.w * vec3f(0.7, 0.84, 0.99) * (0.82 + 0.18 * dir.y);
}

@fragment
fn fs_heightmap(input: HeightmapVertex) -> @location(0) vec4f {
    return heightmap_color(input);
}

fn heightmap_color(input: HeightmapVertex) -> vec4f {
    heightmap_clip(input.world_position, input.level);
    let n = safe_unit(input.world_normal);
    let sun = safe_unit(frame.light_direction_intensity.xyz);
    let radiance = frame.light_color_ambient.rgb * frame.light_direction_intensity.w;
    let open = diffuse_occlusion(ambient_visibility(input.clip_position), input.color);
    let rgb = input.color * (heightmap_fill(n) * open + radiance * max(dot(n, sun), 0.0));
    return encode_target(vec4f(rgb, 1.0));
}

// Terrain has no specular term: a zero weight clears what it covers.
@fragment
fn fs_heightmap_reflective(input: HeightmapVertex) -> ReflectiveTargets {
    return ReflectiveTargets(heightmap_color(input), vec4f(0.0), vec4f(0.0));
}

struct HeightmapTargets {
    @location(0) normal: vec4f, // unit world normal, roughness
    @location(1) albedo: vec4f, // linear base colour, metalness
    @location(2) motion: vec2f, // screen UV now minus screen UV before
}

@fragment
fn fs_heightmap_geometry(input: HeightmapVertex) -> HeightmapTargets {
    heightmap_clip(input.world_position, input.level);
    let now = input.current.xy / input.current.w;
    let before = input.previous.xy / max(input.previous.w, 1e-6);
    var output: HeightmapTargets;
    output.normal = vec4f(safe_unit(input.world_normal), 1.0);
    output.albedo = vec4f(clamp(input.color, vec3f(0.0), vec3f(1.0)), 0.0);
    output.motion = (now - before) * vec2f(0.5, -0.5);
    return output;
}
