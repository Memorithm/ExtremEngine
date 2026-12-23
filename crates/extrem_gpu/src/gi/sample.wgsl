// Global illumination probe grid, appended to the mesh shader. One storage
// buffer holds the header and every probe, so shading needs no texture.
// Disabled while origin.w is zero. See `gi/mod.rs` for the contract.
const GI_VIS:i32=16;
struct GiProbe {
    // Convolved radiance harmonics (value = radiance reflected by a white
    // Lambert surface). w of 0: state (0 never captured, 1 lit, -1 buried),
    // w of 1..3: displacement from the lattice point.
    sh:array<vec4f,9>,
    // Octahedral map of the mean hit distance and mean square, over params.y.
    seen:array<u32,256>,
};
struct GiGrid {
    origin:vec4f,  // first lattice point, enabled
    spacing:vec4f, // lattice step, intensity
    counts:vec4u,  // probes per axis, total
    params:vec4f,  // surface offset, distance range, outer fade width in cells
    probes:array<GiProbe>,
};
@group(1) @binding(23) var<storage,read> gi:GiGrid;

struct GiSample {
    sh:array<vec3f,9>,
    weight:f32, // share of the ambient light the grid replaces
};

fn gi_enabled()->bool{return gi.origin.w>0.0;}

fn gi_position(index:u32)->vec3f{
    let c=gi.counts;
    let cell=vec3u(index%c.x,(index/c.x)%c.y,index/(c.x*c.y));
    let shift=vec3f(gi.probes[index].sh[1].w,gi.probes[index].sh[2].w,gi.probes[index].sh[3].w);
    return gi.origin.xyz+vec3f(cell)*gi.spacing.xyz+shift;
}

// Unit direction to the unit square and back, folded about |x|+|y|=1.
fn gi_oct(d:vec3f)->vec2f{
    let q=d.xy/max(abs(d.x)+abs(d.y)+abs(d.z),1e-9);
    return select((1.0-abs(q.yx))*oct_sign(q),q,d.z>=0.0)*0.5+0.5;
}
fn gi_oct_dir(uv:vec2f)->vec3f{
    let q=uv*2.0-1.0;
    let z=1.0-abs(q.x)-abs(q.y);
    return normalize(vec3f(select((1.0-abs(q.yx))*oct_sign(q),q,z>=0.0),z));
}

fn gi_seen_texel(index:u32,at:vec2i)->vec2f{
    // Leaving an edge of the folded square re-enters the same edge mirrored.
    var t=at;
    if t.x<0 {t=vec2i(-1-t.x,GI_VIS-1-t.y);}
    else if t.x>=GI_VIS {t=vec2i(2*GI_VIS-1-t.x,GI_VIS-1-t.y);}
    if t.y<0 {t=vec2i(GI_VIS-1-t.x,-1-t.y);}
    else if t.y>=GI_VIS {t=vec2i(GI_VIS-1-t.x,2*GI_VIS-1-t.y);}
    return unpack2x16unorm(gi.probes[index].seen[u32(t.y*GI_VIS+t.x)]);
}
fn gi_seen(index:u32,d:vec3f)->vec2f{
    let p=gi_oct(d)*f32(GI_VIS)-0.5;
    let base=vec2i(floor(p));
    let f=p-floor(p);
    let a=mix(gi_seen_texel(index,base),gi_seen_texel(index,base+vec2i(1,0)),f.x);
    let b=mix(gi_seen_texel(index,base+vec2i(0,1)),gi_seen_texel(index,base+vec2i(1,1)),f.x);
    return mix(a,b,f.y);
}

