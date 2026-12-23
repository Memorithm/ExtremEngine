
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Take derivatives in uniform control flow, ahead of any discard.
    let span=fwidth(input.local)*input.surface.x;
    if input.surface.w==8. && input.color.a>2.8 {discard;}
    if frame.options.w<0.0 {
        if input.surface.w==6.0 || input.surface.w==7.0 { discard; }
        let uv=water_uv(pool_uv(input.world_position.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if input.world_position.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
        if input.surface.y>0.0 {return encode_target(shade_surface(input,span));}
    }
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<=frame.weather.w+0.0001){discard;}
    if input.surface.w==7.0 {
        let ray=safe_unit(input.world_position-frame.camera_position_specular.xyz);
        return encode_target(through_gas(input.world_position,output_rgb(media_dome(input.world_position,ray))));
    }
    if input.surface.w==6.0 {return encode_target(aerial_layer(input.world_position,through_gas(input.world_position,shade_pool(input))));}
    if input.surface.y>0.0 {return encode_target(aerial_layer(input.world_position,through_gas(input.world_position,shade_surface(input,span))));}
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
