// Cloud passes, appended to sky/common.wgsl and volumetric/common.wgsl:
// the tileable noise volume, the main camera view, the environment map read
// by reflections and image-based lighting, and the shadow map.
@group(0) @binding(0) var<uniform> media:VolumetricFrame;
@group(0) @binding(1) var<uniform> air:SkyUniforms;
@group(0) @binding(2) var air_transmittance:texture_2d<f32>;
@group(0) @binding(3) var air_aerial:texture_3d<f32>;
@group(0) @binding(4) var air_clamp:sampler;
@group(0) @binding(5) var cloud_noise:texture_3d<f32>;
@group(0) @binding(6) var cloud_repeat:sampler;
@group(0) @binding(7) var noise_out:texture_storage_3d<rgba8unorm,write>;
@group(0) @binding(8) var layer_out:texture_storage_2d_array<rgba16float,write>;
@group(0) @binding(9) var map_out:texture_storage_2d<rgba16float,write>;

fn lattice(p:vec3f,period:f32)->vec3f{
    let q=vec3u(vec3i(p-floor(p/period)*period));
    var h=q*vec3u(1597334673u,3812015801u,2798796415u);
    let n=(h.x^h.y^h.z);
    h=vec3u(n)*vec3u(1597334673u,3812015801u,2798796415u);
    h=(h^(h>>vec3u(15u)))*vec3u(2246822519u);
    h=h^(h>>vec3u(13u));
    return vec3f(h)*2.3283064e-10;
}
// Inverted distance to the nearest feature point: rounded billows.
fn cellular(p:vec3f,period:f32)->f32{
    let i=floor(p);
    let f=p-i;
    var d=1.0;
    for(var x=-1;x<=1;x++){for(var y=-1;y<=1;y++){for(var z=-1;z<=1;z++){
        let o=vec3f(f32(x),f32(y),f32(z));
        let r=o+lattice(i+o,period)-f;
        d=min(d,dot(r,r));
    }}}
    return 1.0-sqrt(d);
}
fn gradient(p:vec3f,period:f32)->f32{
    let i=floor(p);
    let f=p-i;
    let t=f*f*f*(f*(f*6.0-15.0)+10.0);
    var sum=0.0;
    for(var k=0u;k<8u;k++){
        let o=vec3f(f32(k&1u),f32((k>>1u)&1u),f32(k>>2u));
        let g=lattice(i+o,period)*2.0-1.0;
        let w=mix(1.0-t,t,o);
        sum+=w.x*w.y*w.z*dot(g,f-o);
    }
    return sum;
}

// R: coherent billowed base shape. GBA: billows at rising frequencies.
@compute @workgroup_size(4,4,4)
fn build_noise(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(noise_out);
    if any(id>=size) {return;}
    let p=(vec3f(id)+0.5)/vec3f(size);
    var smooth_part=0.0;
    var gain=0.5;
    var rate=4.0;
    for(var i=0;i<4;i++){
        smooth_part+=gain*gradient(p*rate,rate);
        gain*=0.5;
        rate*=2.0;
    }
    let a=cellular(p*6.0,6.0);
    let b=cellular(p*12.0,12.0);
    let c=cellular(p*24.0,24.0);
    let billow=a*0.625+b*0.25+c*0.125;
    let base=clamp(0.5+0.75*smooth_part+0.55*(billow-0.45),0.0,1.0);
    textureStore(noise_out,id,vec4f(base,a,b,c));
}

fn cloud_height(altitude:f32)->f32{return (altitude-media.cloud.x)/media.cloud.y;}

