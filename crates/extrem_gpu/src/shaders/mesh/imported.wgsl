// Imported glTF surfaces: textured metal/roughness materials shaded with the
// layered model of pbr.wgsl, in the main opaque pass and the geometry prepass.
// Appended after the forward source and the material bindings (group 2).
// Motion compares the previous view with the current one without the
// sub-pixel jitter of temporal anti-aliasing; rasterization stays jittered.
struct ImportedMotionCameras {
    previous: mat4x4f,
    current: mat4x4f,
}
@group(0) @binding(1) var<uniform> imported_motion_cameras: ImportedMotionCameras;
@group(0) @binding(8) var imported_lut: texture_2d<f32>;
@group(0) @binding(9) var imported_lut_sampler: sampler;
// Opaque scene behind transparent surfaces, captured after the opaque pass.
@group(1) @binding(30) var imported_background: texture_2d<f32>;
@group(1) @binding(31) var imported_background_sampler: sampler;
@group(1) @binding(32) var<uniform> imported_view: vec4f; // captured, 1/width, 1/height, unused

struct ImportedVertex {
    @builtin(position) clip_position: vec4f,
    @location(0) world_position: vec3f,
    @location(1) world_normal: vec3f,
    @location(2) world_tangent: vec4f,
    @location(3) uv0: vec2f,
    @location(4) uv1: vec2f,
    @location(5) current: vec4f,
    @location(6) previous: vec4f,
    @location(7) color: vec4f,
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
    @location(13) color: vec4f,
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
    out.current = imported_motion_cameras.current * world;
    out.previous = imported_motion_cameras.previous * previous;
    out.color = color;
    return out;
}

struct ImportedShading {
    sample: PbrMaterialSample,
    normal: vec3f,
    clearcoat_normal: vec3f,
    side: vec3f, // interpolated normal, towards the viewer when double-sided
}

fn imported_shading(input: ImportedVertex, front: bool) -> ImportedShading {
    var m = pbr_material_surface(input.uv0, input.uv1);
    // Vertex colour multiplies base colour and coverage (white when the mesh has none).
    m.surface.base_color *= input.color.rgb;
    m.surface.alpha *= input.color.a;
    // Mask coverage; blended materials keep their alpha for the transparent pass.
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
    return ImportedShading(m, pbr_perturb(n, t, m.normal), pbr_perturb(n, t, m.clearcoat_normal), n);
}

// Hemispherical fill matching the legacy forward ambient, used without
// environment lighting: sky blue above, slightly darker below.
fn imported_fill(dir: vec3f) -> vec3f {
    return frame.light_color_ambient.w * vec3f(0.7, 0.84, 0.99) * (0.82 + 0.18 * dir.y);
}

// Ambient terms of a surface. With environment lighting the irradiance comes
// from the convolved harmonics and both specular lobes from the prefiltered
// cube at their own roughness, blended across reflection probes like the main
// pass; `behind` is the light seen through the surface along -view.
fn imported_environment(p: vec3f, side: vec3f, s: PbrSurface, f: PbrFrame, behind: vec3f) -> PbrAmbient {
    let reflected = reflect(-f.view, f.normal);
    let coat = reflect(-f.view, f.clearcoat_normal);
    var env = PbrAmbient(imported_fill(f.normal), imported_fill(reflected), imported_fill(coat), behind);
    if ibl_enabled() {
        env.irradiance = ibl_irradiance(p, f.normal);
        env.specular = ibl_specular(p, reflected, s.roughness);
        env.clearcoat_specular = ibl_specular(p, coat, s.clearcoat_roughness);
    }
    if gi_enabled() {
        let grid = gi_sample(p, side);
        env.irradiance = mix(env.irradiance, gi_irradiance(grid, f.normal), grid.weight);
        env.specular = mix(env.specular, gi_reflected(grid, p, reflected, s.roughness), grid.weight);
        env.clearcoat_specular = mix(
            env.clearcoat_specular,
            gi_reflected(grid, p, coat, s.clearcoat_roughness),
            grid.weight,
        );
    }
    return env;
}

