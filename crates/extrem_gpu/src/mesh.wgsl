// Opaque vertex-color material with one directional Blinn-Phong light.
// Specular intensity 0 or shininess 0 reproduces the prior Lambert path.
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
    volume:vec4f,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(2) @binding(0) var mirror_map:texture_2d<f32>;
@group(2) @binding(1) var edge_sampler:sampler;
@group(2) @binding(2) var plume:texture_3d<f32>;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) surface: vec4f,
    @location(4) local: vec3f,
    @location(5) local_normal: vec3f,
};

@group(1) @binding(3) var water_map:texture_2d<f32>;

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
    var world_position = model * vec4<f32>(position, 1.0);
    if material.w==6.0 {
        let uv=clamp(position.xz+0.5,vec2f(0.004,0.008),vec2f(0.996,0.992));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        world_position.y+=(height*255.0-128.0)/1200.0;
    }
    var output: VertexOutput;
    output.clip_position = frame.view_projection * world_position;
    output.color = vec4<f32>(color, 1.0) * tint;
    output.world_normal = normal_matrix * normal;
    output.world_position = world_position.xyz;
    output.surface = material;
    output.local = position * vec3f(length(c0),length(c1),length(c2));
    output.local_normal = select(normal,vec3f(position.xz+0.5,0),material.w==6.0);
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
    if surface.y == 0.0 || surface.w>=6.0 { return vec4f(0,0,2,1); }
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

// Analytic distant landscape. The foreground still writes mesh depth.
fn smooth_noise(p:vec2f) -> f32 {
    let a=floor(p);
    let b=smoothstep(vec2f(0),vec2f(1),fract(p));
    return mix(mix(noise2(a),noise2(a+vec2f(1,0)),b.x),
               mix(noise2(a+vec2f(0,1)),noise2(a+vec2f(1)),b.x),b.y);
}
fn sky_color(dir:vec3f)->vec3f{
    let t=frame.weather.x;
    let wet=frame.weather.y;
    let sun=normalize(frame.light_direction_intensity.xyz);
    let d=max(0.0,dot(dir,sun));
    let horizon=mix(vec3f(0.94,0.82,0.66),vec3f(0.51,0.64,0.74),wet);
    var sky=mix(horizon,vec3f(0.08,0.29,0.59),sqrt(max(dir.y,0.0)));
    let uv=dir.xz/(max(dir.y,0.0)+0.13)+vec2f(t*frame.weather.z*0.028,0.0);
    let cloud=smooth_noise(uv)*0.6+smooth_noise(uv*3.1)*0.3+smooth_noise(uv*9.3)*0.1;
    sky=mix(sky,vec3f(1.0,0.95,0.88)-wet*vec3f(0.68,0.58,0.46),smoothstep(0.37-wet*0.31,0.78,cloud));
    sky+=vec3f(1.0,0.76,0.49)*(pow(d,28.0)*0.47+smoothstep(0.9993,0.9997,d))*(1.0-wet);
    for(var i=0;i<3;i++){
        let layer=f32(i);
        let x=dir.xz*(5.0+layer*2.7)+vec2f(13.71*layer);
        let peak=0.024-0.058*layer+0.155*smooth_noise(x)+0.054*smooth_noise(x*3.1)+0.011*smooth_noise(x*17.0);
        let ridge=mix(vec3f(0.40,0.51,0.56),vec3f(0.058,0.154,0.18),layer*0.49);
        sky=mix(sky,ridge+vec3f(max(0.0,peak-dir.y)*0.72),1.0-smoothstep(peak-0.003,peak+0.002,dir.y));
    }
    if dir.y<0.0{
        let at=frame.camera_position_specular.xyz;
        let ground=at.xz-dir.xz*(at.y/dir.y);
        let meadow=mix(vec3f(0.079,0.138,0.087),vec3f(0.29,0.36,0.18),smooth_noise(ground*0.53));
        sky=mix(sky,meadow*(0.7+0.3*smooth_noise(ground*15.0)),smoothstep(0.0,0.14,-dir.y));
    }
    return sky;
}

