@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var albedo_map: texture_2d<f32>;
@group(1) @binding(2) var albedo_sampler: sampler;

@group(1) @binding(4) var sun_flux:texture_2d<f32>;
@group(1) @binding(5) var detail_map:texture_2d<f32>;
@group(1) @binding(6) var measured:texture_2d_array<f32>;
@group(1) @binding(7) var transport:texture_2d<f32>;

struct SunVertex {
    @builtin(position) pos:vec4f,
    @location(0) diffuse:vec3f,
    @location(1) normal:vec3f,
    @location(2) elevation:f32,
    @location(3) burn:f32,
}
@vertex
fn vs_sun(@location(0) position:vec3f,@location(1) color:vec3f,@location(2) normal:vec3f,
          @location(3) a:vec4f,@location(4) b:vec4f,
          @location(5) c:vec4f,@location(6) d:vec4f,
          @location(7) tint:vec4f,@location(8) surface:vec4f)->SunVertex{
    if surface.y==0.0 || surface.w==6.0 || surface.w==7.0{
        return SunVertex(vec4f(0,0,2,1),vec3f(0),vec3f(0,1,0),0.0,0.0);
    }
    var world=mat4x4f(a,b,c,d)*vec4f(position,1);
    if surface.w==8.0{world+=vec4f(wind_at(world.xyz,position.y,length(b.xyz)),0);}
    let cof=mat3x3f(cross(b.xyz,c.xyz),cross(c.xyz,a.xyz),cross(a.xyz,b.xyz));
    let n=cof*normal*sign(dot(a.xyz,cof[0]));
    return SunVertex(frame.sun*world,tint.rgb*color*(1.0-surface.z),n,world.y,select(0.,consumed(d.xyz,position,color),surface.w==8.));
}
fn oct_sign(v:vec2f)->vec2f{return select(vec2f(-1),vec2f(1),v>=vec2f(0));}
@fragment
fn fs_sun(f:SunVertex)->@location(0) vec4f{
    if f.burn>2.8 {discard;}
    // Keep opaque depth even for surfaces that should not emit into air.
    if frame.landscape.x==0.0 || (frame.landscape.w>0.0 && f.elevation<frame.weather.w){return vec4f(0);}
    let n=safe_unit(f.normal);
    var oct=n.xy/max(dot(abs(n),vec3f(1)),0.00001);
    if n.z<0.0 {oct=(1.0-abs(oct.yx))*oct_sign(oct);}
    let code=round((oct*0.5+0.5)*15.0);
    return vec4f(f.diffuse,(code.x+16.0*code.y)/255.0);
}

const DISK=array<vec2f,12>(
    vec2f(0.20,0.05),vec2f(-0.25,0.25),vec2f(0.03,-0.46),vec2f(0.33,0.42),
    vec2f(-0.60,-0.10),vec2f(0.56,-0.36),vec2f(-0.19,0.70),vec2f(-0.36,-0.69),
    vec2f(0.80,0.29),vec2f(-0.83,0.34),vec2f(0.41,-0.86),vec2f(0.34,0.92)
);

// Reconstruct the displacement to each sun-visible patch in world space.
// Collect both primary and re-reflected patch radiance. Only the front depth layer is known.
fn bounce_light(point:vec3f,n:vec3f)->vec3f{
    if frame.landscape.x==0.0 || frame.options.x==0.0 {return vec3f(0);}
    let rows=transpose(frame.sun);
    let axes=mat3x3f(rows[0].xyz,rows[1].xyz,rows[2].xyz);
    let lens=vec3f(length(axes[0]),length(axes[1]),length(axes[2]));
    let basis=mat3x3f(axes[0]/lens.x,axes[1]/lens.y,axes[2]/lens.z);
    let pos=frame.sun*vec4f(point,1);
    let size=vec2i(textureDimensions(shadow_map));
    var sum=vec3f(0);
    for(var i=0u;i<12u;i++){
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
        let path=textureLoad(transport,at/4,0);
        let match_depth=1.-smoothstep(.06,.24,abs(path.a-d)/lens.z);
        let mid=vec2i(((uv+pos.xy*vec2f(.5,-.5)+.5)*.5)*vec2f(size));
        if all(mid>=vec2i(0)) && all(mid<size) && textureLoad(shadow_map,mid,0)+.07*lens.z<(d+pos.z)*.5 {continue;}
        sum+=path.rgb*match_depth*attenuation*(1.0-smoothstep(1.0,3.24,r2));
    }
    return min(sum*.12,vec3f(.68));
}

fn visibility(point: vec3f, nl: f32) -> f32 {
    return shadow_visibility(point, nl) * media_sun(point);
}

