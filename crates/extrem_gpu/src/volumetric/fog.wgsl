// Fog volume of the main camera, appended to the forward source so the sun
// cascades, the clustered local lights and their shadows are the same ones the
// surfaces use. `fog_inject` fills one froxel, `fog_integrate` accumulates.
@group(2) @binding(20) var fog_media_out:texture_storage_3d<rgba16float,write>;
@group(2) @binding(21) var fog_media_in:texture_3d<f32>;
@group(2) @binding(22) var fog_result:texture_storage_3d<rgba16float,write>;

fn fog_slice(k:f32)->f32{
    let x=k/media.grid.z;
    return media.fog.w*x*x;
}
fn fog_ray(cell:vec2f)->vec3f{
    let ndc=cell/media.grid.xy*vec2f(2.0,-2.0)+vec2f(-1.0,1.0);
    let far=media.inverse_view_projection*vec4f(ndc,0.9,1.0);
    return normalize(far.xyz/far.w-media.eye.xyz);
}

fn fog_hash(p:vec3f)->f32{
    let a=fract(p*vec3f(0.1031,0.1030,0.0973));
    let b=a+vec3f(dot(a,a.yzx+vec3f(33.33)));
    return fract((b.x+b.y)*b.z);
}
fn fog_value(p:vec3f)->f32{
    let i=floor(p);
    let f=fract(p);
    let t=f*f*(3.0-2.0*f);
    let x00=mix(fog_hash(i),fog_hash(i+vec3f(1,0,0)),t.x);
    let x10=mix(fog_hash(i+vec3f(0,1,0)),fog_hash(i+vec3f(1,1,0)),t.x);
    let x01=mix(fog_hash(i+vec3f(0,0,1)),fog_hash(i+vec3f(1,0,1)),t.x);
    let x11=mix(fog_hash(i+vec3f(0,1,1)),fog_hash(i+vec3f(1,1,1)),t.x);
    return mix(mix(x00,x10,t.y),mix(x01,x11,t.y),t.z);
}
fn fog_density(q:vec3f)->f32{
    let base=fog_extinction(media,q.y);
    if media.fog_noise.x<=0.0 {return base;}
    let p=(q-vec3f(media.fog_noise.z,0.0,media.fog_noise.w))*media.fog_noise.y;
    let n=0.65*fog_value(p)+0.35*fog_value(p*2.7+vec3f(11.3,4.1,7.9));
    return base*max(1.0+media.fog_noise.x*(4.0*n-2.0),0.0);
}

// One unfiltered tap: froxels are far wider than a shadow texel.
fn fog_sun_visibility(p:vec3f)->f32{
    if frame.options.x==0.0 {return 1.0;}
    if cascades.eye.w>0.0 {
        let depth=dot(p-cascades.eye.xyz,cascades.forward.xyz);
        let count=i32(cascades.eye.w);
        for(var i=0;i<count;i++){
            if depth<cascades.splits[i] {
                let pos=cascades.matrices[i]*vec4f(p,1.0);
                let uv=pos.xy*vec2f(0.5,-0.5)+0.5;
                if any(uv<vec2f(0.0)) || any(uv>vec2f(1.0)) {break;}
                return textureSampleCompareLevel(cascade_map,cascade_compare,uv,i,pos.z-cascades.texel[i]/cascades.params.y);
            }
        }
    }
    let pos=frame.sun*vec4f(p,1.0);
    let uv=pos.xy*vec2f(0.5,-0.5)+0.5;
    if any(uv<vec2f(0.0)) || any(uv>=vec2f(1.0)) || pos.z<=0.0 || pos.z>=1.0 {return 1.0;}
    let size=vec2f(textureDimensions(shadow_map));
    return step(pos.z-0.0005,textureLoad(shadow_map,vec2i(uv*size),0));
}

