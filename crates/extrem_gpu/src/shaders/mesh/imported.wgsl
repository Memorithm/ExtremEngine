// Imported glTF surfaces: textured metal/roughness materials shaded with the
// layered model of pbr.wgsl, in the main opaque pass and the geometry prepass.
// Appended after the forward source and the material bindings (group 2).
@group(0) @binding(1) var<uniform> imported_previous_view_projection: mat4x4f;
@group(0) @binding(8) var imported_lut: texture_2d<f32>;
@group(0) @binding(9) var imported_lut_sampler: sampler;

struct ImportedVertex {
    @builtin(position) clip_position: vec4f,
    @location(0) world_position: vec3f,
    @location(1) world_normal: vec3f,
    @location(2) world_tangent: vec4f,
    @location(3) uv0: vec2f,
    @location(4) uv1: vec2f,
    @location(5) current: vec4f,
    @location(6) previous: vec4f,
}

@vertex
fn vs_imported(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv0: vec2f,
    @location(3) uv1: vec2f,
    @location(4) tangent: vec4f,
    @location(5) model_0: vec4f,
    @location(6) model_1: vec4f,
    @location(7) model_2: vec4f,
    @location(8) model_3: vec4f,
    @location(9) previous_0: vec4f,
    @location(10) previous_1: vec4f,
    @location(11) previous_2: vec4f,
    @location(12) previous_3: vec4f,
) -> ImportedVertex {
    let model = mat4x4f(model_0, model_1, model_2, model_3);
    let c0 = model_0.xyz;
    let c1 = model_1.xyz;
    let c2 = model_2.xyz;
    let orientation = select(-1.0, 1.0, dot(c0, cross(c1, c2)) >= 0.0);
    let normal_matrix = mat3x3f(cross(c1, c2), cross(c2, c0), cross(c0, c1)) * orientation;
    let world = model * vec4f(position, 1.0);
    let previous = mat4x4f(previous_0, previous_1, previous_2, previous_3) * vec4f(position, 1.0);
    var out: ImportedVertex;
    out.clip_position = frame.view_projection * world;
    out.world_position = world.xyz;
    out.world_normal = normal_matrix * normal;
    // A mirrored model flips the bitangent along with the winding.
    out.world_tangent = vec4f(mat3x3f(c0, c1, c2) * tangent.xyz, tangent.w * orientation);
    out.uv0 = uv0;
    out.uv1 = uv1;
    out.current = out.clip_position;
    out.previous = imported_previous_view_projection * previous;
    return out;
}

struct ImportedShading {
    sample: PbrMaterialSample,
    normal: vec3f,
    clearcoat_normal: vec3f,
}

fn imported_shading(input: ImportedVertex, front: bool) -> ImportedShading {
    let m = pbr_material_surface(input.uv0, input.uv1);
    // Mask coverage; blended materials are drawn opaque until a transparent pass exists.
    if pbr_material.extra.y == 1.0 && m.surface.alpha < pbr_material.extra.z {
        discard;
    }
    var n = safe_unit(input.world_normal);
    var t = input.world_tangent;
    if !front && pbr_material.extra.w > 0.0 {
        n = -n;
        t = vec4f(t.xyz, -t.w);
    }
    if dot(t.xyz, t.xyz) < 1e-12 {
        t = vec4f(select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(n.x) > 0.9), 1.0);
    }
    return ImportedShading(m, pbr_perturb(n, t, m.normal), pbr_perturb(n, t, m.clearcoat_normal));
}

// Hemispherical fill matching the legacy forward ambient, used until
// environment probes exist: sky blue above, slightly darker below.
fn imported_fill(dir: vec3f) -> vec3f {
    return frame.light_color_ambient.w * vec3f(0.7, 0.84, 0.99) * (0.82 + 0.18 * dir.y);
}

@fragment
fn fs_imported(input: ImportedVertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let shading = imported_shading(input, front);
    let s = shading.sample.surface;
    let view = safe_unit(frame.camera_position_specular.xyz - input.world_position);
    let f = PbrFrame(shading.normal, shading.clearcoat_normal, view);
    let env = PbrAmbient(
        imported_fill(shading.normal),
        imported_fill(reflect(-view, shading.normal)),
        imported_fill(reflect(-view, shading.clearcoat_normal)),
        imported_fill(-view) * s.base_color,
    );
    let sun = safe_unit(frame.light_direction_intensity.xyz);
    let radiance = frame.light_color_ambient.rgb * frame.light_direction_intensity.w;
    var rgb = pbr_ambient(imported_lut, imported_lut_sampler, s, f, env);
    rgb += pbr_direct(imported_lut, imported_lut_sampler, s, f, sun, radiance);
    return encode_target(vec4f(rgb, 1.0));
}

struct ImportedTargets {
    @location(0) normal: vec4f, // unit world shading normal, roughness
    @location(1) albedo: vec4f, // linear base colour, metalness
    @location(2) motion: vec2f, // screen UV now minus screen UV before
}

@fragment
fn fs_imported_geometry(input: ImportedVertex, @builtin(front_facing) front: bool) -> ImportedTargets {
    let shading = imported_shading(input, front);
    let s = shading.sample.surface;
    let now = input.current.xy / input.current.w;
    let before = input.previous.xy / max(input.previous.w, 1e-6);
    var output: ImportedTargets;
    output.normal = vec4f(shading.normal, clamp(s.roughness, 0.0, 1.0));
    output.albedo = vec4f(clamp(s.base_color, vec3f(0.0), vec3f(1.0)), clamp(s.metallic, 0.0, 1.0));
    output.motion = (now - before) * vec2f(0.5, -0.5);
    return output;
}
