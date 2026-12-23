@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return shade_main(input, false);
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
    let color = shade_main(input, true);
    return ReflectiveTargets(color, mirror_surface, mirror_weight, mirror_environment);
}

// Every kind of surface goes through the same three stages: its material, the
// light that reaches it, its response. Shader compilers expand each call in
// place and keep a value per branch, and some drivers reject or crash on what
// that gives here, so the large lighting functions are called once, for all
// kinds. `every_entry_point_stays_within_the_expansion_budget` checks it.
fn shade_main(input: VertexOutput, reflective: bool) -> vec4<f32> {
    // Take derivatives in uniform control flow, ahead of any discard.
    let span=fwidth(input.local)*input.surface.x;
    let p=input.world_position;
    let foliage=(input.surface.w==8.0) & (input.surface.y>0.0);
    let pool=input.surface.w==6.0;
    let dome=input.surface.w==7.0;
    // Vertex-colour surfaces are Lambertian, with an optional highlight.
    let plain=!(dome | pool | (input.surface.y>0.0));
    if (input.surface.w==8.) & (input.color.a>2.8) {discard;}
    if frame.options.w<0.0 {
        if pool | dome { discard; }
        let uv=water_uv(pool_uv(p.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if p.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
    }
    if (frame.options.w>0.0) & (pool | (p.y<=frame.weather.w+0.0001)) {discard;}

    let eye=frame.camera_position_specular.xyz;
    let v=safe_unit(eye-p);
    let sun=safe_unit(frame.light_direction_intensity.xyz);

    // Material.
    var s:SurfacePoint;
    var water:PoolPoint;
    var ray=select(vec3f(0.0),safe_unit(p-eye),dome);
    var mirrors_sky=dome;
    var facing=0.0;
    if pool {
        water=pool_point(input,v);
        ray=water.ray;
        mirrors_sky=pool_mirrors_sky(water);
        facing=select(max(0.0,dot(water.n,normalize(frame.light_direction_intensity.xyz))),0.0,pool_submerged());
    }
    if !(dome | pool | plain) {
        s=surface_point(input,span);
        ray=reflect(-v,s.n);
        mirrors_sky=!foliage & surface_mirrors_sky(input,s);
        let ndl=dot(s.n,sun);
        facing=select(clamp(ndl,0.0,1.0),abs(ndl),foliage);
    }
    s.n=select(s.n,normalize(input.world_normal),plain);
    s.base=select(s.base,input.color.rgb,plain);
    s.rough=select(s.rough,1.0,plain);

    // Light.
    let lit=!(dome | pool);
    let detailed=dome & media_main_camera();
    var sky=vec3f(0.0);
    if mirrors_sky {sky=sky_color(ray,media_uv(p),detailed);}
    var light:SceneLight;
    if !dome {
        let above=media_sun(p);
        light.sun=shadow_visibility(p,facing)*above;
        if lit & !plain {light.bounced=bounce_light(p,s.n)*above;}
    }
    light.open=ambient_visibility(input.clip_position);
    light.flame=fire_light(p,s.n);
    if lit {
        light.local=local_radiance(p,s.n,v,s.base,s.rough,s.metal,!(foliage | plain));
        light.environment=ibl_lookup(p,s.n,ray,s.rough);
        light.grid=gi_light(p,select(safe_unit(input.world_normal),s.n,foliage | plain),s.n,ray);
    }

    // Response.
    var rgb=sky;
    if pool {rgb=pool_color(input,water,v,light.sun,sky);}
    rgb=select(rgb,plain_color(input,s,light),plain);
    rgb=select(rgb,leaf_color(s,v,light),foliage);
    if lit & !(plain | foliage) {rgb=surface_color(input,s,v,light,sky);}

    // Air between the surface and the eye. It dims what screen reflections
    // replace too: its transmittance is what separates white from black.
    let weighed=reflective & (max(mirror_weight.r,max(mirror_weight.g,mirror_weight.b))>0.0);
    let gas=!plain & (frame.options.w>=0.0);
    // The pool bed is seen through the water alone. The physical sky already
    // holds its fog, except at full detail.
    let hazy=select(plain | gas,!physical_sky_enabled() | detailed,dome);
    let base=select(max(rgb,vec3f(0)),rgb,plain | dome);
    var shown=vec3f(0.0);
    var white=vec3f(0.0);
    var black=vec3f(0.0);
    for(var i=0;i<select(1,3,weighed);i++) {
        var c=select(base,vec3f(f32(2-i)),i>0);
        // Smoke and flames stand in front of the sky's haze, and behind the
        // haze of nearer surfaces.
        for(var step=0;step<2;step++) {
            if (step==0)!=dome {
                if gas {c=through_gas(p,vec4f(max(c,vec3f(0)),1.0)).rgb;}
            } else if hazy {
                if !(plain | dome) {c=physical_aerial(p,c);}
                c=media_layer(p,c,dome);
            }
        }
        shown=select(shown,c,i==0);
        white=black;
        black=c;
    }
    if weighed {
        mirror_weight=vec4f(mirror_weight.rgb*clamp(white-black,vec3f(0.0),vec3f(1.0)),mirror_weight.a);
    }
    // Vertex-colour surfaces skip the display curve and keep their opacity.
    let flat_color=vec4f(clamp(shown,vec3f(0.0),vec3f(1.0)),input.color.a);
    return select(encode_target(vec4f(shown,1.0)),flat_color,plain & (frame.options.y!=2.0));
}

fn plain_color(input: VertexOutput, s: SurfacePoint, light: SceneLight) -> vec3f {
    let normal = s.n;
    let direction_to_light = normalize(frame.light_direction_intensity.xyz);
    let diffuse = max(dot(normal, direction_to_light), 0.0) * frame.light_direction_intensity.w;
    let specular_intensity = frame.camera_position_specular.w;
    let view_direction = normalize(frame.camera_position_specular.xyz - input.world_position);
    let half_vector = normalize(direction_to_light + view_direction);
    let highlight = pow(max(dot(normal, half_vector), 0.0), input.surface.x) * specular_intensity;
    let specular = select(0.0, highlight,
        (specular_intensity > 0.0) & (input.surface.x > 0.0) & (diffuse > 0.0));
    var ambient = select(vec3<f32>(frame.light_color_ambient.w), light.environment.toward, ibl_enabled());
    ambient = select(ambient, mix(ambient, light.grid.toward, light.grid.weight), gi_enabled());
    ambient *= diffuse_occlusion(light.open, input.color.rgb);
    // Clouds and fog above the surface dim the sun, not the sky.
    let illumination = ambient
        + frame.light_color_ambient.xyz * diffuse * light.sun
        + frame.light_color_ambient.xyz * specular * light.sun;
    return input.color.rgb * illumination + light.local;
}
