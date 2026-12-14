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
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(2) @binding(0) var mirror_map:texture_2d<f32>;
@group(2) @binding(1) var edge_sampler:sampler;
@group(2) @binding(2) var plume:texture_3d<f32>;
@group(2) @binding(3) var rain_film:texture_2d<f32>;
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

// Align the wave grid's endpoints with the first and last texel centres.
fn water_uv(uv:vec2f)->vec2f{
    let size=vec2f(textureDimensions(water_map));
    return (clamp(uv,vec2f(0),vec2f(1))*(size-1.0)+0.5)/size;
}

// Wind is evaluated from rest positions so neighbouring triangles share the
// same displaced edge. The root is fixed. CPU bounds reserve 16 cm per axis.

// Same bounded tangential and inward field as Front::wind_at.
fn flow(p:vec3f)->vec2f{
    if frame.vortex.z==0.0 {return vec2f(frame.weather.z,frame.vortex.w);}
    let d=p.xz-frame.vortex.xy;
    return vec2f(-d.y-0.14*d.x,d.x-0.14*d.y)*(64.0/max(16.0,dot(d,d)));
}

fn wind_at(p:vec3f,local_y:f32,height:f32)->vec3f{
    let t=frame.weather.x;
    let wind=clamp(frame.weather.z/4.0,-1.0,1.0)*frame.landscape.y;
    let tip=smoothstep(0.06,1.0,local_y+0.5);
    let wave=sin(t*1.9+p.z*1.2+p.x*0.68);
    let flutter=sin(dot(p,vec3f(9.2,3.8,11.3))+t*6.8);
    if frame.solar.w>0.0 {
        let v=flow(p);
        let b=v/max(4.0,length(v))*frame.landscape.y*tip*min(1.0,height*0.3);
        return vec3f(b.x,0,b.y)*0.15*(0.62+0.26*wave+0.12*flutter);
    }
    let bend=0.15*min(1.0,height*0.3)*wind*tip;
    return vec3f(0.56+0.31*wave+0.12*flutter,0.0,0.16*wave+0.1*flutter)*bend;
}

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
        let uv=water_uv(position.xz+0.5);
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        world_position.y+=(height*255.0-128.0)/1200.0;
    }
    if material.w==8.0 {world_position+=vec4f(wind_at(world_position.xyz,position.y,length(c1)),0);}
    var output: VertexOutput;
    output.basis_x=safe_unit(c0);
    output.basis_y=safe_unit(c1);
    output.basis_z=safe_unit(c2);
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

@group(1) @binding(4) var sun_flux:texture_2d<f32>;
@group(1) @binding(5) var detail_map:texture_2d<f32>;

struct SunVertex {
    @builtin(position) pos:vec4f,
    @location(0) diffuse:vec3f,
    @location(1) normal:vec3f,
    @location(2) elevation:f32,
}
@vertex
fn vs_sun(@location(0) position:vec3f,@location(1) color:vec3f,@location(2) normal:vec3f,
          @location(3) a:vec4f,@location(4) b:vec4f,
          @location(5) c:vec4f,@location(6) d:vec4f,
          @location(7) tint:vec4f,@location(8) surface:vec4f)->SunVertex{
    if surface.y==0.0 || surface.w==6.0 || surface.w==7.0{
        return SunVertex(vec4f(0,0,2,1),vec3f(0),vec3f(0,1,0),0.0);
    }
    var world=mat4x4f(a,b,c,d)*vec4f(position,1);
    if surface.w==8.0{world+=vec4f(wind_at(world.xyz,position.y,length(b.xyz)),0);}
    let cof=mat3x3f(cross(b.xyz,c.xyz),cross(c.xyz,a.xyz),cross(a.xyz,b.xyz));
    let n=cof*normal*sign(dot(a.xyz,cof[0]));
    return SunVertex(frame.sun*world,tint.rgb*color*(1.0-surface.z),n,world.y);
}
fn oct_sign(v:vec2f)->vec2f{return select(vec2f(-1),vec2f(1),v>=vec2f(0));}
@fragment
fn fs_sun(f:SunVertex)->@location(0) vec4f{
    // Keep opaque depth even for surfaces that should not emit into air.
    if frame.landscape.x==0.0 || (frame.landscape.w>0.0 && f.elevation<frame.weather.w){return vec4f(0);}
    let n=safe_unit(f.normal);
    var oct=n.xy/max(dot(abs(n),vec3f(1)),0.00001);
    if n.z<0.0 {oct=(1.0-abs(oct.yx))*oct_sign(oct);}
    let code=round((oct*0.5+0.5)*15.0);
    let facing=max(0.0,dot(n,safe_unit(frame.light_direction_intensity.xyz)));
    return vec4f(f.diffuse*facing,(code.x+16.0*code.y)/255.0);
}

