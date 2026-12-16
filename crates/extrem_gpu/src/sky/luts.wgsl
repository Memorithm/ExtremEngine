// Compute passes that fill the atmosphere lookup tables. Appended to
// common.wgsl. Every pass writes one table and reads only earlier ones.
@group(0) @binding(0) var<uniform> sky:SkyUniforms;
@group(0) @binding(1) var transmittance_map:texture_2d<f32>;
@group(0) @binding(2) var scatter_map:texture_2d<f32>;
@group(0) @binding(3) var clamp_linear:sampler;
@group(0) @binding(4) var table:texture_storage_2d<rgba16float,write>;
@group(0) @binding(5) var volume:texture_storage_3d<rgba16float,write>;

const TRANSMITTANCE_STEPS:i32=40;
const SCATTER_DIRECTIONS:i32=8;
const SCATTER_STEPS:i32=20;
const VIEW_STEPS:i32=32;
const AERIAL_STEPS:i32=12;

fn sun_transmittance(r:f32,mu:f32)->vec3f{
    if sky_hits_ground(sky,r,mu) {return vec3f(0.0);}
    return textureSampleLevel(transmittance_map,clamp_linear,transmittance_uv(sky,r,mu),0.0).rgb;
}
fn multiple(r:f32,mu_s:f32)->vec3f{
    return textureSampleLevel(scatter_map,clamp_linear,scatter_uv(sky,r,mu_s),0.0).rgb;
}

@compute @workgroup_size(8,8)
fn build_transmittance(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=TRANSMITTANCE_SIZE) {return;}
    let uv=(vec2f(id.xy)+0.5)/vec2f(TRANSMITTANCE_SIZE);
    let rm=transmittance_rmu(sky,uv);
    let span=max(0.0,sky_sphere_far(rm.x,rm.y,sky.shell.y));
    let dt=span/f32(TRANSMITTANCE_STEPS);
    var depth=vec3f(0.0);
    for(var i=0;i<TRANSMITTANCE_STEPS;i++){
        let t=(f32(i)+0.5)*dt;
        let r=sqrt(rm.x*rm.x+t*t+2.0*rm.x*rm.y*t);
        depth+=sky_medium(sky,r).extinction*dt;
    }
    textureStore(table,id.xy,vec4f(exp(-depth),1.0));
}

// Second-order isotropic transfer and its geometric series for all orders.
@compute @workgroup_size(8,8)
fn build_scatter(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=SCATTER_SIZE) {return;}
    let x=vec2f(id.xy)/vec2f(SCATTER_SIZE-1u);
    let mu_s=2.0*x.x-1.0;
    let r=sky.shell.x+max(x.y,1e-3)*(sky.shell.y-sky.shell.x)-1e-3*x.y;
    let sun=vec3f(sqrt(max(0.0,1.0-mu_s*mu_s)),mu_s,0.0);
    var second=vec3f(0.0);
    var transfer=vec3f(0.0);
    let n=f32(SCATTER_DIRECTIONS);
    for(var a=0;a<SCATTER_DIRECTIONS;a++){
        for(var b=0;b<SCATTER_DIRECTIONS;b++){
            let cos_theta=1.0-2.0*(f32(a)+0.5)/n;
            let phi=2.0*SKY_PI*(f32(b)+0.5)/n;
            let sin_theta=sqrt(max(0.0,1.0-cos_theta*cos_theta));
            let dir=vec3f(sin_theta*cos(phi),cos_theta,sin_theta*sin(phi));
            let ground=sky_hits_ground(sky,r,dir.y);
            let span=select(sky_sphere_far(r,dir.y,sky.shell.y),sky_sphere_near(r,dir.y,sky.shell.x),ground);
            let dt=max(span,0.0)/f32(SCATTER_STEPS);
            var throughput=vec3f(1.0);
            var light=vec3f(0.0);
            var f=vec3f(0.0);
            for(var i=0;i<SCATTER_STEPS;i++){
                let p=vec3f(0.0,r,0.0)+dir*((f32(i)+0.5)*dt);
                let rp=length(p);
                let m=sky_medium(sky,rp);
                let scattering=m.scattering+vec3f(m.mie);
                let step=exp(-m.extinction*dt);
                let weight=(vec3f(1.0)-step)/max(m.extinction,vec3f(1e-7));
                let lit=sun_transmittance(rp,dot(p,sun)/rp);
                light+=throughput*scattering*lit*weight/(4.0*SKY_PI);
                f+=throughput*scattering*weight;
                throughput*=step;
            }
            if ground {
                let p=vec3f(0.0,r,0.0)+dir*max(span,0.0);
                let up=normalize(p);
                let mu=dot(up,sun);
                light+=throughput*sun_transmittance(sky.shell.x,mu)*max(mu,0.0)*sky.ground.rgb/SKY_PI;
            }
            second+=light/(n*n);
            transfer+=f/(n*n);
        }
    }
    textureStore(table,id.xy,vec4f(second/(vec3f(1.0)-min(transfer,vec3f(0.999))),1.0));
}