// Extinction (1/m) at ground coordinates `at` and relative height h.
fn cloud_extinction(at:vec2f,h:f32,fine:bool)->f32{return cloud_sample(at,h,fine).x;}
// The same, with the column's relative thickness for diffuse light.
fn cloud_sample(at:vec2f,h:f32,fine:bool)->vec2f{
    if h<=0.0 || h>=1.0 {return vec2f(0.0);}
    let rate=media.cloud_shape.x;
    let q=vec3f(at.x-media.cloud_march.x,h*media.cloud.y,at.y-media.cloud_march.y)*rate;
    // Large-scale variation at an unrelated period hides the tiling.
    let wide=textureSampleLevel(cloud_noise,cloud_repeat,vec3f(q.x*0.137+0.31,0.37,q.z*0.137+0.73),0.0).r;
    let n=textureSampleLevel(cloud_noise,cloud_repeat,q,0.0);
    let puffy=media.cloud_shape.z;
    let shape=n.r+0.55*(wide-0.5)-puffy*0.42*pow(h,1.4);
    var d=clamp((shape-media.cloud_shape.w)/0.16,0.0,1.0);
    if d<=0.0 {return vec2f(0.0);}
    if fine && media.cloud_shape.y>0.0 {
        let s=textureSampleLevel(cloud_noise,cloud_repeat,q*vec3f(5.3,6.1,5.3),0.0);
        let f=textureSampleLevel(cloud_noise,cloud_repeat,q.zxy*vec3f(17.0,19.0,17.0),0.0);
        let billow=0.7*(s.g*0.625+s.b*0.25+s.a*0.125)+0.3*(f.g*0.7+f.b*0.3);
        // Wisps at the base, cauliflower billows above.
        let e=media.cloud_shape.y*mix(billow,1.0-billow,clamp(h*6.0,0.0,1.0));
        d=clamp((d-e)/(1.0-e),0.0,1.0);
    }
    let edge=smoothstep(0.0,0.06+0.25*(1.0-puffy)*(1.0-n.r),h)*(1.0-smoothstep(0.92,1.0,h));
    return vec2f(media.cloud.w*d*edge,0.3+1.4*n.r);
}

// Where the curved layer boundary at relative altitude `c` (metres above the
// ray origin) meets the ray: both roots of a·t²+dy·t−c=0, ordered.
fn shell_hits(a:f32,dy:f32,c:f32)->vec2f{
    let disc=dy*dy+4.0*a*c;
    if disc<0.0 {return vec2f(-1.0);}
    let q=-0.5*(dy+select(-1.0,1.0,dy>=0.0)*sqrt(disc));
    let r=vec2f(q/a,select(0.0,-c/q,q!=0.0));
    return vec2f(min(r.x,r.y),max(r.x,r.y));
}
// Interval of the ray inside the layer; empty when y<=x.
fn layer_span(altitude:f32,dy:f32)->vec2f{
    let a=(1.0-dy*dy)/(2.0*media.cloud_light.w)+1e-12;
    let low=shell_hits(a,dy,media.cloud.x-altitude);
    let high=shell_hits(a,dy,media.cloud.x+media.cloud.y-altitude);
    let ground=shell_hits(a,dy,-max(altitude,0.0));
    var far=media.cloud_light.z;
    if dy<0.0 && ground.x>0.0 {far=min(far,ground.x);}
    var span=vec2f(0.0);
    if altitude<media.cloud.x {
        if ground.x>0.0 && dy<0.0 {return vec2f(0.0);}
        span=vec2f(low.y,high.y);
    } else if altitude<=media.cloud.x+media.cloud.y {
        span=vec2f(0.0,high.y);
        if low.x>0.0 {span.y=low.x;}
    } else {
        if high.x<=0.0 {return vec2f(0.0);}
        span=vec2f(high.x,high.y);
        if low.x>0.0 {span.y=low.x;}
    }
    return vec2f(span.x,min(span.y,far));
}

fn sun_at(altitude:f32,mu:f32)->vec3f{
    let r=air.shell.x+max(altitude,1.0)*1e-3;
    if sky_hits_ground(air,r,mu) {return vec3f(0.0);}
    return air.sun_light.rgb*textureSampleLevel(air_transmittance,air_clamp,transmittance_uv(air,r,mu),0.0).rgb;
}