const DISK=array<vec2f,12>(
    vec2f(0.20,0.05),vec2f(-0.25,0.25),vec2f(0.03,-0.46),vec2f(0.33,0.42),
    vec2f(-0.60,-0.10),vec2f(0.56,-0.36),vec2f(-0.19,0.70),vec2f(-0.36,-0.69),
    vec2f(0.80,0.29),vec2f(-0.83,0.34),vec2f(0.41,-0.86),vec2f(0.34,0.92)
);

// Reconstruct the displacement to each sun-visible patch in world space.
// This is one local bounce; occlusion between the patches is not resolved.
fn bounce_light(point:vec3f,n:vec3f)->vec3f{
    if frame.landscape.x==0.0 || frame.options.x==0.0 {return vec3f(0);}
    let rows=transpose(frame.sun);
    let axes=mat3x3f(rows[0].xyz,rows[1].xyz,rows[2].xyz);
    let lens=vec3f(length(axes[0]),length(axes[1]),length(axes[2]));
    let basis=mat3x3f(axes[0]/lens.x,axes[1]/lens.y,axes[2]/lens.z);
    let pos=frame.sun*vec4f(point,1);
    let size=vec2i(textureDimensions(shadow_map));
    var sum=vec3f(0);
    for(var i=0u;i<8u;i++){
        let delta=DISK[i]*1.18;
        let uv=(pos.xy+delta*lens.xy)*vec2f(0.5,-0.5)+0.5;
        let at=vec2i(uv*vec2f(size));
        if any(at<vec2i(0)) || any(at>=size){continue;}
        let d=textureLoad(shadow_map,at,0);
        let ray=basis*vec3f(delta,(d-pos.z)/lens.z);
        let r2=dot(ray,ray);
        let receive=dot(n,ray);
        if receive<0.01 || r2>3.24 || d>=1.0 {continue;}
        let sample=textureLoad(sun_flux,at,0);
        let packed=u32(round(sample.w*255.0));
        let oct=vec2f(f32(packed&15u),f32(packed>>4u))/7.5-1.0;
        var normal=vec3f(oct,1.0-abs(oct.x)-abs(oct.y));
        if normal.z<0.0 {normal=vec3f((1.0-abs(oct.yx))*oct_sign(oct),normal.z);}
        let emit=max(0.0,dot(safe_unit(normal),-ray));
        let attenuation=receive*emit/(r2*(r2+0.13));
        sum+=sample.rgb*attenuation*(1.0-smoothstep(1.0,3.24,r2));
    }
    return min(sum*0.078,vec3f(0.34))*frame.light_color_ambient.rgb*frame.light_direction_intensity.w;
}

