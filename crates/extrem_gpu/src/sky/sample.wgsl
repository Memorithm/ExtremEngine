// Fragment-side sampling of the physical atmosphere, appended to the mesh
// shader together with common.wgsl. Disabled while shell.w is zero.
@group(1) @binding(8) var sky_view:texture_2d<f32>;
@group(1) @binding(9) var sky_aerial:texture_3d<f32>;
@group(1) @binding(10) var<uniform> sky_air:SkyUniforms;
@group(1) @binding(11) var sky_clamp:sampler;

fn physical_sky_enabled()->bool{return sky_air.shell.w>0.0;}

// Pre-exposed sky radiance plus the solar disc with limb darkening. The
// chord length stands in for the angle, which stays exact at this scale.
fn physical_sky(dir:vec3f,px:f32)->vec3f{
    let a=sky_frame_dir(sky_air,dir);
    let uv=view_uv(sky_air,sky_air.shell.z,a.x,a.y,vec2f(VIEW_SIZE));
    var l=textureSampleLevel(sky_view,sky_clamp,uv,0.0).rgb;
    if sky_air.world.z>0.0 && dir.y>0.0 {l+=starlight(dir)*(sky_air.world.z*smoothstep(0.0,0.25,dir.y));}
    let alpha=sky_air.sun.w;
    let theta=length(dir-sky_air.sun.xyz);
    if theta<alpha+2.0*px {
        let x=clamp(theta/alpha,0.0,1.0);
        let mu=sqrt(1.0-x*x);
        let limb=(1.0-0.6*(1.0-mu))/0.8;
        let edge=1.0-smoothstep(alpha-px,alpha+px,theta);
        l+=sky_air.sun_light.rgb*sky_air.sun_seen.rgb*limb*edge/(SKY_PI*alpha*alpha);
    }
    return l;
}

// Attenuates a lit surface and adds the light scattered between it and the eye.
fn physical_aerial(p:vec3f,c:vec3f)->vec3f{
    if !physical_sky_enabled() {return c;}
    let delta=p-frame.camera_position_specular.xyz;
    let units=length(delta);
    if units<=0.0 {return c;}
    let a=sky_frame_dir(sky_air,delta/units);
    let uv=view_uv(sky_air,sky_air.shell.z,a.x,a.y,vec2f(AERIAL_SIZE.xy));
    let n=f32(AERIAL_SIZE.z);
    let k=n*sqrt(clamp(units*sky_air.world.x/sky_air.sun_seen.w,0.0,1.0));
    let s=textureSampleLevel(sky_aerial,sky_clamp,vec3f(uv,(max(k,1.0)-0.5)/n),0.0);
    let near=clamp(k,0.0,1.0);
    return c*mix(1.0,s.a,near)+s.rgb*near;
}
