
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return shade_main(input);
}

struct ReflectiveTargets {
    @location(0) color: vec4f,
    @location(1) surface: vec4f, // unit shading normal, roughness
    @location(2) weight: vec4f, // environment specular weight
    @location(3) environment: vec4f, // specular radiance it was applied to
}

// Main camera with screen reflections: the same colour, plus what the
// reflection pass needs to replace the environment's specular term.
@fragment
fn fs_reflective(input: VertexOutput) -> ReflectiveTargets {
    let color = shade_main(input);
    var weight = mirror_weight;
    if max(weight.r, max(weight.g, weight.b)) > 0.0 {
        // Air between the surface and the eye dims the replaced light too.
        let p = input.world_position;
        var lit = vec3f(0.0);
        var dark = vec3f(0.0);
        for (var i = 0; i < 2; i++) {
            lit = dark;
            dark = aerial_layer(p, through_gas(p, vec4f(vec3f(f32(1 - i)), 1.0))).rgb;
        }
        weight = vec4f(weight.rgb * clamp(lit - dark, vec3f(0.0), vec3f(1.0)), weight.a);
    }
    return ReflectiveTargets(color, mirror_surface, weight, mirror_environment);
}

fn shade_main(input: VertexOutput) -> vec4<f32> {
    // Take derivatives in uniform control flow, ahead of any discard.
    let span=fwidth(input.local)*input.surface.x;
    if input.surface.w==8. && input.color.a>2.8 {discard;}
    if frame.options.w<0.0 {
        if input.surface.w==6.0 || input.surface.w==7.0 { discard; }
        let uv=water_uv(pool_uv(input.world_position.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if input.world_position.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
    }
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<=frame.weather.w+0.0001){discard;}
    let dome=input.surface.w==7.0;
    if dome || input.surface.w==6.0 || input.surface.y>0.0 {
        // Every call is expanded in place by the shader compiler: keep a single
        // call to each of these large functions, or the pipeline outgrows what
        // some drivers accept (`forward_calls_stay_few` in `mesh_shader`).
        var layer:vec4f;
        if dome {
            let ray=safe_unit(input.world_position-frame.camera_position_specular.xyz);
            layer=output_rgb(media_dome(input.world_position,ray));
        } else if input.surface.w==6.0 {
            layer=shade_pool(input);
        } else {
            layer=shade_surface(input,span);
        }
        // The pool bed is seen through the water alone.
        if frame.options.w>=0.0 {
            layer=through_gas(input.world_position,layer);
            if !dome {layer=aerial_layer(input.world_position,layer);}
        }
        return encode_target(layer);
    }
    let normal = normalize(input.world_normal);
    let direction_to_light = normalize(frame.light_direction_intensity.xyz);
    let diffuse = max(dot(normal, direction_to_light), 0.0) * frame.light_direction_intensity.w;
    var specular = 0.0;
    let specular_intensity = frame.camera_position_specular.w;
    if (specular_intensity > 0.0 && input.surface.x > 0.0 && diffuse > 0.0) {
        let view_direction = normalize(frame.camera_position_specular.xyz - input.world_position);
        let half_vector = normalize(direction_to_light + view_direction);
        specular = pow(max(dot(normal, half_vector), 0.0), input.surface.x) * specular_intensity;
    }
    var ambient = vec3<f32>(frame.light_color_ambient.w);
    if ibl_enabled() {
        ambient = ibl_irradiance(input.world_position, normal);
    }
    if gi_enabled() {
        let grid = gi_sample(input.world_position, normal);
        ambient = mix(ambient, gi_irradiance(grid, normal), grid.weight);
    }
    ambient *= diffuse_occlusion(ambient_visibility(input.clip_position), input.color.rgb);
    // Clouds and fog above the surface dim the sun, not the sky.
    let sunlight = media_sun(input.world_position);
    let illumination = ambient
        + frame.light_color_ambient.xyz * diffuse * sunlight
        + frame.light_color_ambient.xyz * specular * sunlight;
    // Vertex-colour surfaces receive local lights as Lambertian reflectors.
    let eye = normalize(frame.camera_position_specular.xyz - input.world_position);
    let shaded = input.color.rgb * illumination
        + local_radiance(input.world_position, normal, eye, input.color.rgb, 1.0, 0.0, false);
    let lit = media_surface(input.world_position, shaded);
    if frame.options.y == 2.0 {
        return encode_target(vec4<f32>(lit, 1.0));
    }
    return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), input.color.a);
}