fn visibility(point: vec3f, nl: f32) -> f32 {
    if frame.options.x == 0.0 || nl <= 0.0 { return 1.0; }
    let pos = frame.sun * vec4f(point,1);
    let uv = pos.xy * vec2f(0.5,-0.5) + vec2f(0.5);
    let extent = vec2i(textureDimensions(shadow_map));
    let texel = vec2i(uv * vec2f(extent));
    let bias=0.00027+0.00115*(1.0-nl);
    // Estimate blocker separation and broaden only distant shadows.
    var penumbra=0.0;
    for(var i=0u;i<4u;i++){
        let at=clamp(texel+vec2i(DISK[i]*9.0),vec2i(0),extent-1);
        penumbra+=max(0.0,pos.z-textureLoad(shadow_map,at,0)-bias);
    }
    let radius=1.35+min(3.2,penumbra*11.0);
    var total=0.0;
    for(var i=0u;i<12u;i++){
        let at=clamp(vec2i(uv*vec2f(extent)+DISK[i]*radius),vec2i(0),extent-1);
        total+=select(0.0,1.0,pos.z<=textureLoad(shadow_map,at,0)+bias);
    }
    return total/12.0;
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
fn daylight()->f32{
    return select(1.0,0.065+0.935*smoothstep(-0.19,0.26,frame.solar.y)+0.52*frame.air.w,frame.solar.w>0.0);
}
fn vegetation()->vec3f{
    var hue=vec3f(1);
    if frame.season.x==0.0 {hue=vec3f(0.91,1.17,0.87);}
    if frame.season.x==2.0 {hue=vec3f(2.9,0.58,0.28);}
    if frame.season.x==3.0 {hue=vec3f(0.74,0.59,0.95);}
    return mix(vec3f(2.3,0.79,0.34),hue,smoothstep(0.0,0.4,frame.season.y));
}
// Direction-space star field. Project on the upper hemisphere, independent
// of the camera position, so a moving observer sees no parallax.
fn starlight(dir:vec3f)->vec3f{
    let uv=dir.xz/(1.0+abs(dir.y));
    let cell=uv*108.0;
    let id=floor(cell);
    let seed=noise2(id);
    let offset=vec2f(noise2(id+9.7),noise2(id-7.1))*0.72+0.14;
    let delta=fract(cell)-offset;
    let d2=dot(delta,delta);
    let point=exp(-d2*410.0)+0.085*exp(-d2*49.0);
    let flicker=0.86+0.14*sin(frame.weather.x*1.6+seed*300.0);
    let color=mix(vec3f(0.55,0.75,1),vec3f(1,0.86,0.56),noise2(id+2.0));
    let dust=smooth_noise(uv*16.0)*0.7+smooth_noise(uv*68.0)*0.3;
    let band=dir.x+0.58*dir.y+0.13*dir.z+0.16*(dust-0.5);
    return color*point*pow(seed,7.0)*flicker+vec3f(0.055,0.067,0.12)*exp(-band*band*40.0)*dust*dust;
}

fn phase_fraction()->f32{return 0.5-0.5*cos(frame.lunar.w*0.78539816);}

// Orthographic projection of a lit sphere. Signed phase distinguishes
// waxing from waning. Surface detail stays fixed as the terminator moves.
fn moon_disc(dir:vec3f)->vec3f{
    let moon=frame.lunar.xyz;
    let cosine=clamp(dot(dir,moon),0.0,1.0);
    let glow=phase_fraction()*(0.15*pow(cosine,75.0)+0.34*pow(cosine,420.0));
    var rgb=vec3f(0.44,0.68,1)*glow;
    if cosine>0.996 {
        let east=safe_unit(cross(moon,vec3f(0,1,0)));
        let uv=vec2f(dot(dir,east),dot(dir,cross(east,moon)))/0.052;
        let r2=dot(uv,uv);
        let z=sqrt(max(0.0,1.0-r2));
        let phase=frame.lunar.w*0.78539816;
        let incidence=uv.x*sin(phase)-z*cos(phase);
        let detail=0.53*smooth_noise(uv*3.4)+0.28*smooth_noise(uv*11.0)+0.19*smooth_noise(uv*36.0);
        let maria=mix(0.48,1.0,smoothstep(0.31,0.60,detail));
        let lit=smoothstep(-0.02,0.02,incidence)*(0.71+0.36*max(0.0,incidence));
        rgb=mix(rgb,vec3f(0.84,0.92,1.0)*maria*(0.018+lit),1.0-smoothstep(0.95,1.05,r2));
    }
    return rgb*smoothstep(-0.05,0.09,moon.y);
}

fn atmosphere(dir:vec3f,discs:bool)->vec3f{
    let t=frame.weather.x;
    let h=max(0.0,dir.y);
    let dot_s=clamp(dot(dir,frame.solar.xyz),0.0,1.0);
    let day=smoothstep(-0.19,0.29,frame.solar.y);
    let low=1.0-smoothstep(0.0,0.47,abs(frame.solar.y));
    let dusk=low*smoothstep(-0.34,0.02,frame.solar.y);
    let horizon=exp(-h*4.8);
    let warm=pow(dot_s,5.0)*dusk;
    let haze=mix(vec3f(0.58,0.77,0.97),vec3f(1.0,0.43,0.14),max(low,frame.season.w*0.52));
    let blue=mix(vec3f(0.042,0.24,0.61),vec3f(0.09,0.074,0.24),low);
    let night=vec3f(0.002,0.005,0.021)+vec3f(0.018,0.054,0.11)*horizon;
    var sky=mix(night,mix(blue,haze,horizon),day);
    sky+=vec3f(0.98,0.106,0.021)*warm*exp(-h*3.6)+vec3f(0.16,0.046,0.085)*horizon*dusk;
    if frame.optics.y>0.0 && day<1.0{
        sky+=starlight(dir)*(1.0-day)*smoothstep(0.07,0.29,h);
    }
    if discs {
        let disc=0.37*pow(dot_s,49.0)+0.66*pow(dot_s,350.0)+2.4*smoothstep(0.9991,0.9994,dot_s);
        sky+=vec3f(1,0.54,0.21)*disc*smoothstep(-0.05,0.05,frame.solar.y);
        sky+=moon_disc(dir)*(1.0-day);
    }
    let uv=dir.xz/(h+0.12);
    let q=uv*vec2f(0.86,1.48)-vec2f(frame.weather.z,frame.vortex.w)*t*0.029;
    var cloud=0.56*smooth_noise(q)+0.29*smooth_noise(q*3.1)+0.15*smooth_noise(q*10.0);
    if frame.vortex.z>0.0 {
        let d=frame.camera_position_specular.xz+5.0*uv-frame.vortex.xy;
        let r=length(d);
        let band=cos(4.0*atan2(d.y,d.x+0.00001)-r*0.87-t*2.7+cloud*3.0);
        cloud=smoothstep(1.2,4.0,r)*(0.48+0.27*band+cloud*0.35);
    }
    let wet=frame.weather.y;
    let cover=smoothstep(0.47-0.42*wet,0.83,cloud)*(1.0-0.83*frame.season.w);
    let lit=mix(vec3f(1,0.98,0.94),vec3f(1.0,0.51,0.25),low);
    let grey=mix(mix(vec3f(0.021,0.039,0.079),lit,day),vec3f(0.13,0.17,0.24)*daylight(),wet)*(1.24-cloud*0.58)
        +vec3f(0.71,0.16,0.042)*warm*(1.0-wet)*(1.0-cloud);
    sky=mix(sky*(1.0-0.61*frame.air.z),grey,cover*0.94);
    if frame.air.w>0.0 && dir.z<0.0 {
        let x=dir.x-0.31+0.11*h+0.082*(smooth_noise(vec2f(h*34.0,4))-0.5)+0.018*sin(h*243.0);
        let branch=abs(x+max(0.0,0.39-h)*0.48);
        let a=min(abs(x),branch*1.9);
        let bolt=(1.0-smoothstep(0.001,0.004,a)+0.6*exp(-48.0*a))*(1.0-smoothstep(0.49,0.67,h));
        sky+=vec3f(0.68,0.81,1)*frame.air.w*(0.31+bolt);
    }
    return sky;
}

fn ridge_height(dir:vec3f,layer:f32)->f32{
    let x=dir.xz*(5.0+layer*2.7)+vec2f(13.71*layer);
    return 0.024-0.058*layer+0.155*smooth_noise(x)+0.054*smooth_noise(x*3.1)+0.011*smooth_noise(x*17.0);
}

fn clear_sky(dir:vec3f)->vec3f{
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
    return sky;
}

fn landscape_color(dir:vec3f,discs:bool)->vec3f{
    var sky:vec3f;
    if frame.solar.w>0.0 {sky=atmosphere(dir,discs);} else {sky=clear_sky(dir);}
    for(var i=0;i<3;i++){
        let layer=f32(i);
        let peak=ridge_height(dir,layer);
        var ridge=mix(vec3f(0.40,0.51,0.56),vec3f(0.058,0.154,0.18),layer*0.49);
        if frame.solar.w>0.0 {
            ridge=mix(ridge,vec3f(0.18,0.12,0.23),0.63*(1.0-smoothstep(0.0,0.4,abs(frame.solar.y))));
        }
        sky=mix(sky,(ridge+vec3f(max(0.0,peak-dir.y)*0.72))*daylight(),1.0-smoothstep(peak-0.003,peak+0.002,dir.y));
    }
    if dir.y<0.0{
        let at=frame.camera_position_specular.xyz;
        let ground=at.xz-dir.xz*(at.y/dir.y);
        var meadow=mix(vec3f(0.079,0.138,0.087),vec3f(0.29,0.36,0.18),smooth_noise(ground*0.53));
        if frame.solar.w>0.0 {meadow=mix(meadow*vegetation(),vec3f(0.86,0.9,1),frame.season.z)*daylight();}
        sky=mix(sky,meadow*(0.7+0.3*smooth_noise(ground*15.0)),smoothstep(0.0,0.14,-dir.y));
    }
    return sky;
}

fn sky_color(dir:vec3f)->vec3f{
    return landscape_color(dir,frame.options.w==0.0 || frame.optics.x>0.0);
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
fn smoke_layer(point:vec3f,background:vec4f)->vec4f{
    if frame.landscape.w==2.0 && frame.options.w==0.0{
        let d=distance(point,frame.camera_position_specular.xyz);
        let murk=frame.volume.y;
        let extinction=vec3f(0.73,0.22,0.135)+murk*vec3f(0.9,0.71,0.68);
        let trans=exp(-d*extinction);
        var base=background.rgb;
        if frame.options.y==0.0{base=pow(base,vec3f(2.2));}
        let t=frame.weather.x;
        let q=(point.xz+point.y*vec2f(0.73,0.45))*10.0;
        let filaments=sin(q.x+t)+cos(q.y-t*1.25)+0.4*sin(dot(q,vec2f(0.51,0.87))+t*1.1);
        let bands=exp(-5.0*abs(filaments))*max(0.0,frame.light_direction_intensity.w*0.17);
        let scatter=mix(vec3f(0.016,0.23,0.27),vec3f(0.08,0.19,0.12),murk);
        return output_rgb(base*trans*(0.79+bands)+scatter*daylight()*(vec3f(1)-trans));
    }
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

// Single scattering. Evaluate shadow visibility along the ray in linear light.
fn through_gas(point:vec3f,background:vec4f)->vec4f{
    let bg=smoke_layer(point,background);
    if frame.solar.w==0.0 || frame.options.w!=0.0 || frame.landscape.w==2.0 || (frame.air.x==0.0 && frame.vortex.z==0.0) {return bg;}
    let eye=frame.camera_position_specular.xyz;
    let ray=safe_unit(point-eye);
    let steps=select(12,24,frame.vortex.z>0.0);
    let ds=min(select(34.0,18.0,frame.vortex.z>0.0),length(point-eye))/f32(steps);
    let forward=pow(max(0.0,dot(ray,frame.light_direction_intensity.xyz)),9.0);
    let beam=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*frame.air.y*(0.053+forward*0.34);
    let fog=mix(vec3f(0.48,0.6,0.74),vec3f(0.96,0.61,0.29),frame.season.w)*daylight()*(1.0-0.57*frame.air.z);
    let drift=vec2f(frame.weather.z,frame.vortex.w)*frame.weather.x*0.036;
    var trans=1.0;
    var color=vec3f(0);
    for(var i=0;i<steps;i++){
        let p=eye+ray*((f32(i)+0.5)*ds);
        let density=(0.45+smooth_noise(p.xz*0.23-drift))*exp(-0.38*max(0.0,p.y));
        var extinction=density*frame.air.x*frame.air.x*0.21;
        if frame.vortex.z>0.0 {
            // Moving spray bands around a clear core, rotating with the local flow.
            let delta=p.xz-frame.vortex.xy;
            let radius=length(delta);
            let omega=64.0/max(16.0,dot(delta,delta));
            let angle=atan2(delta.y,delta.x+0.00001)-mix(4.0,omega,smoothstep(4.0,6.0,radius))*frame.weather.x;
            let phase=angle*2.0+radius*2.6-p.y*3.1;
            let curls=smooth_noise(vec2f(radius*4.0+sin(angle)*2.0,p.y*6.0+cos(angle)*2.0));
            let spray=smoothstep(-0.2,1.3,sin(phase)+curls*0.85);
            let wall=radius-1.08-0.32*max(0.0,p.y);
            extinction+=exp(-wall*wall*2.5)*(0.06+0.93*spray)*smoothstep(0.52,1.18,radius);
        }
        let opacity=1.0-exp(-ds*extinction);
        var visible=1.0;
        if frame.air.y>0.0 && frame.options.x>0.0 {
            let sun=frame.sun*vec4f(p,1);
            let uv=sun.xy*vec2f(0.5,-0.5)+vec2f(0.5);
            let size=textureDimensions(shadow_map);
            if all(uv>=vec2f(0)) && all(uv<vec2f(1)) && sun.z>0.0 && sun.z<1.0 {
                visible=step(sun.z-0.0005,textureLoad(shadow_map,vec2i(uv*vec2f(size)),0));
            }
        }
        let d=p-frame.flame.xyz-vec3f(0,0.6,0);
        color+=trans*opacity*(fog+beam*visible+vec3f(1,0.31,0.047)*frame.flame.w/(0.6+dot(d,d)));
        trans*=1.0-opacity;
    }
    var base=bg.rgb;
    if frame.options.y==0.0 {base=pow(base,vec3f(2.2));}
    return output_rgb(color+trans*base);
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

fn pool_uv(xz:vec2f)->vec2f {
    return (xz-frame.pool.xy)*frame.pool.zw+0.5;
}
fn bottom_depth(uv:vec2f)->f32{
    let dims=vec2i(textureDimensions(bed_depth));
    let texel=clamp(vec2i(uv*vec2f(dims)),vec2i(0),dims-1);
    return textureLoad(bed_depth,texel,0)*16.0-0.1;
}

// March along a refracted ray in metres. Only the highest solid at each
// horizontal position is represented. Limit the path at the pool walls.
fn underwater(p:vec3f,dir:vec3f,tint:vec3f,shade:f32)->vec3f{
    let uv=pool_uv(p.xz);
    let offset=p.y-frame.weather.w;
    let down=max(0.12,-dir.y);
    let drift=dir.xz*frame.pool.zw;
    let remaining=select(uv,vec2f(1)-uv,drift>vec2f(0));
    let wall=remaining/max(abs(drift),vec2f(0.000001));
    let limit=max(0.0,min(6.0,min(wall.x,wall.y)));
    let deep=mix(vec3f(0.006,0.12,0.17),tint*vec3f(0.10,0.22,0.28),0.52);
    var travel=0.0;
    var at=uv;
    var hit=false;
    for(var i=0u;i<20u;i++){
        let gap=(bottom_depth(at)+offset)/down-travel;
        if gap<=0.001 || travel>=limit {hit=true;break;}
        travel=min(limit,travel+min(gap,0.031+0.28*travel));
        at=uv+drift*travel;
    }
    if !hit || bottom_depth(at)>15.8 {return deep;}
    var bed=textureSampleLevel(bed_color,edge_sampler,at,0.0).rgb;
    if frame.options.y==0.0 {bed=pow(bed,vec3f(2.2));}
    let t=frame.weather.x;
    let floor_pos=p.xz+dir.xz*travel;
    // Moving light bands are anchored to the bed, independent of the eye.
    let phase=floor_pos*13.0+vec2f(sin(6.0*floor_pos.y+t),cos(8.0*floor_pos.x-t));
    let bands=sin(phase.x+t*1.1)+sin(phase.y-t*1.3)+0.6*cos(dot(phase,vec2f(0.8,0.66))+t);
    let caustic=exp(-6.0*abs(bands))*shade*min(frame.light_direction_intensity.w*0.42,1.0);
    bed*=0.86+0.58*caustic;
    let murk=frame.volume.y;
    let extinction=vec3f(4.4,1.05,0.63)+vec3f(7.5,6.0,5.1)*murk*murk;
    let trans=exp(-extinction*travel);
    let scatter=mix(deep,vec3f(0.075,0.19,0.155),murk);
    return bed*trans+scatter*(vec3f(1)-trans);
}

// Specular trail on the live water normals. Resolve sub-grid capillary
// waves in world space. Visibility is queried at the water receiver.
fn celestial_trail(p:vec3f,n:vec3f,v:vec3f,shade:f32)->vec3f{
    if frame.optics.x==0.0 {return vec3f(0);}
    let t=frame.weather.x;
    let l=frame.light_direction_intensity.xyz;
    let capillary=vec2f(sin(dot(p.xz,vec2f(31,83))+t*4.9),cos(dot(p.xz,vec2f(19,-103))+t*6.8));
    let micro=normalize(n+vec3f(capillary.x,0,capillary.y)*0.024);
    let ray=reflect(-v,micro);
    let delta=ray-l;
    let lateral=dot(delta.xz,vec2f(-l.z,l.x));
    let streak=exp(-lateral*lateral*570.0-delta.y*delta.y*58.0);
    let glint=exp(-dot(delta,delta)*468.0);
    let ridge=max(ridge_height(l,0.0),max(ridge_height(l,1.0),ridge_height(l,2.0)));
    let exposure=smoothstep(ridge-0.04,ridge+0.04,l.y);
    let energy=min(1.0,frame.light_direction_intensity.w*2.7)*shade*exposure;
    let tint=select(vec3f(0.54,0.78,1),mix(vec3f(1,0.42,0.11),vec3f(1,0.97,0.9),smoothstep(0.20,0.7,l.y)),frame.solar.y>=0.0);
    return tint*(0.43*streak+1.24*glint)*energy*(1.0-0.78*frame.weather.y);
}

fn shade_pool(input:VertexOutput)->vec4f{
    let p=input.world_position;
    let t=frame.weather.x;
    let uv=input.local_normal.xy;
    let state=textureSampleLevel(water_map,albedo_sampler,water_uv(uv),0.0);
    let grad=(state.yz*255.0-vec2f(128.0))/150.0;
    let wave=vec2f(sin(11.0*p.x+6.0*p.z+t*2.5)+cos(16.0*p.z-t*3.7),
                   sin(18.0*p.z-5.0*p.x+t*2.0)+cos(7.0*p.x+t*2.2));
    let ripple=wave*0.014+grad*1.6;
    let n=normalize(vec3f(-ripple.x,1.0,-ripple.y));
    let v=safe_unit(frame.camera_position_specular.xyz-p);
    if frame.landscape.w==2.0 {
        // Approximate the sky window and the dark region at grazing angles.
        let up=refract(-v,-n,1.333);
        if dot(up,up)<0.001{return output_rgb(vec3f(0.024,0.24,0.31)*daylight());}
        return output_rgb(sky_color(up)*0.84+vec3f(0.02,0.12,0.13)*daylight());
    }
    let r=reflect(-v,n);
    let l=normalize(frame.light_direction_intensity.xyz);
    let fresnel=0.072+0.89*pow(1.0-clamp(dot(v,n),0.0,1.0),3.6);
    let shade=visibility(p,max(0.0,dot(n,l)));
    var pool=mix(vec3f(0.008,0.091,0.133),input.color.rgb,0.32)*(0.55+0.3*shade);
    if frame.volume.w>0.0{
        let dir=refract(-v,n,0.751);
        pool=underwater(p,dir,input.color.rgb,shade);
    }
    let reflected_light=reflection_color(input.clip_position.xy,ripple,r);
    var specular=vec3f(pow(max(0.0,dot(r,l)),320.0)*shade*frame.light_direction_intensity.w);
    if frame.solar.w>0.0 {
        specular=celestial_trail(p,n,v,shade);
    }
    var foam=0.0;
    if frame.volume.z>0.0 {
        let bubbles=smooth_noise(p.xz*72.0+wave*0.6);
        foam=smoothstep(0.03,0.62,state.a*(0.6+0.85*bubbles));
    }
    let fire=fire_light(p,n)*(0.13+2.6*pow(max(0.0,dot(r,safe_unit(frame.flame.xyz+vec3f(0,0.55,0)-p))),64.0));
    let clear=mix(pool*daylight(),reflected_light,fresnel)+specular+fire;
    return output_rgb(mix(clear,vec3f(0.86,0.97,1)*(0.58+0.39*shade)*daylight(),foam*0.95));
}

// Fetch depth only for the upper receiver of each column. Never blend
// heights across a roof edge. The two remaining components are slopes of
// small travelling rings generated by impacts recorded on the CPU.
fn rain_at(world:vec3f)->vec3f {
    if frame.film_grid.w==0.0 {return vec3f(frame.viewport.w,0,0);}
    let grid=(world.xz-frame.film_grid.xy)*frame.film_grid.z;
    let size=vec2i(textureDimensions(rain_film));
    let cell=vec2i(floor(grid));
    if any(cell<vec2i(0)) || any(cell>=size) {return vec3f(frame.viewport.w,0,0);}
    let here=textureLoad(rain_film,cell,0);
    let height=dot(here.rg,vec2f(256,1))*(255.0/128.0);
    if world.y<height-0.012 {return vec3f(0);}
    if world.y>height+0.012 {return vec3f(frame.viewport.w,0,0);}
    var wave=vec2f(0);
    if here.b>0.08 && frame.film_grid.z>=4.0 {
        for(var j=-1;j<=1;j++){
            for(var i=-1;i<=1;i++){
                let q=cell+vec2i(i,j);
                if any(q<vec2i(0)) || any(q>=size) {continue;}
                let neighbour=textureLoad(rain_film,q,0);
                if neighbour.a==0.0 || any(here.rg!=neighbour.rg) {continue;}
                let delta=grid-(vec2f(q)+0.5);
                let r=max(0.001,length(delta));
                let band=(r-(1.0-neighbour.a)*1.12)*7.0;
                wave+=delta/r*(band*exp(-band*band)*neighbour.a);
            }
        }
    }
    return vec3f(1.0-exp(-3.2*here.b),wave*0.31);
}

fn shade_surface(input:VertexOutput) -> vec4f {
    var n=safe_unit(input.world_normal);
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let v=safe_unit(frame.camera_position_specular.xyz-input.world_position);
    let p=input.local*input.surface.x;
    let mode=input.surface.w;
    let w=abs(input.local_normal);
    var uv=p.xy;
    var tangent=input.basis_x;
    var bitangent=input.basis_y;
    if w.y>=max(w.x,w.z){uv=p.xz;bitangent=input.basis_z;}
    else if w.x>w.z{uv=p.zy;tangent=input.basis_z;}
    if mode==8.0 {
        // Thin two-sided leaves transmit warm backlight. The trunk uses
        // darker, less green vertex colours and receives little transmission.
        let green=smoothstep(0.0,0.07,input.color.g-input.color.r);
        let ndl=dot(l,n);
        let light=visibility(input.world_position,abs(ndl));
        let diffuse=abs(ndl)*0.63+0.14;
        let edge=pow(max(0.0,dot(-l,v)),3.0)*green;
        var leaf=input.color.rgb*(0.6+0.4*max(n.y,0.0));
        if frame.solar.w>0.0 {leaf=mix(leaf*mix(vec3f(1),vegetation(),green),vec3f(0.85,0.9,1),frame.season.z*max(0.0,n.y));}
        let sun=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*light;
        let lit=leaf*(frame.light_color_ambient.w*0.84+sun*(diffuse*0.40+edge*vec3f(0.67,0.48,0.12)));
        return output_rgb(lit+input.color.rgb*fire_light(input.world_position,n));
    }
    var micro=input.surface.y;
    var slope=vec2f(0);
    if mode==5.0 && frame.landscape.z>0.0{
        let detail=textureSampleLevel(detail_map,albedo_sampler,uv,0.0).rgb;
        slope=clamp((detail.rg*255.0-128.0)/127.0,vec2f(-1),vec2f(1));
        micro=clamp(micro*detail.b,0.08,1.0);
    }else if mode==1.0{
        let grain=uv.x*145.0+2.1*sin(uv.y*8.0);
        slope=vec2f(0.055*cos(grain)+0.017*sin(3.0*grain),0.008*cos(uv.y*38.0));
        micro=clamp(micro+0.07*sin(grain),0.08,1.0);
    }else if mode==2.0{
        let seam=fract(uv)-0.5;
        let bevel=smoothstep(vec2f(0.445),vec2f(0.485),abs(seam));
        slope=sign(seam)*bevel*0.16;
    }
    if dot(slope,slope)>0.0 {
        let u=safe_unit(tangent-n*dot(n,tangent));
        let b=safe_unit(bitangent-n*dot(n,bitangent)-u*dot(u,bitangent));
        n=safe_unit(n*sqrt(max(0.001,1.0-dot(slope,slope)))+u*slope.x+b*slope.y);
    }
    var rain=vec3f(0);
    if (frame.solar.w==0.0 || frame.viewport.w>0.0) && frame.options.z>0.0 && frame.options.w>=0.0 && n.y>0.1 {
        rain=rain_at(input.world_position);
    }
    let wet=rain.x*smoothstep(0.1,0.96,n.y)*(1.0-frame.season.z);
    var film=0.0;
    if wet>0.0 {
        let at=input.world_position.xz;
        let streak=0.62*smooth_noise(at*vec2f(2.2,0.87))+0.25*smooth_noise(at*5.2)+0.13*smooth_noise(at*17.0);
        film=wet*smoothstep(0.38,0.69,streak+wet*0.13);
    }
    n=safe_unit(n+vec3f(rain.y,0,rain.z)*film);
    let h = safe_unit(l+v);
    let nv = clamp(dot(n,v),0.0001,1.0);
    let nl = clamp(dot(n,l),0.0,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(v,h),0.0,1.0);
    let rough = mix(micro,max(0.085,micro*0.24),wet);
    let metal = input.surface.z;
    var base = input.color.rgb*pattern(uv,mode);
    if frame.season.z>0.0 && n.y>0.23 && frame.film_grid.w>0.0 {
        let cell=vec2i(floor((input.world_position.xz-frame.film_grid.xy)*frame.film_grid.z));
        if all(cell>=vec2i(0)) && all(cell<vec2i(textureDimensions(rain_film))) {
            let height=dot(textureLoad(rain_film,cell,0).rg,vec2f(256,1))*(255.0/128.0);
            if input.world_position.y>=height-0.012 {
                base=mix(base,vec3f(0.86,0.92,1),frame.season.z*smoothstep(0.23,0.89,n.y));
            }
        }
    }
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
    let indirect=diffuse*bounce_light(input.world_position,n);
    var rgb = clamp(direct+ambient+indirect,vec3f(0),vec3f(1));
    if frame.options.z>0.0 {
        if wet>0.001 {
            let ray=reflect(-v,n);
            var sheen=sky_color(ray);
            // Reuse the pool reflection only on coplanar paving in the main view.
            if frame.options.w==0.0 && frame.viewport.z>0.0 && abs(input.world_position.y-frame.weather.w)<0.004 {
                sheen=reflection_color(input.clip_position.xy,n.xz*0.73,ray);
            }
            rgb=mix(rgb*(1.0-0.34*wet),sheen,film*(0.12+0.78*pow(1.0-nv,2.4)));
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
    if frame.options.w<0.0 {
        if input.surface.w==6.0 || input.surface.w==7.0 { discard; }
        let uv=water_uv(pool_uv(input.world_position.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if input.world_position.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
        if input.surface.y>0.0 {return shade_surface(input);}
    }
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<=frame.weather.w+0.0001){discard;}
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
