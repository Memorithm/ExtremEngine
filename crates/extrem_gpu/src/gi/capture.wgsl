// Probe capture and integration, appended to the forward source for the
// probe pipelines only. Every captured probe owns one row of six faces.
const GI_FACE:u32=16u;
struct GiFace {
    view:mat4x4f, // face view-projection about the probe
    probe:vec4u,
};
@group(0) @binding(18) var<uniform> gi_face:GiFace;

@vertex
fn vs_probe(
    @location(0) position:vec3f,@location(1) color:vec3f,@location(2) normal:vec3f,
    @location(3) a:vec4f,@location(4) b:vec4f,@location(5) c:vec4f,@location(6) d:vec4f,
    @location(7) tint:vec4f,@location(8) surface:vec4f)->VertexOutput{
    var out=mesh_vertex(position,color,normal,a,b,c,d,tint,surface);
    out.clip_position=gi_face.view*vec4f(out.world_position-gi_position(gi_face.probe.x),1);
    // Pools and sky domes neither block nor reflect probe light.
    if surface.w==6.0 || surface.w==7.0 {out.clip_position=vec4f(0,0,2,1);}
    return out;
}

// Base colour without the micro-detail a probe texel cannot resolve.
fn gi_base(input:VertexOutput,span:vec3f)->vec3f{
    let mode=input.surface.w;
    if input.surface.y==0.0 || mode==8.0 {return input.color.rgb;}
    let p=input.local*input.surface.x;
    let w=abs(input.local_normal);
    var uv=p.xy;
    var footprint=span.xy;
    if w.y>=max(w.x,w.z) {
        uv=select(p.xz,p.zx,mode==1.0);
        footprint=select(span.xz,span.zx,mode==1.0);
    } else if w.x>w.z {
        uv=p.zy;
        footprint=span.zy;
    }
    return clamp(input.color.rgb*pattern(uv,footprint,mode,input.surface.z,input.color.rgb).tint,vec3f(0),vec3f(1));
}

// Diffuse radiance leaving the first surface and its distance, negative when
// the probe sees the back of it. Cleared texels keep distance 0: sky.
@fragment
fn fs_probe(input:VertexOutput)->@location(0) vec4f{
    let span=fwidth(input.local)*input.surface.x;
    let mode=input.surface.w;
    if mode==8.0 && input.color.a>2.8 {discard;}
    let p=input.world_position;
    let ray=p-gi_position(gi_face.probe.x);
    let d=max(length(ray),1e-4);
    var n=safe_unit(input.world_normal);
    if dot(n,ray)>0.0 {
        if mode!=8.0 {return vec4f(0,0,0,-d);}
        n=-n;
    }
    let base=gi_base(input,span);
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let nl=max(dot(n,l),0.0);
    var sun=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*nl;
    // Materials reflect irradiance over pi; plain vertex colours do not.
    if input.surface.y>0.0 {sun/=3.14159265;}
    if frame.options.x>0.0 && nl>0.0 {sun*=fitted_visibility(p,nl);}
    sun*=media_sun(p);
    var fill=vec3f(frame.light_color_ambient.w);
    if ibl_enabled() {fill=ibl_irradiance(p,n);}
    var sh:array<vec3f,9>;
    let known=gi_gather(p,n,&sh);
    fill=mix(fill,gi_eval(&sh,n),known);
    let rgb=base*(sun+fill)+local_radiance(p,n,-ray/d,base,1.0,0.0,false);
    return vec4f(clamp(rgb,vec3f(0),vec3f(60000)),d);
}

struct GiBatch {
    header:vec4u,           // captured probes
    params:vec4f,           // history share, displacement margin
    probes:array<vec4u,64>, // index, displacement allowed
};
@group(2) @binding(10) var gi_faces:texture_2d<f32>;
@group(2) @binding(11) var<storage,read_write> gi_store:GiGrid;
@group(2) @binding(12) var<uniform> gi_batch:GiBatch;
// Largest relative change since it was cleared, as the bits of a float:
// they order like the non-negative values they encode.
@group(2) @binding(13) var<storage,read_write> gi_change:atomic<u32>;

fn gi_face_dir(face:u32,at:vec2u)->vec3f{
    let q=(vec2f(at)+0.5)*2.0/f32(GI_FACE)-1.0;
    switch face {
        case 0u {return vec3f(1.0,-q.y,-q.x);}
        case 1u {return vec3f(-1.0,-q.y,q.x);}
        case 2u {return vec3f(q.x,1.0,q.y);}
        case 3u {return vec3f(q.x,-1.0,-q.y);}
        case 4u {return vec3f(q.x,-q.y,1.0);}
        default {return vec3f(-q.x,-q.y,-1.0);}
    }
}

// Texel of a probe's row of faces hit by a direction, inverse of gi_face_dir.
fn gi_face_texel(d:vec3f)->vec2u{
    let a=abs(d);
    var face=4u;
    var q=vec2f(d.x,-d.y)/a.z;
    if a.x>=a.y && a.x>=a.z {face=0u;q=vec2f(-d.z,-d.y)/a.x;}
    else if a.y>=a.z {face=2u;q=vec2f(d.x,d.z)/a.y;}
    let major=select(select(d.z,d.y,face==2u),d.x,face==0u);
    if major<0.0 {
        face+=1u;
        q=select(vec2f(-q.x,q.y),vec2f(q.x,-q.y),face==3u);
    }
    let at=min(vec2u((q*0.5+0.5)*f32(GI_FACE)),vec2u(GI_FACE-1u));
    return at+vec2u(face*GI_FACE,0);
}

