// Sampling of the participating media by every shaded mesh, appended to the
// forward source after common.wgsl. Everything returns its input unchanged
// while the uniform block is zero.
@group(0) @binding(21) var<uniform> media:VolumetricFrame;
@group(0) @binding(22) var media_fog:texture_3d<f32>;
@group(0) @binding(23) var media_clouds:texture_2d_array<f32>;
@group(0) @binding(24) var media_sky:texture_2d<f32>;
@group(0) @binding(25) var media_shadow:texture_2d<f32>;
@group(0) @binding(26) var media_linear:sampler;

fn media_main_camera()->bool{return frame.options.w==0.0 && media.grid.z>0.0;}

// Fraction of sunlight crossing the clouds above a world position.
fn cloud_shadow(p:vec3f)->f32{
    if media.cloud_shadow.w<=0.0 {return 1.0;}
    let q=p*media.eye.w;
    let rise=media.cloud.x-(q.y+media.sun.w);
    if rise< -media.cloud.y {return 1.0;}
    let at=q.xz+media.sun.xz*(max(rise,0.0)/max(media.sun.y,0.05));
    let local=(at-media.cloud_shadow.xy)/media.cloud_shadow.z;
    let s=textureSampleLevel(media_shadow,media_linear,local*0.5+0.5,0.0).r;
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
    let size=media.grid.xy;
    let p=uv*size;
    let i=floor(p);
    let f=p-i;
    // Two linear taps per axis carry the three spline weights.
    let a=0.5*(1.0-f)*(1.0-f);
    let b=0.5*f*f;
    let c=1.0-a-b;
    let low=a+0.5*c;
    let high=1.0-low;
    let p0=(i+0.5-a/low)/size;
    let p1=(i+0.5+b/high)/size;
    return (textureSampleLevel(media_fog,media_linear,vec3f(p0.x,p0.y,w),0.0)*low.x
           +textureSampleLevel(media_fog,media_linear,vec3f(p1.x,p0.y,w),0.0)*high.x)*low.y
          +(textureSampleLevel(media_fog,media_linear,vec3f(p0.x,p1.y,w),0.0)*low.x
           +textureSampleLevel(media_fog,media_linear,vec3f(p1.x,p1.y,w),0.0)*high.x)*high.y;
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
        let far=textureSampleLevel(media_clouds,media_linear,uv,1,0.0).r*1000.0;
        let behind=smoothstep(0.85,1.15,span/max(far,1.0));
        if behind>0.0 {
            let cloud=textureSampleLevel(media_clouds,media_linear,uv,0,0.0);
            out=mix(out,out*cloud.a+cloud.rgb,behind);
        }
    }
    return media_fog_layer(uv,delta/units,span,out);
}

// Clouds and fog over the sky in any direction, from the environment map.
fn media_environment(dir:vec3f,c:vec3f)->vec3f{
    if media.ground.w<=0.0 {return c;}
    let layer=textureSampleLevel(media_sky,media_linear,octa_uv(dir),0.0);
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
        let cloud=textureSampleLevel(media_clouds,media_linear,uv,0,0.0);
        c=c*cloud.a+cloud.rgb;
    }
    return media_fog_layer(uv,dir,FOG_HORIZON,c);
}