// Eight surrounding probes, weighted by distance, by the side of the surface
// they lie on and by the statistical visibility of the surface from each.
fn gi_sample(p:vec3f,n:vec3f)->GiSample{
    var out:GiSample;
    let last=vec3f(gi.counts.xyz-1u);
    let lattice=(p-gi.origin.xyz)/gi.spacing.xyz;
    let outside=max(max(-lattice,lattice-last),vec3f(0));
    let fade=1.0-max(outside.x,max(outside.y,outside.z))/gi.params.z;
    if fade<=0.0 {return out;}
    let start=p+n*gi.params.x;
    let at=clamp((start-gi.origin.xyz)/gi.spacing.xyz,vec3f(0),last);
    let cell=min(vec3u(at),max(gi.counts.xyz,vec3u(2))-2u);
    let f=at-vec3f(cell);
    var total=0.0;
    var known=0.0;
    for(var i=0u;i<8u;i++){
        let corner=vec3u(i&1u,(i>>1u)&1u,i>>2u);
        let w3=mix(1.0-f,f,vec3f(corner));
        let near=w3.x*w3.y*w3.z;
        if near<=0.0 {continue;}
        let c=min(cell+corner,gi.counts.xyz-1u);
        let index=(c.z*gi.counts.y+c.y)*gi.counts.x+c.x;
        let state=gi.probes[index].sh[0].w;
        if state==0.0 {continue;}
        known+=near;
        if state<0.0 {continue;}
        let probe=gi_position(index);
        let side=dot(safe_unit(probe-p),n)*0.5+0.5;
        var w=side*side+0.05;
        let ray=start-probe;
        let d=length(ray)/gi.params.y;
        let seen=gi_seen(index,safe_unit(ray));
        if d>seen.x {
            let variance=max(seen.y-seen.x*seen.x,1e-5);
            let past=d-seen.x;
            let chance=variance/(variance+past*past);
            w*=chance*chance*chance;
        }
        // Hidden probes only count where every probe is hidden.
        w=max(w,1e-5)*near;
        total+=w;
        for(var k=0u;k<9u;k++){out.sh[k]+=gi.probes[index].sh[k].rgb*w;}
    }
    if total>0.0 {
        for(var k=0u;k<9u;k++){out.sh[k]/=total;}
    }
    out.weight=known*min(fade,1.0);
    return out;
}

fn gi_eval(s:GiSample,n:vec3f)->vec3f{
    let b=array<f32,9>(
        0.282095,0.488603*n.y,0.488603*n.z,0.488603*n.x,
        1.092548*n.x*n.y,1.092548*n.y*n.z,0.315392*(3.0*n.z*n.z-1.0),
        1.092548*n.x*n.z,0.546274*(n.x*n.x-n.y*n.y));
    var c=vec3f(0);
    for(var i=0u;i<9u;i++){c+=s.sh[i]*b[i];}
    return max(c,vec3f(0));
}

// Radiance a white Lambert surface reflects from the grid.
fn gi_irradiance(s:GiSample,n:vec3f)->vec3f{return gi_eval(s,n)*gi.spacing.w;}

// Light arriving around the mirror direction r. The distant environment, when
// there is one, keeps its detail but is scaled to the light that arrives there;
// otherwise the grid itself is the reflected radiance.
fn gi_reflected(s:GiSample,p:vec3f,r:vec3f,roughness:f32)->vec3f{
    let around=gi_irradiance(s,r);
    if ibl_enabled() {
        let open=ibl_irradiance(p,r);
        let local=ibl_specular(p,r,roughness)*min(around/max(open,vec3f(1e-4)),vec3f(4));
        return mix(local,around,smoothstep(0.35,0.85,roughness));
    }
    return around;
}

// Ambient response of a surface, dimmed by the ambient occlusion factors.
fn gi_ambient(s:GiSample,p:vec3f,n:vec3f,v:vec3f,base:vec3f,metal:f32,roughness_in:f32,
              diffuse_open:vec3f,specular_open:f32)->AmbientResponse{
    let roughness=clamp(roughness_in,IBL_MIN_ROUGHNESS,1.0);
    let specular=gi_reflected(s,p,reflect(-v,n),roughness);
    return ibl_response(n,v,base,metal,roughness,gi_irradiance(s,n)*diffuse_open,
        specular*specular_open);
}