// In-scattered pre-exposed radiance and transmittance along one ray.
struct Segment {radiance:vec3f, transmittance:vec3f};

fn march(dir:vec3f,sun:vec3f,span:f32,steps:i32,ground:bool,quadratic:bool)->Segment{
    let r0=clamp(sky.shell.z,sky.shell.x+1e-3,sky.shell.y-1e-3);
    let origin=vec3f(0.0,r0,0.0);
    let c=dot(dir,sun);
    let phase_r=rayleigh_phase(c);
    let phase_m=mie_phase(sky.mie.w,c);
    var out:Segment;
    out.radiance=vec3f(0.0);
    out.transmittance=vec3f(1.0);
    var previous=0.0;
    for(var i=0;i<steps;i++){
        var k=(f32(i)+1.0)/f32(steps);
        if quadratic {k*=k;}
        let t1=span*k;
        let dt=t1-previous;
        let t=0.5*(previous+t1);
        previous=t1;
        let p=origin+dir*t;
        let rp=length(p);
        let mu_s=dot(p,sun)/rp;
        let m=sky_medium(sky,rp);
        let single=(m.scattering*phase_r+vec3f(m.mie*phase_m))*sun_transmittance(rp,mu_s);
        let many=(m.scattering+vec3f(m.mie))*multiple(rp,mu_s);
        let source=sky.sun_light.rgb*(single+many);
        let step=exp(-m.extinction*dt);
        out.radiance+=out.transmittance*source*(vec3f(1.0)-step)/max(m.extinction,vec3f(1e-7));
        out.transmittance*=step;
    }
    if ground {
        let p=origin+dir*span;
        let up=normalize(p);
        let mu=dot(up,sun);
        out.radiance+=out.transmittance*sky.sun_light.rgb*sun_transmittance(sky.shell.x,mu)*max(mu,0.0)*sky.ground.rgb/SKY_PI;
    }
    return out;
}

fn local_sun()->vec3f{
    let y=clamp(sky.sun.y,-1.0,1.0);
    return vec3f(sqrt(max(0.0,1.0-y*y)),y,0.0);
}
fn local_dir(angles:vec2f)->vec3f{
    let c=cos(angles.x);
    return vec3f(c*cos(angles.y),sin(angles.x),c*sin(angles.y));
}

@compute @workgroup_size(8,8)
fn build_view(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=VIEW_SIZE) {return;}
    let r=clamp(sky.shell.z,sky.shell.x+1e-3,sky.shell.y-1e-3);
    let uv=(vec2f(id.xy)+0.5)/vec2f(VIEW_SIZE);
    let dir=local_dir(view_angles(sky,r,uv,vec2f(VIEW_SIZE)));
    let ground=sky_hits_ground(sky,r,dir.y);
    let span=select(sky_sphere_far(r,dir.y,sky.shell.y),sky_sphere_near(r,dir.y,sky.shell.x),ground);
    let s=march(dir,local_sun(),max(span,0.0),VIEW_STEPS,ground,true);
    textureStore(table,id.xy,vec4f(s.radiance,1.0));
}

@compute @workgroup_size(4,4,4)
fn build_aerial(@builtin(global_invocation_id) id:vec3u){
    if any(id>=AERIAL_SIZE) {return;}
    let r=clamp(sky.shell.z,sky.shell.x+1e-3,sky.shell.y-1e-3);
    let uv=(vec2f(id.xy)+0.5)/vec2f(AERIAL_SIZE.xy);
    let dir=local_dir(view_angles(sky,r,uv,vec2f(AERIAL_SIZE.xy)));
    var span=aerial_slice_distance(sky,f32(id.z)+1.0);
    if sky_hits_ground(sky,r,dir.y) {span=min(span,sky_sphere_near(r,dir.y,sky.shell.x));}
    let top=sky_sphere_far(r,dir.y,sky.shell.y);
    span=clamp(span,0.0,max(top,0.0));
    let s=march(dir,local_sun(),span,AERIAL_STEPS,false,false);
    let grey=dot(s.transmittance,vec3f(1.0/3.0));
    textureStore(volume,id,vec4f(s.radiance,grey));
}
