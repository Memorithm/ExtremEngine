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

struct FinishSample {
    tint:vec3f,
    slope:vec2f,
    rough_delta:f32,
}

// Centred value noise with analytical slopes in lattice coordinates.
// Attenuate each octave separately once its cells are smaller than a pixel.
fn relief(uv:vec2f,footprint:vec2f,rate:vec2f)->vec3f{
    let span=footprint*rate;
    let weight=1.0-smoothstep(0.33,1.0,max(span.x,span.y));
    if weight==0.0 {return vec3f(0);}
    let p=uv*rate;
    let a=floor(p);
    let f=fract(p);
    let t=f*f*(3.0-2.0*f);
    let dt=6.0*f*(1.0-f);
    let h00=noise2(a);
    let h10=noise2(a+vec2f(1,0));
    let h01=noise2(a+vec2f(0,1));
    let h11=noise2(a+vec2f(1));
    let lo=mix(h00,h10,t.x);
    let hi=mix(h01,h11,t.x);
    let grad=vec2f(mix(h10-h00,h11-h01,t.y),hi-lo)*dt;
    return vec3f(mix(lo,hi,t.y)-0.5,grad)*weight;
}

// Coordinates and knot seeds are object-local. The same fibres and pores
// influence colour, micro-normal and roughness, including in the mirror.
fn pattern(uv:vec2f,footprint:vec2f,mode:f32,metal:f32,color:vec3f)->FinishSample{
    if mode==0.0 {
        if metal<0.55 {return FinishSample(vec3f(1),vec2f(0),0.0);}
        let polish=relief(uv,footprint,vec2f(7,2));
        let brush=relief(uv,footprint,vec2f(76,3));
        let fine=relief(uv,footprint,vec2f(215,9));
        let line=brush.x*0.28+fine.x*0.19;
        let sheen=1.0+line+polish.x*0.17;
        let slope=vec2f(0.034*brush.y+0.023*fine.y,0.004*brush.z);
        return FinishSample(vec3f(sheen),slope,0.08*polish.x-0.31*line);
    }
    if mode==1.0 {
        // Longitudinal fibres curl around an occasional elliptical knot.
        let q=uv.x*4.0+0.5;
        let plank=floor(q);
        let seed=noise2(vec2f(plank,5.3));
        let along=uv.y*0.57+seed;
        let knot_id=vec2f(plank,floor(along));
        let delta=vec2f(fract(q)-0.3-0.4*noise2(knot_id),
                        (fract(along)-0.5)*3.6);
        let radius=length(delta);
        let knot=(1.0-smoothstep(0.0,0.27,radius))*smoothstep(0.57,0.92,noise2(knot_id+0.9));
        let bend=relief(uv,footprint,vec2f(3.4,1.5));
        let fibre_uv=uv+vec2f(0.029*bend.x+0.19*knot*delta.x,0.0);
        let fibres=relief(fibre_uv,footprint,vec2f(117,5));
        let phase=fibre_uv.x*113.0+seed*22.0+sin(4.0*uv.y+seed*6.0);
        let weight=1.0-smoothstep(0.010,0.031,footprint.x);
        let rings=(sin(phase)+0.4*sin(phase*2.0))*weight;
        // Stagger the ends, weather the exposed seams and recess the
        // paired fasteners. Joint widths are filtered in screen space.
        let board=uv.y*0.43+0.74*seed;
        let course=noise2(vec2f(plank,floor(board)));
        let cap=min(fract(board),1.0-fract(board));
        let near=min(fract(q),1.0-fract(q));
        let seam_width=clamp(footprint.x*2.0,0.005,0.056);
        let side=1.0-smoothstep(0.009,0.024+seam_width,near);
        let end=1.0-smoothstep(0.001,0.004+min(0.012,footprint.y*0.4),cap);
        let joint=max(side,end)*weight;
        let nail=length(vec2f((near-0.18)*0.25,(cap-0.025)/0.43));
        let pin=1.0-smoothstep(0.005,0.013,nail);
        let edge=exp(-near*23.0);
        let wear=relief(uv,footprint,vec2f(18,2));
        let value=(0.63+0.27*seed+0.21*course+0.26*bend.x+0.45*fibres.x+0.095*rings+0.18*wear.x)
                  *(1.0-0.60*knot*weight)*(1.0-0.78*joint)*(1.0-0.85*pin*weight);
        let slope=vec2f(0.068*fibres.y+0.037*cos(phase)*weight+sign(fract(q)-0.5)*edge*0.26*weight,
                         0.013*fibres.z+0.12*end*sign(fract(board)-0.5));
        return FinishSample(vec3f(1.0,0.92+0.16*seed,0.82+0.3*course)*max(0.04,value),
                            slope,0.084+0.114*wear.x+0.17*joint+0.12*knot-0.25*pin*weight);
    }
    if mode==2.0 {
        let slab=noise2(floor(uv));
        let clouds=relief(uv,footprint,vec2f(3.7));
        let sand=relief(uv,footprint,vec2f(32));
        let grit=relief(uv,footprint,vec2f(134));
        let pores=smoothstep(0.19,0.48,grit.x+0.27*sand.x);
        let edge=fract(uv)-0.5;
        let width=clamp(0.5*footprint,vec2f(0.002),vec2f(0.025));
        let fade=1.0-smoothstep(vec2f(0.014),vec2f(0.07),footprint);
        let mortar=smoothstep(vec2f(0.485)-width,vec2f(0.492)+width,abs(edge))*fade;
        let joint=max(mortar.x,mortar.y);
        let bevel=smoothstep(vec2f(0.466),vec2f(0.487),abs(edge))*fade*(1.0-mortar);
        let slope=sign(edge)*bevel*0.18-sand.yz*0.024+grit.yz*(0.029+0.075*pores);
        let vein=1.0-smoothstep(0.02,0.11,abs(0.23+clouds.x+0.12*sand.x+0.045*grit.x));
        let value=0.79+0.16*slab+0.155*clouds.x+0.21*sand.x+0.25*grit.x-0.37*pores-0.07*vein;
        return FinishSample(vec3f(mix(value,0.26+0.17*sand.x,joint)),slope,
                            0.08*clouds.x+0.07*grit.x+0.1*pores+0.11*joint);
    }
    if mode==3.0 {
        let bed=relief(uv,footprint,vec2f(1.6));
        let grains=relief(uv,footprint,vec2f(18));
        let grit=relief(uv,footprint,vec2f(92));
        // Grass and earth share the legacy Stone slot. Keep green tints
        // free of the wind-shaped sand profile.
        let mineral=1.0-smoothstep(0.01,0.10,color.g-color.r);
        let dry=select(0.42,1.0-frame.season.y,frame.solar.w>0.0)*mineral;
        let bend=relief(uv,footprint,vec2f(0.75,1.3));
        let phase=dot(uv,vec2f(8.0,31.0))+4.0*bed.x+0.4*grains.x+6.1*bend.x;
        let ripple=dry*(1.0-smoothstep(0.026,0.10,footprint.y));
        let ridge=(sin(phase)+0.26*sin(2.0*phase))*ripple;
        let grit_cell=uv*17.0;
        let fleck=noise2(floor(grit_cell));
        let stone=fract(grit_cell)-0.5;
        let chip=(1.0-smoothstep(0.09,0.23,length(stone*vec2f(1,1.43))))
            *smoothstep(0.87,0.995,fleck)*mineral*(1.0-smoothstep(0.005,0.02,max(footprint.x,footprint.y)));
        let value=0.84+0.31*bed.x+0.32*grains.x+0.55*grit.x+0.107*ridge-0.42*chip;
        let tint=mix(vec3f(1),vec3f(1.37,1.07,0.72),dry);
        let slope=-0.116*grains.yz-0.082*grit.yz-vec2f(0.035,0.14)*cos(phase)*ripple+stone*chip*2.8;
        return FinishSample(tint*value,slope,0.08*grains.x+0.052*dry);
    }
    if mode==4.0 {
        let wave=sin(uv.x*10.0+sin(uv.y*8.0))+cos(uv.y*12.0+cos(uv.x*6.0));
        return FinishSample(vec3f(0.78+0.14*wave+0.3*smoothstep(1.6,2.0,wave)),vec2f(0),0.0);
    }
    return FinishSample(textureSampleLevel(albedo_map,albedo_sampler,uv,0.0).rgb,vec2f(0),0.0);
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

// A sheared volume in hearth space. The opaque hit clips the integration,
// including in the reflected camera, so no billboard faces the observer.
fn flame_volume(point:vec3f,background:vec4f)->vec4f{
    let heat=frame.flame.w;
    if heat<0.035 || frame.options.z==0.0 {return background;}
    let eye=frame.camera_position_specular.xyz;
    let ray=point-eye;
    let axis=safe_unit(ray);
    let local=eye-frame.flame.xyz;
    let wind=flow(frame.flame.xyz);
    let tilt=wind*(0.105/(1.0+0.105*length(wind)));
    let size=sqrt(heat);
    let scale=vec3f(0.55+0.45*size,0.12+0.99*size,0.55+0.45*size);
    let lean=vec3f(tilt.x,0,tilt.y);
    let start=(local-lean*local.y)/scale;
    let dir=(axis-lean*axis.y)/scale;
    let inv=vec3f(1.0)/select(dir,vec3f(0.000001),abs(dir)<vec3f(0.000001));
    let a=(vec3f(-0.445,0,-0.445)-start)*inv;
    let b=(vec3f(0.445,1.08,0.445)-start)*inv;
    let lo=min(a,b);
    let hi=max(a,b);
    let near=max(0.0,max(lo.x,max(lo.y,lo.z)));
    let far=min(length(ray),min(hi.x,min(hi.y,hi.z)));
    if far<=near {return background;}
    let steps=clamp(ceil((far-near)*33.0),2.0,32.0);
    let ds=(far-near)/steps;
    let t=frame.weather.x;
    var trans=1.0;
    var light=vec3f(0);
    for(var i=0u;i<u32(steps);i++){
        let at=start+dir*(near+(f32(i)+0.5)*ds);
        let h=at.y;
        let radial=length(at.xz);
        if radial>0.435 {continue;}
        // Two moving projections warp the column. Finer streaks travel
        // upwards through it, breaking the luminous shell into tongues.
        let rise=3.3*h-3.1*t;
        let curl=vec2f(smooth_noise(vec2f(4.6*at.z+0.4*t,rise+at.x)),
                        smooth_noise(vec2f(4.2*at.x-0.7*t,rise+at.z+8.0)))-0.5;
        let p=at.xz+curl*(0.066+0.28*h);
        let coarse=smooth_noise(vec2f(9.0*p.x+3.1*p.y,rise*1.35-4.2*p.y));
        let fine=smooth_noise(vec2f(19.0*p.y-10.0*p.x,8.0*p.x+2.6*rise));
        let filament=smooth_noise(vec2f(27.0*p.x-4.1*p.y+2.3*coarse,4.2*rise+1.6*fine));
        // The base stays connected. Higher up, two curling lobes separate
        // and the small-scale flow tears fine ribbons off their edges.
        let fork=min(length(p-vec2f(0.107,0.038)),length(p+vec2f(0.098,0.021)));
        let width=mix(length(p),fork+0.026,smoothstep(0.12,0.61,h));
        let plume=0.59*coarse+0.41*fine;
        let edge=max(0.205-length(p)-1.1*h,0.295-0.334*h-width
                     +(plume-0.5)*(0.21+0.21*h)+(filament-0.5)*(0.043+0.083*h));
        let fade=(1.0-smoothstep(0.32,0.43,radial))*(1.0-smoothstep(0.86,1.08,h));
        let density=smoothstep(-0.014,0.021,edge)*fade;
        if density<0.001 {continue;}
        let coal=1.0-smoothstep(0.0,0.18,h);
        let core=clamp(0.14+3.9*edge-0.28*h+0.42*(fine-0.5)
                       +0.22*(filament-0.5)+0.17*coal,0.0,1.0);
        let amber=mix(vec3f(1.85,0.069,0.001),vec3f(2.8,0.68,0.018),smoothstep(0.0,0.45,core));
        let emission=mix(amber,vec3f(3.3,1.84,0.47),smoothstep(0.31,0.95,core));
        let absorb=1.0-exp(-density*ds*7.4);
        light+=trans*absorb*emission*(0.4+0.72*heat);
        trans*=1.0-absorb;
        if trans<0.012 {break;}
    }
    if trans==1.0 {return background;}
    var base=background.rgb;
    if frame.options.y==0.0 {base=pow(base,vec3f(2.2));}
    return output_rgb(base*trans+light);
}

// Composite just the portion of the optical field in front of this fragment.
// The two channels are reconstructed from the same moving gas parcels.
fn smoke_layer(point:vec3f,surface:vec4f)->vec4f{
    if frame.landscape.w==2.0 && frame.options.w==0.0{
        let d=distance(point,frame.camera_position_specular.xyz);
        let murk=frame.volume.y;
        let extinction=vec3f(0.73,0.22,0.135)+murk*vec3f(0.9,0.71,0.68);
        let trans=exp(-d*extinction);
        var base=surface.rgb;
        if frame.options.y==0.0{base=pow(base,vec3f(2.2));}
        let t=frame.weather.x;
        let q=(point.xz+point.y*vec2f(0.73,0.45))*10.0;
        let filaments=sin(q.x+t)+cos(q.y-t*1.25)+0.4*sin(dot(q,vec2f(0.51,0.87))+t*1.1);
        let bands=exp(-5.0*abs(filaments))*max(0.0,frame.light_direction_intensity.w*0.17);
        let scatter=mix(vec3f(0.016,0.23,0.27),vec3f(0.08,0.19,0.12),murk);
        return output_rgb(base*trans*(0.79+bands)+scatter*daylight()*(vec3f(1)-trans));
    }
    let background=flame_volume(point,surface);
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
        let uv=vec2f(at.x+0.7*at.z,at.y-1.3*frame.weather.x);
        let curl=smooth_noise(uv*5.2);
        let density=f.x*fade*(0.38+curl*0.98);
        let absorb=1.0-exp(-density*ds*3.2);
        let sun_depth=textureSampleLevel(plume,edge_sampler,sample_pos+sun*0.28/extent,0.0).r;
        let lit=exp(-2.2*sun_depth);
        let hot=f.y/f.x;
        let glow=vec3f(1.0,0.28,0.044)*frame.flame.w*pow(hot,3.0)/(0.52+at.y*at.y);
        let smoke=mix(vec3f(0.036,0.045,0.058),vec3f(0.31,0.34,0.38),lit*0.73)*daylight()+glow;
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
    let drift=flow(p);
    let tiny=vec2f(smooth_noise(p.xz*12.0-drift*t*0.27),smooth_noise(p.zx*17.0-drift.yx*t*0.22))-0.5;
    let ripple=wave*0.014+grad*1.6+tiny*min(0.055,length(drift)*0.006);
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
        let bubbles=0.46*smooth_noise(p.xz*86.0+wave*0.64)+0.54*smooth_noise(p.xz*14.0+grad*1.4);
        foam=smoothstep(0.035,0.69,state.a*(0.14+1.4*bubbles))*(0.33+0.67*smoothstep(0.24,0.67,bubbles));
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

// A point belongs to a mark only at the receiver elevation. Scorch marks
// can extend down to the adjacent floor. Disturb both colour and microsurface.
struct Weathering{
    tint:vec3f,
    slope:vec2f,
    rough:f32,
}
fn weathering(p:vec3f,n:vec3f,roughness:f32,tint:vec3f,mode:f32)->Weathering{
    var out=Weathering(tint,vec2f(0),roughness);
    if n.y<0.44 {return out;}
    for(var i=0u;i<frame.history.x;i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let kind=m.response.y;
        let soot=kind==3.0;
        if abs(delta.y)>select(0.018,0.42,soot) || (soot && delta.y>0.02){continue;}
        let q=delta.xz/m.origin.w;
        let d2=dot(q,q);
        if d2>=1.0 {continue;}
        let grit=smooth_noise(p.xz*53.0);
        let edge=0.76+0.38*smooth_noise(q*6.8);
        let r=sqrt(d2)/edge;
        let amount=m.response.x*(1.0-smoothstep(0.52,0.98,r));
        let axis=q/max(0.05,length(q));
        if kind==0.0 {
            let fibre=sin(74.0*q.y+9.0*q.x+grit*6.0);
            let scratch=amount*(0.39+0.61*smoothstep(-0.02,0.72,fibre));
            out.tint=mix(out.tint,vec3f(0.58,0.36,0.16),scratch);
            out.rough=mix(out.rough,0.96,scratch);
            out.slope+=vec2f(0.12,0.36)*scratch*fibre;
        }else if kind==1.0{
            let rim=exp(-92.0*(r-0.64)*(r-0.64));
            out.tint*=1.0-amount*0.68+0.38*m.response.x*rim;
            out.slope-=axis*(0.63*amount-0.36*rim*m.response.x);
            out.rough=mix(out.rough,0.89,amount);
        }else if kind==2.0{
            let a=atan2(q.y,q.x+0.00001);
            let rays=abs(sin(a*5.0+2.7*smooth_noise(q*5.0)+0.32*grit))*r;
            let cracks=1.0-smoothstep(0.016,0.067,rays);
            let chips=smoothstep(0.27,0.76,grit)*(1.0-smoothstep(0.21,0.68,r));
            out.tint=mix(out.tint,vec3f(0.024,0.019,0.017),min(1.0,amount*(cracks+chips)));
            out.rough=mix(out.rough,0.98,amount);
            out.slope+=axis*amount*(chips-cracks)*0.43;
        }else if soot {
            let scorch=amount*(0.71+0.29*grit);
            let charred=mix(vec3f(0.014,0.009,0.007),vec3f(0.16,0.047,0.013),r);
            out.tint=mix(out.tint,charred,scorch*select(0.74,1.0,mode==1.0));
            out.rough=mix(out.rough,0.95,scorch);
        }else if kind==4.0{
            out.tint*=1.0-0.41*amount;
            out.rough=mix(out.rough,0.13,amount);
        }else{
            out.tint=mix(out.tint,vec3f(0.64,0.39,0.15)*(0.72+grit*0.48),amount);
            out.rough=mix(out.rough,0.97,amount);
        }
    }
    for(var i=frame.history.x;i<frame.history.x+frame.history.y;i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let size=vec2f(m.origin.w,m.response.x);
        let tag=floor(m.response.w*0.5);
        let opacity=m.response.w-2.0*tag;
        if tag==0.0 {
            if delta.y>0.004 || delta.y < -0.75 {continue;}
            let edge=max(abs(delta.xz)-size,vec2f(0));
            let dist=dot(edge,edge)+delta.y*delta.y;
            let falloff=0.1+min(0.27,size.x+size.y)*0.43;
            out.tint*=1.0-opacity*(1.0-smoothstep(0.0,falloff*falloff*2.7,dist));
            continue;
        }
        if abs(delta.y)>0.018 || dot(delta.xz,delta.xz)>dot(size,size){continue;}
        let forward=m.response.yz;
        let side=vec2f(-forward.y,forward.x);
        let q=vec2f(dot(delta.xz,side),dot(delta.xz,forward))/size;
        // Two rounded pads, a narrow arch, and a broken chevron tread.
        let toe=length(vec2f(q.x,(q.y-0.35)*1.43));
        let heel=length(vec2f(q.x*1.14,(q.y+0.58)*2.25));
        let outer=min(toe,heel);
        let sole=1.0-smoothstep(0.81,1.01,outer);
        let ridges=sin(q.y*24.0-abs(q.x)*3.9);
        let tread=0.67+0.33*smoothstep(-0.15,0.44,ridges);
        let imprint=opacity*sole*tread;
        let rim=opacity*(1.0-smoothstep(0.0,0.2,abs(outer-0.93)));
        out.tint*=1.0-imprint*select(0.72,0.48,tag==3.0)+rim*0.24;
        out.slope+=(-q.x*side*(0.56*rim)+forward*0.26*ridges*imprint);
        if tag==2.0 {out.rough=mix(out.rough,0.12,imprint);}
    }
    return out;
}

fn shade_surface(input:VertexOutput,span:vec3f) -> vec4f {
    var n=safe_unit(input.world_normal);
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let v=safe_unit(frame.camera_position_specular.xyz-input.world_position);
    let p=input.local*input.surface.x;
    let mode=input.surface.w;
    let w=abs(input.local_normal);
    var uv=p.xy;
    var footprint=span.xy;
    var tangent=input.basis_x;
    var bitangent=input.basis_y;
    if w.y>=max(w.x,w.z){
        if mode==1.0 {
            uv=p.zx;
            footprint=span.zx;
            tangent=input.basis_z;
            bitangent=input.basis_x;
        }else{
            uv=p.xz;
            footprint=span.xz;
            bitangent=input.basis_z;
        }
    }else if w.x>w.z{
        uv=p.zy;
        footprint=span.zy;
        tangent=input.basis_z;
    }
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
    let finish=pattern(uv,footprint,mode,input.surface.z,input.color.rgb);
    var micro=clamp(input.surface.y+finish.rough_delta,0.08,1.0);
    var slope=finish.slope;
    if mode==5.0 && frame.landscape.z>0.0{
        let detail=textureSampleLevel(detail_map,albedo_sampler,uv,0.0).rgb;
        slope=clamp((detail.rg*255.0-128.0)/127.0,vec2f(-1),vec2f(1));
        micro=clamp(micro*detail.b,0.08,1.0);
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
    var base = input.color.rgb*finish.tint;
    if mode==1.0 || mode==3.0 {
        base*=mix(vec3f(1),vec3f(0.73,0.66,0.58),wet);
    }
    if frame.season.z>0.0 && n.y>0.23 && frame.film_grid.w>0.0 {
        let cell=vec2i(floor((input.world_position.xz-frame.film_grid.xy)*frame.film_grid.z));
        if all(cell>=vec2i(0)) && all(cell<vec2i(textureDimensions(rain_film))) {
            let height=dot(textureLoad(rain_film,cell,0).rg,vec2f(256,1))*(255.0/128.0);
            if input.world_position.y>=height-0.012 {
                base=mix(base,vec3f(0.86,0.92,1),frame.season.z*smoothstep(0.23,0.89,n.y));
            }
        }
    }
    if frame.history.x+frame.history.y>0u {
        let worn=weathering(input.world_position,n,micro,base,mode);
        base=worn.tint;
        micro=worn.rough;
        n=safe_unit(n+vec3f(worn.slope.x,0,worn.slope.y));
    }
    let h = safe_unit(l+v);
    let nv = clamp(dot(n,v),0.0001,1.0);
    let nl = clamp(dot(n,l),0.0,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(v,h),0.0,1.0);
    let rough = mix(micro,max(0.085,micro*0.24),wet);
    let metal = input.surface.z;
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
        if metal>0.54 {
            let ray=reflect(-v,n);
            let sheen=sky_color(ray);
            let horizon=smoothstep(-0.19,0.11,ray.y);
            let broad=mix(vec3f(0.084,0.053,0.039),vec3f(0.45,0.61,0.77),horizon)*daylight();
            let shine=mix(sheen,broad,smoothstep(0.12,0.54,rough));
            let edge=pow(1.0-nv,3.8);
            rgb=rgb*0.69+shine*mix(base,vec3f(1),edge)*(0.98-0.63*rough);
        } else if rough<0.25 && input.surface.w==0.0 {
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
    // Take derivatives in uniform control flow, ahead of any discard.
    let span=fwidth(input.local)*input.surface.x;
    if frame.options.w<0.0 {
        if input.surface.w==6.0 || input.surface.w==7.0 { discard; }
        let uv=water_uv(pool_uv(input.world_position.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if input.world_position.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
        if input.surface.y>0.0 {return shade_surface(input,span);}
    }
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<=frame.weather.w+0.0001){discard;}
    if input.surface.w==7.0 {return through_gas(input.world_position,output_rgb(sky_color(safe_unit(input.world_position-frame.camera_position_specular.xyz))));}
    if input.surface.w==6.0 {return through_gas(input.world_position,shade_pool(input));}
    if input.surface.y > 0.0 {return through_gas(input.world_position,shade_surface(input,span));}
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
