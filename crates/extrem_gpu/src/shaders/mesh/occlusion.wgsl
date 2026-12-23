// Screen-space ambient visibility of the main camera, written by
// screen_space/occlusion.wgsl before the opaque pass. A storage buffer keeps
// the forward pass within its sampled texture budget. Other cameras bind a
// buffer whose extent.z is zero.
struct ScreenOcclusion {
    extent:vec4f, // width, height, enabled
    visibility:array<f32>,
}
@group(0) @binding(20) var<storage,read> screen_occlusion:ScreenOcclusion;

// Cosine-weighted fraction of the hemisphere open at this pixel.
fn ambient_visibility(clip:vec4f)->f32{
    let size=vec2u(screen_occlusion.extent.xy);
    let px=min(vec2u(clip.xy),size-1u);
    let enabled=screen_occlusion.extent.z!=0.0;
    return select(1.0,screen_occlusion.visibility[select(0u,px.y*size.x+px.x,enabled)],enabled);
}

// Diffuse visibility with the light re-reflected inside the occluded part by
// surfaces of a similar colour (cubic fit in visibility and albedo).
fn diffuse_occlusion(visible:f32,albedo:vec3f)->vec3f{
    let a=2.0404*albedo-0.3324;
    let b=-4.7951*albedo+0.6417;
    let c=2.7552*albedo+0.6903;
    let dimmed=clamp(max(vec3f(visible),((visible*a+b)*visible+c)*visible),vec3f(0.0),vec3f(1.0));
    return select(dimmed,vec3f(1.0),visible>=1.0);
}

// Visibility of the specular lobe for a view angle and perceptual roughness.
fn specular_occlusion(visible:f32,n_v:f32,roughness:f32)->f32{
    let dimmed=clamp(pow(clamp(n_v,0.0,1.0)+visible,exp2(-16.0*roughness*roughness-1.0))-1.0+visible,0.0,1.0);
    return select(dimmed,1.0,visible>=1.0);
}

// What the screen reflection pass needs to replace the environment specular
// of a pixel: shading normal and roughness, the specular weight, and the
// environment radiance it weighted, occluded and localized by the probe grid.
// A zero weight opts out.
var<private> mirror_surface:vec4f=vec4f(0.0);
var<private> mirror_weight:vec4f=vec4f(0.0);
var<private> mirror_environment:vec4f=vec4f(0.0);
