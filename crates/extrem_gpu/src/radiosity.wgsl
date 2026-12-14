// Orthographic reflective shadow map. Resolve incident flux once per patch,
// independently of camera position or visibility in the main view.
struct Frame {
    vp:mat4x4f, light:vec4f, color:vec4f, eye:vec4f, options:vec4f,
    sun:mat4x4f, weather:vec4f, flame:vec4f,
}
@group(0) @binding(0) var<uniform> frame:Frame;
@group(0) @binding(1) var depth:texture_depth_2d;
@group(0) @binding(2) var patches:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[i],0,1);
}
fn normal(code:f32)->vec3f{
    let b=u32(round(code*255.));
    let oct=vec2f(f32(b&15u),f32(b>>4u))/7.5-1.;
    var n=vec3f(oct,1.-abs(oct.x)-abs(oct.y));
    if n.z<0.{n=vec3f((1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct>=vec2f(0)),n.z);}
    return normalize(n);
}
fn primary(p:vec3f,n:vec3f)->vec3f{
    let sun=frame.color.rgb*frame.light.w*max(0.,dot(n,normalize(frame.light.xyz)));
    let sky=frame.color.w*mix(vec3f(.28,.2,.16),vec3f(.63,.78,1.),n.y*.5+.5);
    let toward=frame.flame.xyz+vec3f(0,.39,0)-p;
    let fire=frame.flame.w*(.14+max(0.,dot(n,toward)*inverseSqrt(.01+dot(toward,toward))))/(.19+dot(toward,toward));
    return sun+sky+vec3f(1.,.26,.041)*fire;
}
@fragment fn fs(@builtin(position) frag:vec4f)->@location(0) vec4f{
    let size=vec2i(textureDimensions(depth));
    let at=vec2i(frag.xy*4.);
    let z=textureLoad(depth,at,0);
    if z>=1.{return vec4f(0);}
    let mat=textureLoad(patches,at,0);
    let n=normal(mat.a);
    let rows=transpose(frame.sun);
    let r=mat3x3f(rows[0].xyz,rows[1].xyz,rows[2].xyz);
    let scale=vec3f(length(r[0]),length(r[1]),length(r[2]));
    let basis=mat3x3f(r[0]/scale.x,r[1]/scale.y,r[2]/scale.z);
    let uv=(vec2f(at)+.5)/vec2f(size);
    let p=basis*((vec3f((uv-.5)*vec2f(2,-2),z)-frame.sun[3].xyz)/scale);
    var sum=vec3f(0);
    var dir=vec2f(1,0);
    for(var i=0;i<20;i++){
        dir=mat2x2f(-.737369,.67549,-.67549,-.737369)*dir;
        let delta=dir*sqrt((f32(i)+.5)/20.)*1.65;
        let xy=vec2i((uv+delta*scale.xy*vec2f(.5,-.5))*vec2f(size));
        if any(xy<vec2i(0))||any(xy>=size){continue;}
        let d=textureLoad(depth,xy,0);
        if d>=1.{continue;}
        let ray=basis*vec3f(delta,(d-z)/scale.z);
        let r2=dot(ray,ray);
        let receive=dot(n,ray);
        if r2>4.5||receive<.02{continue;}
        // Conservative blocker test in light-space, with a bias for slanted receivers.
        if textureLoad(depth,(xy+at)/2,0)+scale.z*.07<(z+d)*.5{continue;}
        let adjacent=textureLoad(patches,xy,0);
        let incoming=normal(adjacent.a);
        let emit=max(0.,dot(incoming,-ray));
        let form=receive*emit/(r2*(r2+.085));
        sum+=primary(p+ray,incoming)*adjacent.rgb*form;
    }
    let indirect=min(sum*.136,vec3f(1.));
    return vec4f(mat.rgb*(primary(p,n)+indirect),z);
}