// Optical depth towards the light, with steps growing geometrically.
fn light_depth(at:vec2f,altitude:f32)->f32{
    let sun=media.sun.xyz;
    let n=media.cloud_march.w;
    let reach=min(0.75*media.cloud.y,(media.cloud.x+media.cloud.y-altitude)/max(sun.y,0.12));
    var previous=0.0;
    var depth=0.0;
    for(var i=0.0;i<n;i+=1.0){
        let k=(i+1.0)/n;
        let end=reach*k*k;
        let t=0.5*(previous+end);
        depth+=cloud_extinction(at+sun.xz*t,cloud_height(altitude+sun.y*t),i<2.0)*(end-previous);
        previous=end;
    }
    return depth;
}

struct CloudRay {
    light:vec4f, // radiance added, transmittance
    far:f32,     // mean distance of the visible cloud
}
fn march_clouds(origin:vec3f,dir:vec3f,jitter:f32)->CloudRay{
    var out=CloudRay(vec4f(0.0,0.0,0.0,1.0),media.cloud_light.z);
    let span=layer_span(origin.y,dir.y);
    if span.y<=span.x {return out;}
    // Grazing rays cross tens of kilometres: sample the visible front.
    let long=min(span.y-span.x,max(8.0*media.cloud.y,16000.0));
    let coarse=long/media.cloud_march.z;
    let fine_step=coarse*0.25;
    let c=dot(dir,media.sun.xyz);
    let g=media.cloud_light.x;
    // Higher scattering orders: weaker, more isotropic and less attenuated.
    var phase:array<f32,4>;
    var lobe=1.0;
    for(var k=0;k<4;k++){
        phase[k]=mix(henyey_greenstein(-0.25*lobe,c),henyey_greenstein(g*lobe,c),0.75);
        lobe*=0.55;
    }
    let bend=(1.0-dir.y*dir.y)/(2.0*media.cloud_light.w);
    var through=1.0;
    var radiance=vec3f(0.0);
    var weighted=0.0;
    var weight=0.0;
    // Coarse steps on the cheap shape until a cloud is met, then fine ones
    // until it is left; the first fine step starts from the last empty point.
    var t=span.x+jitter*coarse;
    let end=span.x+long;
    var empty=8;
    for(var i=0.0;i<media.cloud_march.z*3.0 && t<end;i+=1.0){
        let altitude=origin.y+dir.y*t+bend*t*t;
        let at=origin.xz+dir.xz*t;
        let h=cloud_height(altitude);
        if empty>=8 {
            if cloud_extinction(at,h,false)<=0.0 {t+=coarse;continue;}
            t=max(t-coarse+fine_step*(0.5+jitter),span.x);
            empty=0;
            continue;
        }
        let dt=fine_step;
        let local=cloud_sample(at,h,t<25000.0);
        let sigma=local.x;
        t+=dt;
        if sigma<=0.0 {empty+=1;continue;}
        empty=0;
        let depth=light_depth(at,altitude);
        var beam=0.0;
        var gain=1.0;
        var fall=1.0;
        for(var k=0;k<4;k++){
            beam+=gain*phase[k]*exp(-fall*depth);
            gain*=0.75;
            fall*=0.35;
        }
        let sun=sun_at(altitude,media.sun.y);
        // Isolated clouds see the sky around them; inside a closing deck the
        // light has diffused through the thickness above.
        let above=media.cloud.w*media.cloud.y*(1.0-h)*local.y;
        let diffused=(media.ambient.rgb+sun*max(media.sun.y,0.0)/VOL_PI)/(1.0+0.75*(1.0-g)*above);
        let open=mix(media.ground.rgb,media.ambient.rgb,0.4+0.6*h)*(0.5+0.5*h);
        let closed=media.cloud.z*media.cloud.z;
        let source=sun*beam+mix(open,diffused,closed);
        let step=exp(-sigma*dt);
        let gained=through*(1.0-step);
        radiance+=gained*source;
        weighted+=gained*t;
        weight+=gained;
        through*=step;
        if through<0.005 {through=0.0;break;}
    }
    if weight<=1e-5 {return out;}
    let far=weighted/weight;
    // Air between the eye and the cloud, and a fade before the farthest range.
    let sky_dir=sky_frame_dir(air,dir);
    let uv=view_uv(air,air.shell.z,sky_dir.x,sky_dir.y,vec2f(AERIAL_SIZE.xy));
    let n=f32(AERIAL_SIZE.z);
    let k=n*sqrt(clamp(far*1e-3/air.sun_seen.w,0.0,1.0));
    let haze=textureSampleLevel(air_aerial,air_clamp,vec3f(uv,(max(k,1.0)-0.5)/n),0.0);
    let near=clamp(k,0.0,1.0);
    let visible=1.0-smoothstep(0.6,1.0,far/media.cloud_light.z);
    let opacity=(1.0-through)*visible;
    radiance=radiance*visible*mix(1.0,haze.a,near)+haze.rgb*near*opacity;
    out.light=vec4f(min(radiance,vec3f(65000.0)),1.0-opacity);
    out.far=far;
    return out;
}

