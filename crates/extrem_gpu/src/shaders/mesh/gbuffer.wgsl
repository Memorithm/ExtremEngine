
// Geometry prepass. Positions follow vs_main exactly, including water
// displacement and foliage wind. Motion covers rigid model and camera
// changes, meshes deformed on the CPU and those deformations: the previous
// position uses the previous vertices and model, the previous water heights
// and the wind at the previous time.
// Motion compares the previous view with the current one without the
// sub-pixel jitter of temporal anti-aliasing; rasterization stays jittered.
struct MotionCameras {
    previous: mat4x4f,
    current: mat4x4f,
    // Previous frame's weather seconds and wind speed.
    past: vec4f,
}
@group(1) @binding(4) var previous_water_map: texture_2d<f32>;
@group(0) @binding(1) var<uniform> motion_cameras: MotionCameras;

struct GeometryVertex {
    @builtin(position) clip_position: vec4f,
    @location(0) base: vec4f, // linear base colour, burn rank
    @location(1) world_normal: vec3f,
    @location(2) @interpolate(flat) surface: vec4f,
    @location(3) current: vec4f,
    @location(4) previous: vec4f,
}

struct GeometryTargets {
    @location(0) normal: vec4f, // unit world normal, roughness
    @location(1) albedo: vec4f, // linear base colour, metalness
    @location(2) motion: vec2f, // screen UV now minus screen UV before
}

@vertex
fn vs_geometry(
    @location(0) position: vec3f,
    @location(1) color: vec3f,
    @location(2) normal: vec3f,
    @location(3) model_0: vec4f,
    @location(4) model_1: vec4f,
    @location(5) model_2: vec4f,
    @location(6) model_3: vec4f,
    @location(7) tint: vec4f,
    @location(8) material: vec4f,
    @location(9) previous_0: vec4f,
    @location(10) previous_1: vec4f,
    @location(11) previous_2: vec4f,
    @location(12) previous_3: vec4f,
    @location(13) previous_position: vec3f,
) -> GeometryVertex {
    let model = mat4x4f(model_0, model_1, model_2, model_3);
    let c0 = model_0.xyz;
    let c1 = model_1.xyz;
    let c2 = model_2.xyz;
    let orientation = select(-1.0, 1.0, dot(c0, cross(c1, c2)) >= 0.0);
    let normal_matrix = mat3x3f(cross(c1, c2), cross(c2, c0), cross(c0, c1)) * orientation;
    let rest = model * vec4f(position, 1.0);
    var world_position = rest;
    let previous_model = mat4x4f(previous_0, previous_1, previous_2, previous_3);
    var previous_world = previous_model * vec4f(previous_position, 1.0);
    if material.w==6.0 {
        let uv=water_uv(position.xz+0.5);
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        world_position.y+=(height*255.0-128.0)/1200.0;
        let before=textureSampleLevel(previous_water_map,albedo_sampler,uv,0.0).x;
        previous_world.y+=(before*255.0-128.0)/1200.0;
    }
    if material.w==8.0 {
        world_position+=vec4f(wind_at(world_position.xyz,position.y,length(c1)),0);
        let pc1=length(previous_1.xyz);
        previous_world+=vec4f(wind_sample(previous_world.xyz,position.y,pc1,motion_cameras.past.x,motion_cameras.past.y),0);
    }
    var output: GeometryVertex;
    output.clip_position = frame.view_projection * world_position;
    output.current = motion_cameras.current * world_position;
    output.previous = motion_cameras.previous * previous_world;
    output.base = vec4f(color * tint.rgb, 0.0);
    if material.w==8. {output.base.a=consumed(model_3.xyz,position,color);}
    output.world_normal = normal_matrix * normal;
    output.surface = material;
    return output;
}

@fragment
fn fs_geometry(input: GeometryVertex) -> GeometryTargets {
    // The same burn threshold as the forward pass removes consumed foliage.
    if input.surface.w==8. && input.base.a>2.8 {discard;}
    // Materials pack repeat, roughness, metalness; legacy draws pack shininess.
    var roughness = 1.0;
    var metalness = 0.0;
    if input.surface.y>0.0 {
        roughness = input.surface.y;
        metalness = input.surface.z;
    } else if input.surface.x>0.0 {
        roughness = sqrt(2.0/(input.surface.x+2.0));
    }
    let now = input.current.xy/input.current.w;
    let before = input.previous.xy/max(input.previous.w,1e-6);
    var output: GeometryTargets;
    output.normal = vec4f(safe_unit(input.world_normal), roughness);
    output.albedo = vec4f(clamp(input.base.rgb, vec3f(0.0), vec3f(1.0)), metalness);
    output.motion = (now-before)*vec2f(0.5,-0.5);
    return output;
}