// Radiance scattered by one local light per unit of scattering coefficient,
// before exposure. `soft` keeps froxels holding a source finite.
fn fog_local_one(light:LocalLight,p:vec3f,ray:vec3f,soft:f32)->vec3f{
    let to=light.position.xyz-p;
    let d=length(to);
    let reach=local_window(d,light.position.w);
    if reach<=0.0 {return vec3f(0.0);}
    let l=to/max(d,1e-6);
    let kind=light.color.w;
    var strength=1.0;
    if kind==1.0 {
        let t=clamp((dot(-l,light.axis.xyz)-light.axis.w)/(light.right.w-light.axis.w),0.0,1.0);
        strength=t*t;
    }
    if kind==3.0 {strength=4.0*light.axis.w*light.right.w*max(dot(-l,light.axis.xyz),0.0);}
    if strength<=0.0 {return vec3f(0.0);}
    let w=reach*strength*local_shadow(light,p,vec3f(0.0),l,d);
    return light.color.rgb*(w*henyey_greenstein(media.fog_color.w,dot(l,ray))/(d*d+soft*soft));
}
fn fog_local(p:vec3f,ray:vec3f,soft:f32)->vec3f{
    let count=local_frame.grid.w;
    if count==0u {return vec3f(0.0);}
    var sum=vec3f(0.0);
    let cluster=local_cluster(p);
    let cap=local_frame.flags.y;
    if cluster!=NO_CLUSTER && cluster_counts[cluster]<=cap {
        for(var i=0u;i<cluster_counts[cluster];i++){
            sum+=fog_local_one(local_lights[cluster_lights[cluster*cap+i]],p,ray,soft);
        }
    } else {
        for(var i=0u;i<count;i++){sum+=fog_local_one(local_lights[i],p,ray,soft);}
    }
    return sum*local_frame.params.z;
}

@compute @workgroup_size(4,4,4)
fn fog_inject(@builtin(global_invocation_id) id:vec3u){
    if any(vec3f(id)>=media.grid.xyz) {return;}
    let near=fog_slice(f32(id.z));
    let far=fog_slice(f32(id.z)+1.0);
    let samples=u32(media.grid.w);
    var light=vec3f(0.0);
    var extinction=0.0;
    for(var i=0u;i<samples;i++){
        // Fixed low-discrepancy offsets: the image is reproducible.
        let r=fract(vec3f(0.5)+f32(i)*vec3f(0.8191725,0.6710436,0.5497005));
        let ray=fog_ray(vec2f(id.xy)+r.xy);
        let span=mix(near,far,r.z);
        let p=media.eye.xyz+ray*(span/media.eye.w);
        let q=p*media.eye.w;
        let density=fog_density(q);
        let lit=fog_sun_visibility(p)*cloud_shadow(p);
        // Width of the froxel at this distance, in world units.
        let soft=max(length(ray-fog_ray(vec2f(id.xy)+r.xy+vec2f(1.0,0.0)))*span,far-near)*0.5/media.eye.w;
        var source=fog_source(media,q.y,dot(ray,media.sun.xyz),lit);
        source+=media.fog_color.rgb*fog_local(p,ray,soft);
        light+=density*source;
        extinction+=density;
    }
    textureStore(fog_media_out,id,vec4f(min(light/f32(samples),vec3f(65000.0)),extinction/f32(samples)));
}

@compute @workgroup_size(8,8,1)
fn fog_integrate(@builtin(global_invocation_id) id:vec3u){
    if any(vec2f(id.xy)>=media.grid.xy) {return;}
    var radiance=vec3f(0.0);
    var through=1.0;
    var start=0.0;
    let slices=u32(media.grid.z);
    for(var z=0u;z<slices;z++){
        let end=fog_slice(f32(z)+1.0);
        let m=textureLoad(fog_media_in,vec3u(id.xy,z),0);
        let t=exp(-m.a*(end-start));
        radiance+=through*m.rgb*((1.0-t)/max(m.a,1e-7));
        through*=t;
        start=end;
        textureStore(fog_result,vec3u(id.xy,z),vec4f(radiance,through));
    }
}