// Light from beyond the captured geometry, without the solar disc.
fn gi_sky(d:vec3f)->vec3f{
    if ibl_enabled() {return textureSampleLevel(ibl_cube,ibl_linear,d,0,2.0).rgb*ibl.params.y;}
    if physical_sky_enabled() {
        let a=sky_frame_dir(sky_air,d);
        let uv=view_uv(sky_air,sky_air.shell.z,a.x,a.y,vec2f(VIEW_SIZE));
        return media_environment(d,textureSampleLevel(sky_view,sky_clamp,uv,0.0).rgb);
    }
    return vec3f(frame.light_color_ambient.w);
}

@compute @workgroup_size(1)
fn gi_project(@builtin(workgroup_id) id:vec3u){
    let slot=id.x;
    let index=gi_batch.probes[slot].x;
    var acc:array<vec3f,9>;
    var total=0.0;
    var back=0.0;
    var near_back=vec4f(0,0,0,1e9);
    var near_front=vec4f(0,0,0,1e9);
    for(var i=0u;i<6u*GI_FACE*GI_FACE;i++){
        let face=i/(GI_FACE*GI_FACE);
        let at=vec2u(i%GI_FACE,(i/GI_FACE)%GI_FACE);
        let q=gi_face_dir(face,at);
        let r2=dot(q,q);
        let w=1.0/(r2*sqrt(r2));
        let d=q/sqrt(r2);
        let texel=textureLoad(gi_faces,vec2u(face*GI_FACE,slot*GI_FACE)+at,0);
        var c=texel.rgb;
        total+=w;
        if texel.a==0.0 {c=gi_sky(d);}
        else if texel.a<0.0 {
            back+=w;
            if -texel.a<near_back.w {near_back=vec4f(d,-texel.a);}
        } else if texel.a<near_front.w {near_front=vec4f(d,texel.a);}
        let b=array<f32,9>(
            0.282095,0.488603*d.y,0.488603*d.z,0.488603*d.x,
            1.092548*d.x*d.y,1.092548*d.y*d.z,0.315392*(3.0*d.z*d.z-1.0),
            1.092548*d.x*d.z,0.546274*(d.x*d.x-d.y*d.y));
        for(var k=0u;k<9u;k++){acc[k]+=c*(b[k]*w);}
    }
    let buried=back>0.25*total;
    var shift=vec3f(gi_store.probes[index].sh[1].w,gi_store.probes[index].sh[2].w,gi_store.probes[index].sh[3].w);
    if gi_batch.probes[slot].y>0u {
        // Leave a solid through its nearest side, then keep off surfaces.
        let margin=gi_batch.params.y;
        if buried {shift+=near_back.xyz*(near_back.w+margin);}
        else if near_front.w<margin {shift-=near_front.xyz*(0.5*(margin-near_front.w));}
        let reach=0.45*gi_store.spacing.xyz;
        shift=clamp(shift,-reach,reach);
    }
    let response=array<f32,9>(1.0,2.0/3.0,2.0/3.0,2.0/3.0,0.25,0.25,0.25,0.25,0.25);
    let keep=select(0.0,gi_batch.params.x,gi_store.probes[index].sh[0].w>0.0);
    // Undo the kept history: how far the light still is from this capture.
    let now0=acc[0]*(4.0*3.14159265/total);
    let gap=abs(now0-gi_store.probes[index].sh[0].rgb)/max(max(now0,gi_store.probes[index].sh[0].rgb),vec3f(0.002));
    let change=select(max(gap.x,max(gap.y,gap.z)),1.0,gi_store.probes[index].sh[0].w==0.0);
    if !buried {atomicMax(&gi_change,bitcast<u32>(change));}
    let tail=array<f32,9>(select(1.0,-1.0,buried),shift.x,shift.y,shift.z,0.0,0.0,0.0,0.0,0.0);
    for(var k=0u;k<9u;k++){
        let now=acc[k]*(4.0*3.14159265/total)*response[k];
        gi_store.probes[index].sh[k]=vec4f(mix(now,gi_store.probes[index].sh[k].rgb,keep),tail[k]);
    }
}

@compute @workgroup_size(8,8)
fn gi_measure(@builtin(global_invocation_id) id:vec3u){
    let slot=id.z;
    let index=gi_batch.probes[slot].x;
    let axis=gi_oct_dir((vec2f(id.xy)+0.5)/f32(GI_VIS));
    let range=gi_store.params.y;
    let side=normalize(cross(axis,select(vec3f(1,0,0),vec3f(0,1,0),abs(axis.y)<0.7)));
    let up=cross(side,axis);
    var sum=vec2f(0);
    var total=0.0;
    // Spiral over the cone one octahedral texel filters, about 18 degrees.
    for(var i=0u;i<32u;i++){
        let r=0.32*sqrt((f32(i)+0.5)/32.0);
        let turn=f32(i)*2.39996323;
        let q=axis+(side*cos(turn)+up*sin(turn))*r;
        let w=pow(1.0+r*r,-32.0);
        let a=abs(textureLoad(gi_faces,gi_face_texel(q)+vec2u(0,slot*GI_FACE),0).a);
        let d=select(min(a/range,1.0),1.0,a==0.0);
        sum+=vec2f(d,d*d)*w;
        total+=w;
    }
    gi_store.probes[index].seen[id.y*u32(GI_VIS)+id.x]=pack2x16unorm(sum/total);
}
