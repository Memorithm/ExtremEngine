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
