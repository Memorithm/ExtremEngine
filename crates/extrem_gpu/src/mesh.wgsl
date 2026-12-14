// Opaque vertex-color material with one directional Blinn-Phong light.
// Specular intensity 0 or shininess 0 reproduces the prior Lambert path.
struct FrameUniforms {
    view_projection: mat4x4<f32>,
    light_direction_intensity: vec4<f32>,
    light_color_ambient: vec4<f32>,
    camera_position_specular: vec4<f32>,
    options:vec4f,
    sun:mat4x4f,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) surface: vec4f,
    @location(4) local: vec3f,
    @location(5) local_normal: vec3f,
};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) material: vec4<f32>,
) -> VertexOutput {
    let model = mat4x4<f32>(model_0, model_1, model_2, model_3);
    let c0 = model_0.xyz;
    let c1 = model_1.xyz;
    let c2 = model_2.xyz;
    let cof0 = cross(c1, c2);
    let cof1 = cross(c2, c0);
    let cof2 = cross(c0, c1);
    let orientation = select(-1.0, 1.0, dot(c0, cof0) >= 0.0);
    let normal_matrix = mat3x3<f32>(
        cof0 * orientation,
        cof1 * orientation,
        cof2 * orientation,
    );
    let world_position = model * vec4<f32>(position, 1.0);
    var output: VertexOutput;
    output.clip_position = frame.view_projection * world_position;
    output.color = vec4<f32>(color, 1.0) * tint;
    output.world_normal = normal_matrix * normal;
    output.world_position = world_position.xyz;
    output.surface = material;
    output.local = position * vec3f(length(c0),length(c1),length(c2));
    output.local_normal = normal;
    return output;
}

@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var albedo_map: texture_2d<f32>;
@group(1) @binding(2) var albedo_sampler: sampler;

@vertex
fn vs_sun(@location(0) position: vec3f,
          @location(3) a: vec4f, @location(4) b: vec4f,
          @location(5) c: vec4f, @location(6) d: vec4f,
          @location(8) surface: vec4f) -> @builtin(position) vec4f {
    if surface.y == 0.0 { return vec4f(0,0,2,1); }
    return frame.sun * mat4x4f(a,b,c,d) * vec4f(position,1);
}

fn visibility(point: vec3f, nl: f32) -> f32 {
    if frame.options.x == 0.0 || nl <= 0.0 { return 1.0; }
    let pos = frame.sun * vec4f(point,1);
    let uv = pos.xy * vec2f(0.5,-0.5) + vec2f(0.5);
    let extent = vec2i(textureDimensions(shadow_map));
    let texel = vec2i(uv * vec2f(extent));
    let bias = 0.00022 + 0.00075 * (1.0 - nl);
    var total = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(texel + vec2i(x,y), vec2i(0), extent - vec2i(1));
            let depth = textureLoad(shadow_map, at, 0);
            total += select(0.0,1.0,pos.z <= depth + bias);
        }
    }
    return total / 9.0;
}

fn noise2(p:vec2f) -> f32 {
    let a = fract(vec3f(p.xyx) * vec3f(0.1031,0.1030,0.0973));
    let b = a + vec3f(dot(a,a.yzx + vec3f(33.33)));
    return fract((b.x+b.y)*b.z);
}

// Pattern coordinates stay attached to the object when it moves or turns.
fn pattern(uv:vec2f, mode:f32) -> vec3f {
    if mode < 0.5 { return vec3f(1.0); }
    if mode < 1.5 {
        let q = uv * vec2f(4.0,1.0);
        let plank = floor(q.x);
        let phase = q.x * 17.0 + 1.6 * sin(q.y*3.0+plank) + sin(q.y*6.0);
        let grain = 0.78 + 0.11*sin(phase) + 0.09*sin(phase*1.95);
        return vec3f(grain*(0.78+0.3*noise2(vec2f(plank,2.0)))*mix(0.44,1.0,smoothstep(0.0,0.043,fract(q.x))));
    }
    if mode < 2.5 {
        let dist = abs(fract(uv)-vec2f(0.5));
        let grout = smoothstep(0.473,0.5,max(dist.x,dist.y));
        return vec3f(mix(0.85+0.14*noise2(floor(uv)),0.34,grout));
    }
    if mode < 3.5 {
        return vec3f(0.72+0.2*noise2(floor(uv*22.0))+0.08*noise2(floor(uv*4.0)));
    }
    if mode < 4.5 {
        let wave = sin(uv.x*10.0+sin(uv.y*8.0))+cos(uv.y*12.0+cos(uv.x*6.0));
        return vec3f(0.78 + 0.14*wave + 0.3*smoothstep(1.6,2.0,wave));
    }
    return textureSampleLevel(albedo_map,albedo_sampler,uv,0.0).rgb;
}

fn safe_unit(v:vec3f)->vec3f{
    return v*inverseSqrt(max(1e-12,dot(v,v)));
}

fn shade_surface(input:VertexOutput) -> vec4f {
    let n = safe_unit(input.world_normal);
    let l = safe_unit(frame.light_direction_intensity.xyz);
    let v = safe_unit(frame.camera_position_specular.xyz-input.world_position);
    let h = safe_unit(l+v);
    let nv = clamp(dot(n,v),0.0001,1.0);
    let nl = clamp(dot(n,l),0.0,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(v,h),0.0,1.0);
    let rough = input.surface.y;
    let metal = input.surface.z;
    let p = input.local * input.surface.x;
    let w = abs(input.local_normal);
    var uv = p.xy;
    if w.y >= max(w.x,w.z) {uv=p.xz;}
    else if w.x > w.z {uv=p.zy;}
    let base = input.color.rgb*pattern(uv,input.surface.w);
    let f0 = mix(vec3f(0.04),base,metal);
    let fresnel = f0 + (vec3f(1.0)-f0)*pow(1.0-vh,5.0);
    let a2 = rough*rough*rough*rough;
    let d = nh*nh*(a2-1.0)+1.0;
    let distribution = a2 / (3.14159265*d*d);
    let k = (rough+1.0)*(rough+1.0)/8.0;
    let smith = 0.25/((nv*(1.0-k)+k)*(nl*(1.0-k)+k));
    let diffuse = (vec3f(1.0)-fresnel)*(1.0-metal)*base/3.14159265;
    let direct = (diffuse + distribution*smith*fresnel)*frame.light_color_ambient.rgb
        * (nl * frame.light_direction_intensity.w * visibility(input.world_position,nl));
    let sky = mix(vec3f(0.52,0.48,0.45),vec3f(0.88,0.95,1.0),0.5+0.5*n.y);
    let ambient = (base*(1.0-metal)+f0*(1.05-0.45*rough))*sky*frame.light_color_ambient.w;
    var rgb = clamp(direct+ambient,vec3f(0),vec3f(1));
    if frame.options.y == 0.0 {rgb = pow(rgb,vec3f(1.0/2.2));}
    return vec4f(rgb,1.0);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    if input.surface.y > 0.0 {return shade_surface(input);}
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
    let illumination = vec3<f32>(frame.light_color_ambient.w)
        + frame.light_color_ambient.xyz * diffuse
        + frame.light_color_ambient.xyz * specular;
    return vec4<f32>(clamp(input.color.rgb * illumination, vec3<f32>(0.0), vec3<f32>(1.0)), input.color.a);
}
