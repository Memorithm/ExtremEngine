// Participating media shared by the mesh shader, the fog volume and the cloud
// passes. Distances and altitudes are metres; world positions are converted
// with eye.w. Radiance is pre-exposed like the rest of the frame.
struct VolumetricFrame {
    inverse_view_projection:mat4x4f,
    view_projection:mat4x4f,
    eye:vec4f,          // main camera, metres per world unit
    sun:vec4f,          // unit direction to the light, altitude of world Y = 0
    sun_light:vec4f,    // irradiance on a facing plane, fog enabled
    ambient:vec4f,      // mean sky radiance above the clouds, clouds enabled
    mist:vec4f,         // mean radiance around the fog
    ground:vec4f,       // mean radiance of the lit ground, environment map enabled
    fog:vec4f,          // extinction at the base, inverse falloff, base height, froxel range
    fog_color:vec4f,    // single-scattering albedo, anisotropy
    fog_noise:vec4f,    // amplitude, inverse feature size, offset XZ
    grid:vec4f,         // froxel columns, rows, slices (0 without a perspective camera), samples
    cloud:vec4f,        // base altitude, thickness, coverage, extinction
    cloud_shape:vec4f,  // inverse noise period, erosion, cumuliform, density threshold
    cloud_march:vec4f,  // wind offset XZ, view steps, light steps
    cloud_light:vec4f,  // anisotropy, mean shadow, farthest distance, planet radius
    cloud_shadow:vec4f, // map centre XZ on the base plane, half extent, enabled
    store:vec4f,        // cloud view offset and row pitch, fog offset and row pitch, in texels
    store_view:vec4f,   // cloud view columns and rows
};

const VOL_PI:f32=3.14159265358979;

fn henyey_greenstein(g:f32,c:f32)->f32{
    let g2=g*g;
    return (1.0-g2)/(4.0*VOL_PI*pow(max(1.0+g2-2.0*g*c,1e-5),1.5));
}

// Integral over height of the fog density profile, relative to the base: the
// density is constant below it and decays exponentially above.
fn fog_height_integral(v:VolumetricFrame,h:f32)->f32{
    return select((1.0-exp(-h*v.fog.y))/v.fog.y,h,(h<=0.0) | (v.fog.y<=0.0));
}
fn fog_extinction(v:VolumetricFrame,height:f32)->f32{
    return v.fog.x*exp(-max(height-v.fog.z,0.0)*v.fog.y);
}
// Optical depth of a segment starting at `height` with vertical direction dy.
fn fog_depth(v:VolumetricFrame,height:f32,dy:f32,span:f32)->f32{
    let rise=dy*span;
    let level=fog_extinction(v,height+0.5*rise)*span;
    let h=height-v.fog.z;
    let sloped=v.fog.x*max((fog_height_integral(v,h+rise)-fog_height_integral(v,h))/dy,0.0);
    return select(sloped,level,abs(rise)<0.05);
}
// Fog between a height and the light. A layer without falloff has no top, so
// it does not attenuate the light that reaches it.
fn fog_sun_depth(v:VolumetricFrame,height:f32)->f32{
    let h=height-v.fog.z;
    let depth=v.fog.x*(1.0/v.fog.y-fog_height_integral(v,h))/max(v.sun.y,0.05);
    return select(depth,0.0,(v.sun_light.w<=0.0) | (v.fog.y<=0.0));
}
// Radiance scattered towards the eye per unit of optical depth. `c` is the
// cosine between the view ray and the light, `lit` the fraction of it seen.
// Light removed from the beam comes back diffused by the layer.
fn fog_source(v:VolumetricFrame,height:f32,c:f32,lit:f32)->vec3f{
    let depth=fog_sun_depth(v,height);
    let beam=exp(-depth);
    let g=v.fog_color.w;
    let diffuse=(1.0-beam)/(1.0+0.75*(1.0-g)*depth)/(4.0*VOL_PI);
    let sun=v.sun_light.rgb*(henyey_greenstein(g,c)*beam+diffuse)*lit;
    return v.fog_color.rgb*(sun+v.mist.rgb);
}
// Closed-form fog layer without shadows: radiance added, transmittance.
fn fog_analytic(v:VolumetricFrame,height:f32,dir:vec3f,span:f32,lit:f32)->vec4f{
    let t=exp(-fog_depth(v,height,dir.y,span));
    return vec4f(fog_source(v,height,dot(dir,v.sun.xyz),lit)*(1.0-t),t);
}

// Octahedral map of the sphere, Y up.
fn octa_uv(d:vec3f)->vec2f{
    let n=d/(abs(d.x)+abs(d.y)+abs(d.z));
    let folded=(1.0-abs(n.zx))*select(vec2f(-1.0),vec2f(1.0),n.xz>=vec2f(0.0));
    return select(n.xz,folded,n.y<0.0)*0.5+0.5;
}
fn octa_dir(uv:vec2f)->vec3f{
    let p=uv*2.0-1.0;
    let y=1.0-abs(p.x)-abs(p.y);
    var d=vec3f(p.x,y,p.y);
    if y<0.0 {
        let q=(1.0-abs(p.yx))*select(vec2f(-1.0),vec2f(1.0),p>=vec2f(0.0));
        d=vec3f(q.x,y,q.y);
    }
    return normalize(d);
}