// Sun with its shadows, then local lights with theirs. Local lights see the
// base layer only: neither the clearcoat nor the sheen lobe.
fn imported_direct(p: vec3f, s: PbrSurface, f: PbrFrame) -> vec3f {
    let sun = safe_unit(frame.light_direction_intensity.xyz);
    let lit = visibility(p, dot(f.normal, sun));
    let radiance = frame.light_color_ambient.rgb * (frame.light_direction_intensity.w * lit * media_sun(p));
    let opaque_base = s.base_color * (1.0 - s.transmission * (1.0 - s.metallic));
    return pbr_direct(imported_lut, imported_lut_sampler, s, f, sun, radiance)
        + local_radiance(p, f.normal, f.view, opaque_base, max(s.roughness, 0.045), s.metallic, true);
}

// Light behind an opaque surface without a capture of the scene.
fn imported_behind(p: vec3f, view: vec3f, roughness: f32) -> vec3f {
    if ibl_enabled() {
        return ibl_specular(p, -view, roughness);
    }
    return imported_fill(-view);
}

// Scales the ambient light by the screen-space visibility of the pixel.
fn imported_occluded(input: ImportedVertex, s: PbrSurface, f: PbrFrame, env: PbrAmbient) -> PbrAmbient {
    let open = ambient_visibility(input.clip_position);
    return PbrAmbient(
        env.irradiance * diffuse_occlusion(open, s.base_color),
        env.specular * specular_occlusion(open, dot(f.normal, f.view), s.roughness),
        env.clearcoat_specular * specular_occlusion(open, dot(f.clearcoat_normal, f.view), s.clearcoat_roughness),
        env.transmitted,
    );
}

@fragment
fn fs_imported(input: ImportedVertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return imported_targets(input, front, false).color;
}

// Main pass with screen reflections, see fs_reflective. The coat keeps the
// environment: one lobe per pixel is replaced.
@fragment
fn fs_imported_reflective(input: ImportedVertex, @builtin(front_facing) front: bool) -> ReflectiveTargets {
    return imported_targets(input, front, true);
}