fn output_rgb(rgb:vec3f)->vec4f {
    var c=clamp(rgb,vec3f(0),vec3f(1));
    if frame.options.y==0.0 {c=pow(c,vec3f(1.0/2.2));}
    return vec4f(c,1);
}

fn fire_light(p:vec3f,n:vec3f)->vec3f {
    let delta=frame.flame.xyz+vec3f(0,0.38,0)-p;
    let d=dot(delta,delta);
    return vec3f(1.0,0.285,0.041)*frame.flame.w*(0.16+max(0.0,dot(n,safe_unit(delta))))/(0.18+d);
}

// Composite just the portion of the optical field in front of this fragment.
// The two channels are reconstructed from the same moving gas parcels.
fn through_gas(point:vec3f,background:vec4f)->vec4f{
    if frame.volume.x==0.0 {return background;}
    let extent=vec3f(6,5,4);
    let eye=frame.camera_position_specular.xyz;
    let offset=eye-frame.flame.xyz+vec3f(3,0,2);
    let ray=point-eye;
    let dir=safe_unit(ray);
    let inv=vec3f(1.0)/select(dir,vec3f(0.000001),abs(dir)<vec3f(0.000001));
    let a=-offset*inv;
    let b=(extent-offset)*inv;
    let lo=min(a,b);
    let hi=max(a,b);
    let start=max(0.0,max(lo.x,max(lo.y,lo.z)));
    let end=min(length(ray),min(hi.x,min(hi.y,hi.z)));
    if end<=start{return background;}
    let steps=clamp(ceil((end-start)*9.0),1.0,56.0);
    let ds=(end-start)/steps;
    var trans=1.0;
    var light=vec3f(0);
    let sun=normalize(frame.light_direction_intensity.xyz);
    for(var i=0u;i<u32(steps);i++){
        let at=offset+dir*(start+(f32(i)+0.5)*ds);
        let sample_pos=at/extent;
        let f=textureSampleLevel(plume,edge_sampler,sample_pos,0.0).rg;
        if f.x<0.003 {continue;}
        let edge=min(sample_pos,vec3f(1)-sample_pos);
        let fade=smoothstep(0.0,0.10,min(edge.x,min(edge.z,1.0-sample_pos.y)));
        let density=f.x*fade;
        let absorb=1.0-exp(-density*ds*3.2);
        let sun_depth=textureSampleLevel(plume,edge_sampler,sample_pos+sun*0.28/extent,0.0).r;
        let lit=exp(-2.2*sun_depth);
        let hot=f.y/f.x;
        let glow=vec3f(1.0,0.28,0.044)*frame.flame.w*pow(hot,3.0)/(0.52+at.y*at.y);
        let smoke=mix(vec3f(0.036,0.045,0.058),vec3f(0.31,0.34,0.38),lit*0.73)+glow;
        light+=smoke*trans*absorb;
        trans*=1.0-absorb;
        if trans<0.018{break;}
    }
    if trans==1.0{return background;}
    var base=background.rgb;
    if frame.options.y==0.0 {base=pow(base,vec3f(2.2));}
    return output_rgb(base*trans+light);
}

fn reflection_color(pixel:vec2f,distortion:vec2f,ray:vec3f)->vec3f{
    if frame.viewport.z==0.0{return sky_color(ray);}
    let uv=pixel/frame.viewport.xy;
    let edge=min(uv,vec2f(1)-uv);
    let factor=smoothstep(0.0,0.08,min(edge.x,edge.y));
    let uv2=uv+distortion*vec2f(0.065,-0.10)*factor;
    var c=textureSampleLevel(mirror_map,edge_sampler,uv2,0.0).rgb;
    if frame.options.y==0.0 {c=pow(c,vec3f(2.2));}
    return c;
}

