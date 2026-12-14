struct Camera {vp:mat4x4f,light:vec4f,fill:vec4f,eye:vec4f,options:vec4f}
@group(0) @binding(0) var<uniform> camera: Camera;
struct V { @builtin(position) clip:vec4f,@location(0) uv:vec2f,@location(1) attr:vec3f }
@vertex fn vs(@builtin(vertex_index) i:u32,@location(0) a:vec4f,@location(1) b:vec4f)->V{
    let q=array<vec2f,6>(vec2f(0,-1),vec2f(1,-1),vec2f(1,1),vec2f(0,-1),vec2f(1,1),vec2f(0,1))[i];
    let span=b.xyz-a.xyz;
    let eye=camera.eye.xyz-a.xyz;
    let axis=span*inverseSqrt(max(1.e-10,dot(span,span)));
    let across=cross(eye,axis);
    let side=across*inverseSqrt(max(1.e-10,dot(across,across)));
    let radius=a.w+min(.015,length(eye)*.00069);
    let pad=radius*3.5;
    let u=mix(-pad,length(span)+pad,q.x);
    let w=a.xyz+axis*u+side*q.y*pad;
    return V(camera.vp*vec4f(w,1),vec2f(u,q.y*pad),vec3f(length(span),radius,b.w*a.w/radius));
}
@fragment fn fs(v:V)->@location(0) vec4f{
    let d=length(vec2f(v.uv.x-clamp(v.uv.x,0.,v.attr.x),v.uv.y))/v.attr.y;
    let core=exp(-d*d*1.22);
    let a=min(1.,(3.2*core+.46*exp(-d*.93))*v.attr.z);
    return vec4f(mix(vec3f(.52,.67,1.),vec3f(.96,.985,1.),core),a);
}