fn imported_targets(input: ImportedVertex, front: bool, reflective: bool) -> ReflectiveTargets {
    let shading = imported_shading(input, front);
    var s = shading.sample.surface;
    let view = safe_unit(frame.camera_position_specular.xyz - input.world_position);
    let f = PbrFrame(shading.normal, shading.clearcoat_normal, view);
    let behind = imported_behind(input.world_position, view, s.roughness) * s.base_color;
    let env = imported_occluded(input, s, f, imported_environment(input.world_position, shading.side, s, f, behind));
    var rgb = pbr_ambient(imported_lut, imported_lut_sampler, s, f, env);
    rgb += imported_direct(input.world_position, s, f);
    var out: ReflectiveTargets;
    out.color = encode_target(vec4f(media_surface(input.world_position, rgb), 1.0));
    if reflective && ibl_enabled() {
        // The ambient response is linear in its inputs: unit specular light
        // alone gives the weight the environment received, dimmed by the
        // clouds and fog in front of the surface.
        s.emissive = vec3f(0.0);
        let unit = PbrAmbient(vec3f(0.0), vec3f(1.0), vec3f(0.0), vec3f(0.0));
        let p = input.world_position;
        let clear = media_surface(p, vec3f(1.0)) - media_surface(p, vec3f(0.0));
        out.surface = vec4f(f.normal, clamp(s.roughness, 0.0, 1.0));
        out.weight = vec4f(pbr_ambient(imported_lut, imported_lut_sampler, s, f, unit) * clear, 1.0);
        out.environment = vec4f(env.specular, 1.0);
    }
    return out;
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

// Inverse of the storage transfer applied by encode_target. Linear and hardware
// sRGB storage round-trip exactly; gamma storage is undone; the display toe of
// tone-mapped frames is not inverted (blending then happens in display space).
fn imported_decode_target(c: vec3f) -> vec3f {
    if frame.options.y == 0.0 {
        return pow(max(c, vec3f(0.0)), vec3f(2.2));
    }
    return c;
}

// Background radiance around `uv`, widened with roughness by a fixed 9-tap disc.
fn imported_background_at(uv: vec2f, roughness: f32) -> vec3f {
    let radius = roughness * roughness * 0.04;
    var sum = textureSampleLevel(imported_background, imported_background_sampler, uv, 0.0).rgb;
    for (var i = 0u; i < 8u; i++) {
        let a = f32(i) * 0.78539816;
        let offset = vec2f(cos(a), sin(a)) * radius * vec2f(imported_view.z / imported_view.y, 1.0);
        sum += textureSampleLevel(imported_background, imported_background_sampler, uv + offset, 0.0).rgb;
    }
    return imported_decode_target(sum / 9.0);
}

fn imported_screen_uv(world: vec3f) -> vec2f {
    let clip = frame.view_projection * vec4f(world, 1.0);
    return clamp(clip.xy / max(clip.w, 1e-6) * vec2f(0.5, -0.5) + 0.5, vec2f(0.0), vec2f(1.0));
}

// Blended and transmissive surfaces, drawn back to front after the opaque pass
// with premultiplied alpha. Transmission refracts the captured opaque scene;
// without a capture it lets the destination through by its transmittance.
@fragment
fn fs_imported_transparent(input: ImportedVertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    // Without depth writes the far side would blend over the near side: single-sided
    // materials keep only front faces here.
    if !front && pbr_material.extra.w == 0.0 {
        discard;
    }
    let shading = imported_shading(input, front);
    let s = shading.sample.surface;
    let view = safe_unit(frame.camera_position_specular.xyz - input.world_position);
    let f = PbrFrame(shading.normal, shading.clearcoat_normal, view);
    let captured = imported_view.x > 0.0;
    // Clouds and fog in front of the surface: light added, transmittance.
    let haze = media_surface(input.world_position, vec3f(0.0));
    let clear = media_surface(input.world_position, vec3f(1.0)) - haze;
    var transmitted = vec3f(0.0);
    if s.transmission > 0.0 && captured {
        // Thin-walled bend: follow the refracted ray a short way into the surface.
        let refracted = refract(-view, shading.normal, 1.0 / max(s.ior, 1.0));
        let bent = input.world_position + (refracted + view) * 0.35;
        transmitted = imported_background_at(imported_screen_uv(bent), s.roughness);
        // The capture was already seen through these media; they are applied
        // once, below, to everything leaving the surface.
        transmitted = max(transmitted - haze, vec3f(0.0)) / max(clear, vec3f(1e-3));
    }
    let env = imported_environment(input.world_position, shading.side, s, f, transmitted);
    var rgb = pbr_ambient(imported_lut, imported_lut_sampler, s, f, env);
    rgb += imported_direct(input.world_position, s, f);
    let blended = pbr_material.extra.y == 2.0;
    let coverage = select(1.0, clamp(s.alpha, 0.0, 1.0), blended);
    var through = 0.0;
    if s.transmission > 0.0 && !captured {
        through = clamp(s.transmission * (1.0 - s.metallic), 0.0, 1.0);
    }
    // The part of the destination kept by a transmissive surface has its haze.
    let seen = rgb * clear + haze * (1.0 - through);
    let encoded = encode_target(vec4f(seen, 1.0)).rgb;
    // Premultiplied: reflected light is added, the destination is kept by 1 - alpha.
    let alpha = coverage * (1.0 - through);
    return vec4f(encoded * coverage, alpha);
}

// Reactivity mask of temporal anti-aliasing: the surface's coverage alone,
// whether or not a capture lets its transmission refract the scene.
@fragment
fn fs_imported_reactive(input: ImportedVertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    if !front && pbr_material.extra.w == 0.0 {
        discard;
    }
    let s = imported_shading(input, front).sample.surface;
    let blended = pbr_material.extra.y == 2.0;
    return vec4f(0.0, 0.0, 0.0, select(1.0, clamp(s.alpha, 0.0, 1.0), blended));
}