fn pixel_jitter(p:vec2f)->f32{return fract(52.9829189*fract(dot(p,vec2f(0.06711056,0.00583715))));}

// Main camera: layer 0 holds radiance and transmittance, layer 1 the
// distance in kilometres, which half floats hold over the whole range.
@compute @workgroup_size(8,8,1)
fn view_clouds(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(layer_out);
    if any(id.xy>=size) {return;}
    let uv=(vec2f(id.xy)+0.5)/vec2f(size);
    let far=media.inverse_view_projection*vec4f(uv*vec2f(2.0,-2.0)+vec2f(-1.0,1.0),0.9,1.0);
    let dir=normalize(far.xyz/far.w-media.eye.xyz);
    var origin=media.eye.xyz*media.eye.w;
    origin.y+=media.sun.w;
    let ray=march_clouds(origin,dir,pixel_jitter(vec2f(id.xy)));
    textureStore(layer_out,id.xy,0,ray.light);
    textureStore(layer_out,id.xy,1,vec4f(ray.far*1e-3,0.0,0.0,0.0));
}

// Every direction from the eye: clouds, then the fog in front of them.
@compute @workgroup_size(8,8,1)
fn view_environment(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(map_out);
    if any(id.xy>=size) {return;}
    let dir=octa_dir((vec2f(id.xy)+0.5)/vec2f(size));
    var origin=media.eye.xyz*media.eye.w;
    let height=origin.y;
    origin.y+=media.sun.w;
    var layer=vec4f(0.0,0.0,0.0,1.0);
    if media.ambient.w>0.0 {layer=march_clouds(origin,dir,pixel_jitter(vec2f(id.xy))).light;}
    if media.sun_light.w>0.0 {
        let fog=fog_analytic(media,height,dir,60000.0,media.cloud_light.y);
        layer=vec4f(layer.rgb*fog.a+fog.rgb,layer.a*fog.a);
    }
    textureStore(map_out,id.xy,layer);
}

const SHADOW_STEPS:f32=20.0;
@compute @workgroup_size(8,8,1)
fn cast_shadow(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(map_out);
    if any(id.xy>=size) {return;}
    let uv=(vec2f(id.xy)+0.5)/vec2f(size);
    let at=media.cloud_shadow.xy+(uv*2.0-1.0)*media.cloud_shadow.z;
    let slope=media.sun.xz/max(media.sun.y,0.05);
    let dt=media.cloud.y/SHADOW_STEPS;
    var depth=0.0;
    for(var i=0.5;i<SHADOW_STEPS;i+=1.0){
        depth+=cloud_extinction(at+slope*(i*dt),i/SHADOW_STEPS,true);
    }
    depth*=dt/max(media.sun.y,0.05);
    textureStore(map_out,id.xy,vec4f(exp(-depth),0.0,0.0,1.0));
}
