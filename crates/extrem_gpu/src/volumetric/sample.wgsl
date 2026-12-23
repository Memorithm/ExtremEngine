// Sampling of the participating media by every shaded mesh, appended to the
// forward source after common.wgsl. Everything returns its input unchanged
// while the uniform block is zero.
@group(0) @binding(21) var<uniform> media:VolumetricFrame;
// Every map of the media in one buffer, four half floats per texel: the mesh
// pipelines have no sampled texture left within the portable limit. The
// environment map comes first, then the shadow, the cloud view and the fog.
@group(0) @binding(22) var<storage,read> media_store:array<vec2u>;
const MEDIA_SKY_SIDE:u32=256u;
const MEDIA_SHADOW_SIDE:u32=512u;

// Value of a finite half float in the low bits.
fn media_half(bits:u32)->f32{
    let size=bits&0x7fffu;
    // Rebias the exponent; subnormal values are multiples of 2^-24.
    let value=select(bitcast<f32>((size<<13u)+0x38000000u),f32(size)*5.9604645e-8,size<0x400u);
    return select(value,-value,(bits&0x8000u)!=0u);
}
fn media_texel(index:u32)->vec4f{
    let t=media_store[index];
    return vec4f(media_half(t.x),media_half(t.x>>16u),media_half(t.y),media_half(t.y>>16u));
}
// Bilinear lookup clamped to the edges of a map.
fn media_map(first:u32,pitch:u32,size:vec2f,uv:vec2f)->vec4f{
    let p=clamp(uv*size-0.5,vec2f(0.0),size-1.0);
    let i=vec2u(p);
    let j=min(i+1u,vec2u(size)-1u);
    let f=p-vec2f(i);
    let near=first+i.y*pitch;
    let far=first+j.y*pitch;
    return mix(mix(media_texel(near+i.x),media_texel(near+j.x),f.x),
               mix(media_texel(far+i.x),media_texel(far+j.x),f.x),f.y);
}
fn media_cloud_view(uv:vec2f,layer:u32)->vec4f{
    let pitch=u32(media.store.y);
    let first=u32(media.store.x)+layer*pitch*u32(media.store_view.y);
    return media_map(first,pitch,media.store_view.xy,uv);
}

fn media_main_camera()->bool{return frame.options.w==0.0 && media.grid.z>0.0;}

// Fraction of sunlight crossing the clouds above a world position.
fn cloud_shadow(p:vec3f)->f32{
    if media.cloud_shadow.w<=0.0 {return 1.0;}
    let q=p*media.eye.w;
    let rise=media.cloud.x-(q.y+media.sun.w);
    if rise< -media.cloud.y {return 1.0;}
    let at=q.xz+media.sun.xz*(max(rise,0.0)/max(media.sun.y,0.05));
    let local=(at-media.cloud_shadow.xy)/media.cloud_shadow.z;
    let s=media_map(MEDIA_SKY_SIDE*MEDIA_SKY_SIDE,MEDIA_SHADOW_SIDE,vec2f(f32(MEDIA_SHADOW_SIDE)),local*0.5+0.5).r;
    let edge=smoothstep(0.85,1.0,max(abs(local.x),abs(local.y)));
    let lit=mix(s,media.cloud_light.y,edge);
    // Inside the layer the light has only part of the clouds left to cross.
    return mix(lit,1.0,clamp(-rise/media.cloud.y,0.0,1.0));
}

// Sunlight left by the clouds and the fog above a surface.
fn media_sun(p:vec3f)->f32{
    var lit=cloud_shadow(p);
    if media.sun_light.w>0.0 {lit*=exp(-fog_sun_depth(media,p.y*media.eye.w));}
    return lit;
}

fn media_uv(p:vec3f)->vec2f{
    let clip=media.view_projection*vec4f(p,1.0);
    return clamp(clip.xy/max(clip.w,1e-6)*vec2f(0.5,-0.5)+0.5,vec2f(0.0),vec2f(1.0));
}

