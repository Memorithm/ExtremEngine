// Camera and settings shared by the screen-space passes. Positions are
// relative to the eye, which keeps their precision in large worlds.
struct ScreenView {
    inverse:mat4x4f, // clip to eye-relative world
    project:mat4x4f, // eye-relative world to clip
    size:vec4f,      // width, height, reciprocals
    eye:vec4f,
    occlusion:vec4f, // radius, slices, steps per side
    march:vec4f,     // reach, thickness, steps, rays
    limit:vec4f,     // highest reflected roughness, pattern shift of the frame
}
@group(0) @binding(0) var<uniform> view:ScreenView;
@group(0) @binding(1) var depth_plane:texture_depth_2d;

const PI:f32=3.14159265;

fn relative(pixel:vec2f,z:f32)->vec3f{
    let ndc=vec3f(pixel*view.size.zw*vec2f(2.0,-2.0)+vec2f(-1.0,1.0),z);
    let h=view.inverse*vec4f(ndc,1.0);
    return h.xyz/h.w;
}
fn towards_eye(pixel:vec2f,p:vec3f)->vec3f{return normalize(relative(pixel,0.0)-p);}

// Ranks 0..15 of a 4x4 tile. Any 4x4 window holds every rank once.
fn tile_rank(px:vec2u)->u32{
    let x=px.x&3u;
    let y=px.y&3u;
    let q=x^y;
    return ((q&1u)<<3u)|((y&1u)<<2u)|((q&2u))|((y&2u)>>1u);
}

// Moves a sample pattern along the frames of a temporal accumulation.
fn over_time(u:vec2f)->vec2f{return fract(u+view.limit.yz);}

// Any vector basis perpendicular to a unit vector.
fn basis_of(n:vec3f)->mat2x3f{
    let s=select(-1.0,1.0,n.z>=0.0);
    let a=-1.0/(s+n.z);
    let b=n.x*n.y*a;
    return mat2x3f(vec3f(1.0+s*n.x*n.x*a,s*b,-s*n.x),vec3f(b,s+n.y*n.y*a,-n.y));
}

// Five-tap weights whose sum over any phase of the 4-periodic tile is flat.
const TILE_FILTER=array<f32,5>(0.5,1.0,1.0,1.0,0.5);