// Sunlight left by the shadow maps alone, 1 on surfaces facing away.
fn shadow_visibility(point: vec3f, nl: f32) -> f32 {
    var lit = 1.0;
    if (frame.options.x != 0.0) & (nl > 0.0) {
        // Share of the scene-fitted map, alone or past the cascades.
        var fitted = 1.0;
        var contact = 1.0;
        lit = 0.0;
        if cascades.eye.w > 0.0 {
            contact = contact_visibility(point);
            let near = cascade_visibility(point, nl);
            lit = near.x;
            fitted = near.y;
        }
        if fitted > 0.0 { lit = mix(lit, fitted_visibility(point, nl), fitted); }
        lit *= contact;
    }
    return lit;
}

// Scene-fitted sun map, also used beyond the last cascade.
fn fitted_visibility(point: vec3f, nl: f32) -> f32 {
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

// Cascaded sun shadows (opt-in). eye.w is the cascade count, 0 when off.
struct Cascades {
    matrices:array<mat4x4f,4>,
    splits:vec4f, // far view depth of each cascade
    texel:vec4f, // world size of one texel
    eye:vec4f, // eye, count
    forward:vec4f, // unit view direction, cross-fade fraction
    params:vec4f, // tan(light angular radius), depth span, resolution, penumbra reach
    contact:vec4f, // length, thickness, steps, enabled
    screen:vec4f, // width, height, row pitch of contact_depth
}
@group(1) @binding(12) var<uniform> cascades:Cascades;
@group(1) @binding(13) var cascade_map:texture_depth_2d_array;
@group(1) @binding(14) var cascade_compare:sampler_comparison;
@group(1) @binding(15) var<storage,read> contact_depth:array<f32>;
@group(0) @binding(15) var<uniform> caster:mat4x4f;

@vertex
fn vs_cascade(@location(0) position:vec3f,@location(1) color:vec3f,@location(2) normal:vec3f,
          @location(3) a:vec4f,@location(4) b:vec4f,
          @location(5) c:vec4f,@location(6) d:vec4f,
          @location(7) tint:vec4f,@location(8) surface:vec4f)->SunVertex{
    if surface.y==0.0 || surface.w==6.0 || surface.w==7.0{
        return SunVertex(vec4f(0,0,2,1),vec3f(0),vec3f(0,1,0),0.0,0.0);
    }
    var world=mat4x4f(a,b,c,d)*vec4f(position,1);
    if surface.w==8.0{world+=vec4f(wind_at(world.xyz,position.y,length(b.xyz)),0);}
    return SunVertex(caster*world,vec3f(0),vec3f(0,1,0),world.y,select(0.,consumed(d.xyz,position,color),surface.w==8.));
}
@fragment
fn fs_cascade(f:SunVertex){
    if f.burn>2.8 {discard;}
}

const POISSON=array<vec2f,16>(
    vec2f(-0.942,-0.399),vec2f(0.946,-0.769),vec2f(-0.094,-0.929),vec2f(0.345,0.294),
    vec2f(-0.916,0.458),vec2f(-0.815,-0.879),vec2f(-0.383,0.277),vec2f(0.975,0.756),
    vec2f(0.443,-0.975),vec2f(0.537,-0.474),vec2f(-0.265,-0.419),vec2f(0.792,0.191),
    vec2f(-0.242,0.997),vec2f(-0.814,0.914),vec2f(0.200,0.786),vec2f(0.144,-0.141)
);

// Per-pixel rotation that decorrelates neighbouring filter patterns.
fn shadow_rotation(point:vec3f)->mat2x2f{
    let clip=frame.view_projection*vec4f(point,1);
    let pixel=floor((clip.xy/max(clip.w,1e-6)*vec2f(0.5,-0.5)+0.5)*cascades.screen.xy);
    let angle=6.2831853*fract(52.9829189*fract(dot(pixel,vec2f(0.06711056,0.00583715))));
    let cs=vec2f(cos(angle),sin(angle));
    return mat2x2f(cs.x,cs.y,-cs.y,cs.x);
}

// Percentage-closer soft shadow in one cascade. The blocker search covers the
// area from which the light disc can be hidden within the penumbra reach.
fn cascade_sample(i:i32,point:vec3f,nl:f32,spin:mat2x2f)->f32{
    let pos=cascades.matrices[i]*vec4f(point,1);
    let uv=pos.xy*vec2f(0.5,-0.5)+0.5;
    let texel=cascades.texel[i];
    let span=cascades.params.y;
    let res=cascades.params.z;
    let slope=min(sqrt(max(1.0-nl*nl,0.0))/max(nl,0.05),8.0);
    let z=pos.z-texel*(1.0+1.5*slope)/span;
    let tangent=cascades.params.x;
    let search=clamp(tangent*cascades.params.w/texel,1.5,24.0)/res;
    var blockers=0.0;
    var found=0.0;
    let dims=vec2f(res);
    for(var k=0;k<16;k++){
        let at=clamp(vec2i((uv+spin*POISSON[k]*search)*dims),vec2i(0),vec2i(dims)-1);
        let d=textureLoad(cascade_map,at,i,0);
        if d<z {blockers+=d;found+=1.0;}
    }
    if found==0.0 {return 1.0;}
    let distance=(z-blockers/found)*span;
    let radius=clamp(2.0*tangent*distance/texel,1.0,24.0)/res;
    var lit=0.0;
    for(var k=0;k<16;k++){
        lit+=textureSampleCompareLevel(cascade_map,cascade_compare,uv+spin*POISSON[k]*radius,i,z);
    }
    return lit/16.0;
}

// March towards the sun through the prepass depth of the main camera.
fn contact_visibility(point:vec3f)->f32{
    if cascades.contact.w==0.0 || frame.options.w!=0.0 {return 1.0;}
    let l=normalize(frame.light_direction_intensity.xyz);
    let steps=i32(cascades.contact.z);
    let size=cascades.screen.xy;
    let pitch=u32(cascades.screen.z);
    let length=cascades.contact.x;
    let thickness=cascades.contact.y;
    let jitter=fract(52.9829189*fract(dot(floor(point.xz*977.0),vec2f(0.06711056,0.00583715))));
    for(var s=1;s<=steps;s++){
        let p=point+l*length*(f32(s)-jitter)/f32(steps);
        let clip=frame.view_projection*vec4f(p,1);
        if clip.w<=0.0 {break;}
        let ndc=clip.xyz/clip.w;
        let uv=ndc.xy*vec2f(0.5,-0.5)+0.5;
        if any(uv<vec2f(0)) || any(uv>=vec2f(1)) {break;}
        let px=vec2u(uv*size);
        let scene=contact_depth[px.y*pitch+px.x];
        // Depth step for the thickness behind the scene surface, locally linear.
        let toward=normalize(p-cascades.eye.xyz);
        let q=frame.view_projection*vec4f(p-toward*thickness,1);
        let window=ndc.z-q.z/max(q.w,1e-6);
        let ahead=ndc.z-scene;
        if ahead>window*0.02 && ahead<window {
            let edge=min(min(uv.x,1.0-uv.x),min(uv.y,1.0-uv.y));
            return 1.0-smoothstep(0.0,0.05,edge)*(1.0-f32(s)/f32(steps+1));
        }
    }
    return 1.0;
}

// Light through the cascades (x) and the share of the scene-fitted map still
// to blend over it (y): the end of the last cascade fades into that map.
fn cascade_visibility(point:vec3f,nl:f32)->vec2f{
    let depth=dot(point-cascades.eye.xyz,cascades.forward.xyz);
    let count=i32(cascades.eye.w);
    var lit=0.0;
    var fade=1.0;
    if depth<cascades.splits[count-1] {
        var i=0;
        for(;i<count-1;i++){
            if depth<cascades.splits[i] {break;}
        }
        let spin=shadow_rotation(point);
        let start=select(0.0,cascades.splits[max(i,1)-1],i>0);
        let band=cascades.forward.w*(cascades.splits[i]-start);
        fade=select(0.0,smoothstep(cascades.splits[i]-band,cascades.splits[i],depth),band>0.0);
        lit=cascade_sample(i,point,nl,spin);
        if (fade>0.0) & (i+1<count) {
            lit=mix(lit,cascade_sample(min(i+1,3),point,nl,spin),fade);
            fade=0.0;
        }
    }
    return vec2f(lit,fade);
}

struct SurfaceAtlas {
    legacy: vec4u,
    options: vec4u,
};
@group(1) @binding(17) var<uniform> surface_atlas: SurfaceAtlas;

// Material tiles have a wrapped one-pixel border. Keep the hardware's
// original linear filtering without crossing neighboring atlas tiles.
fn atlas_uv(uv: vec2f, mode: f32, legacy: vec2u, dims: vec2u) -> vec2f {
    let origin=vec2f((mode-9.0)*130.0, f32(legacy.y)+2.0);
    let tile=(origin+vec2f(1.0)+fract(uv)*128.0)/vec2f(dims);
    let whole=(vec2f(1.0)+fract(uv)*vec2f(legacy))/vec2f(dims);
    return select(select(whole,tile,(mode>=9.0) & (mode<=16.0)),uv,surface_atlas.options.x==0u);
}