// Quadratic B-spline across the froxel columns, linear along the ray: narrow
// beams keep smooth edges at a resolution far below the image's.
fn media_fog_at(uv:vec2f,w:f32)->vec4f{
    let size=media.grid.xyz;
    let p=uv*size.xy;
    let cell=min(floor(p),size.xy-1.0);
    let f=p-cell;
    let low=0.5*(1.0-f)*(1.0-f);
    let high=0.5*f*f;
    let wx=vec3f(low.x,1.0-low.x-high.x,high.x);
    let wy=vec3f(low.y,1.0-low.y-high.y,high.y);
    let depth=clamp(w*size.z-0.5,0.0,size.z-1.0);
    let slice=u32(depth);
    let next=min(slice+1u,u32(size.z)-1u);
    let pitch=u32(media.store.w);
    let layer=pitch*u32(size.y);
    let first=u32(media.store.z);
    var sum=vec4f(0.0);
    for(var y=0;y<3;y+=1){
        let row=u32(clamp(cell.y+f32(y)-1.0,0.0,size.y-1.0))*pitch;
        for(var x=0;x<3;x+=1){
            let at=first+row+u32(clamp(cell.x+f32(x)-1.0,0.0,size.x-1.0));
            sum+=wx[x]*wy[y]*mix(media_texel(at+slice*layer),media_texel(at+next*layer),fract(depth));
        }
    }
    return sum;
}

// Fog between the eye and a point `span` metres along the ray.
fn media_fog_layer(uv:vec2f,ray:vec3f,span:f32,c:vec3f)->vec3f{
    if media.sun_light.w<=0.0 {return c;}
    let height=frame.camera_position_specular.y*media.eye.w;
    if !media_main_camera() {
        let layer=fog_analytic(media,height,ray,span,media.cloud_light.y);
        return c*layer.a+layer.rgb;
    }
    let range=media.fog.w;
    var out=c;
    if span>range {
        let far=fog_analytic(media,height+ray.y*range,ray,span-range,media.cloud_light.y);
        out=out*far.a+far.rgb;
    }
    // Slice k ends at range·(k/n)², stored at its texel centre.
    let n=media.grid.z;
    let k=n*sqrt(clamp(span/range,0.0,1.0));
    let near=media_fog_at(uv,(max(k,1.0)-0.5)/n);
    let start=clamp(k,0.0,1.0);
    return out*mix(1.0,near.a,start)+near.rgb*start;
}

// Clouds and fog in front of a surface, seen from the current camera.
fn media_surface(p:vec3f,c:vec3f)->vec3f{
    if media.sun_light.w<=0.0 && media.ambient.w<=0.0 {return c;}
    let delta=p-frame.camera_position_specular.xyz;
    let units=length(delta);
    if units<=0.0 {return c;}
    let span=units*media.eye.w;
    let uv=media_uv(p);
    var out=c;
    if media.ambient.w>0.0 && media_main_camera() {
        let far=media_cloud_view(uv,1u).r*1000.0;
        let behind=smoothstep(0.85,1.15,span/max(far,1.0));
        if behind>0.0 {
            let cloud=media_cloud_view(uv,0u);
            out=mix(out,out*cloud.a+cloud.rgb,behind);
        }
    }
    return media_fog_layer(uv,delta/units,span,out);
}

// Clouds and fog over the sky in any direction, from the environment map.
fn media_environment(dir:vec3f,c:vec3f)->vec3f{
    if media.ground.w<=0.0 {return c;}
    let layer=media_map(0u,MEDIA_SKY_SIDE,vec2f(f32(MEDIA_SKY_SIDE)),octa_uv(dir));
    return c*layer.a+layer.rgb;
}

const FOG_HORIZON:f32=60000.0;

// The sky dome of the main camera at full detail; other cameras read the map.
fn media_dome(p:vec3f,dir:vec3f)->vec3f{
    if !physical_sky_enabled() {
        // The authored sky keeps its own cloud deck and only receives the fog.
        let c=sky_color(dir);
        if media.sun_light.w<=0.0 {return c;}
        return media_fog_layer(media_uv(p),dir,FOG_HORIZON,c);
    }
    if !media_main_camera() {return sky_color(dir);}
    var c=physical_sky(dir,1./max(128.,frame.viewport.y));
    let uv=media_uv(p);
    if media.ambient.w>0.0 {
        let cloud=media_cloud_view(uv,0u);
        c=c*cloud.a+cloud.rgb;
    }
    return media_fog_layer(uv,dir,FOG_HORIZON,c);
}
