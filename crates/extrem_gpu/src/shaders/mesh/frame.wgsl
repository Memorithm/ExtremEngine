// Opaque vertex-color material with one directional Blinn-Phong light.
// Specular intensity 0 or shininess 0 reproduces the prior Lambert path.
struct Mark {
    origin:vec4f, // centre + radius
    response:vec4f, // intensity, type, reserved
}
struct FrameUniforms {
    view_projection: mat4x4<f32>,
    light_direction_intensity: vec4<f32>,
    light_color_ambient: vec4<f32>,
    camera_position_specular: vec4<f32>,
    options:vec4f,
    sun:mat4x4f,
    weather:vec4f,
    flame:vec4f,
    viewport:vec4f,
    volume:vec4f, // plume enabled, turbidity, foam enabled, bed available
    pool:vec4f, // centre XZ, reciprocal extents
    landscape:vec4f, // diffuse bounce, wind, detail map, pool present
    film_grid:vec4f, // world XZ corner, inverse cell size, enabled
    solar:vec4f, // unit solar direction, enabled
    air:vec4f, // fog, shafts, storm, lightning pulse
    vortex:vec4f, // centre XZ, enabled, prevailing Z
    season:vec4f, // season, soil moisture, snow, drought
    lunar:vec4f, // direction, phase index
    optics:vec4f, // celestial glints, stars, reserved
    history:vec4u,
    marks:array<Mark,88>,
    column:array<vec4f,16>,
    strike:vec4f,event:vec4f,potential:array<vec4u,64>,
    scar:vec4u,bark_cells:array<vec4u,2>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(2) @binding(0) var mirror_map:texture_2d<f32>;
@group(2) @binding(1) var edge_sampler:sampler;
@group(2) @binding(2) var plume:texture_3d<f32>;
@group(2) @binding(4) var reactor:texture_3d<f32>;
// 128² RGBA8 rain film, one packed texel per word (red in the low byte).
// A storage buffer keeps the main pass within 16 sampled textures per stage.
// Unorm decoding by a reciprocal product, as the software rasteriser does it.
@group(2) @binding(3) var<storage,read> rain_film:array<u32>;
const RAIN_FILM_SIZE=vec2i(128);
fn rain_texel(cell:vec2i)->vec4f {
    let w=rain_film[u32(cell.y*RAIN_FILM_SIZE.x+cell.x)];
    return vec4f(f32(w&255u),f32((w>>8u)&255u),f32((w>>16u)&255u),f32(w>>24u))*(1.0/255.0);
}
@group(3) @binding(0) var bed_color:texture_2d<f32>;
@group(3) @binding(1) var bed_depth:texture_depth_2d;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) surface: vec4f,
    @location(4) local: vec3f,
    @location(5) local_normal: vec3f,
    @location(6) basis_x:vec3f,
    @location(7) basis_y:vec3f,
    @location(8) basis_z:vec3f,
};

@group(1) @binding(3) var water_map:texture_2d<f32>;