fn shade_pool(input:VertexOutput)->vec4f{
    let p=input.world_position;
    let t=frame.weather.x;
    let uv=input.local_normal.xy;
    let state=textureSampleLevel(water_map,albedo_sampler,clamp(uv,vec2f(0.004,0.008),vec2f(0.996,0.992)),0.0);
    let grad=(state.yz*255.0-vec2f(128.0))/150.0;
    let wave=vec2f(sin(11.0*p.x+6.0*p.z+t*2.5)+cos(16.0*p.z-t*3.7),
                   sin(18.0*p.z-5.0*p.x+t*2.0)+cos(7.0*p.x+t*2.2));
    let ripple=wave*0.014+grad*1.6;
    let n=normalize(vec3f(-ripple.x,1.0,-ripple.y));
    let v=safe_unit(frame.camera_position_specular.xyz-p);
    let r=reflect(-v,n);
    let l=normalize(frame.light_direction_intensity.xyz);
    let fresnel=0.072+0.89*pow(1.0-clamp(dot(v,n),0.0,1.0),3.6);
    let tile=(p.xz+refract(-v,n,0.751).xz*0.39)*2.65;
    let seam=abs(fract(tile)-0.5);
    let grout=1.0-0.31*smoothstep(0.46,0.5,max(seam.x,seam.y));
    let caustic=pow(1.0-abs(sin(tile.x*3.2+t+wave.x*0.7)*cos(tile.y*3.5-t*0.7+wave.y*0.8)),7.0);
    let depth=mix(vec3f(0.008,0.091,0.133),input.color.rgb,0.45);
    let shade=visibility(p,max(0.0,dot(n,l)));
    let pool=depth*grout*(0.68+0.36*caustic)*(frame.light_color_ambient.w+0.23*frame.light_direction_intensity.w*shade);
    let reflected_light=reflection_color(input.clip_position.xy,ripple,r);
    let sun=pow(max(0.0,dot(r,l)),320.0)*shade*frame.light_direction_intensity.w;
    let foam=smoothstep(0.22,0.88,state.a)*0.56;
    let fire=fire_light(p,n)*(0.13+2.6*pow(max(0.0,dot(r,safe_unit(frame.flame.xyz+vec3f(0,0.55,0)-p))),64.0));
    return output_rgb(mix(pool,reflected_light,fresnel)+vec3f(sun+foam)+fire);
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
    let wet=frame.viewport.w*smoothstep(0.1,0.96,n.y);
    let rough = mix(input.surface.y,max(0.085,input.surface.y*0.24),wet);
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
    if frame.options.z>0.0 {
        if wet>0.001 {
            let streak=smooth_noise(input.world_position.xz*vec2f(2.2,0.87));
            let film=wet*smoothstep(0.25,0.68,streak);
            let sheen=sky_color(reflect(-v,n));
            rgb=mix(rgb*(1.0-0.21*wet),sheen,film*(0.075+0.75*pow(1.0-nv,3.0)));
        }
        if rough<0.25 && input.surface.w==0.0 {
            let env=sky_color(reflect(-v,n));
            rgb=mix(rgb,env,(0.32+0.38*pow(1.0-nv,3.0))*(1.0-rough));
        }
        rgb+=fire_light(input.world_position,n)*(0.12+base);
    }
    if frame.options.y == 0.0 {rgb = pow(rgb,vec3f(1.0/2.2));}
    return vec4f(rgb,1.0);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<frame.weather.w){discard;}
    if input.surface.w==7.0 {return through_gas(input.world_position,output_rgb(sky_color(safe_unit(input.world_position-frame.camera_position_specular.xyz))));}
    if input.surface.w==6.0 {return through_gas(input.world_position,shade_pool(input));}
    if input.surface.y > 0.0 {return through_gas(input.world_position,shade_surface(input));}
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
