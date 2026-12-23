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
    let turned=vec2i(select(2*GI_VIS,0,at.x<0)-1-at.x,GI_VIS-1-at.y);
    var t=select(at,turned,(at.x<0) | (at.x>=GI_VIS));
    let raised=vec2i(GI_VIS-1-t.x,select(2*GI_VIS,0,t.y<0)-1-t.y);
    t=select(t,raised,(t.y<0) | (t.y>=GI_VIS));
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
// Adds their mean harmonics to `sh`; returns the share of light they replace.
fn gi_gather(p:vec3f,n:vec3f,sh:ptr<function,array<vec3f,9>>)->f32{
    let last=vec3f(gi.counts.xyz-1u);
    let lattice=(p-gi.origin.xyz)/gi.spacing.xyz;
    let outside=max(max(-lattice,lattice-last),vec3f(0));
    let fade=1.0-max(outside.x,max(outside.y,outside.z))/gi.params.z;
    let start=p+n*gi.params.x;
    let at=clamp((start-gi.origin.xyz)/gi.spacing.xyz,vec3f(0),last);
    let cell=min(vec3u(at),max(gi.counts.xyz,vec3u(2))-2u);
    let f=at-vec3f(cell);
    var total=0.0;
    var known=0.0;
    for(var i=0u;i<select(8u,0u,fade<=0.0);i++){
        let corner=vec3u(i&1u,(i>>1u)&1u,i>>2u);
        let w3=mix(1.0-f,f,vec3f(corner));
        let near=w3.x*w3.y*w3.z;
        let c=min(cell+corner,gi.counts.xyz-1u);
        let index=(c.z*gi.counts.y+c.y)*gi.counts.x+c.x;
        let state=gi.probes[index].sh[0].w;
        known+=select(0.0,near,(near>0.0) & (state!=0.0));
        if (near>0.0) & (state>0.0) {
            let probe=gi_position(index);
            let side=dot(safe_unit(probe-p),n)*0.5+0.5;
            let ray=start-probe;
            let d=length(ray)/gi.params.y;
            let seen=gi_seen(index,safe_unit(ray));
            let variance=max(seen.y-seen.x*seen.x,1e-5);
            let past=d-seen.x;
            let chance=variance/(variance+past*past);
            let w1=side*side+0.05;
            // Hidden probes only count where every probe is hidden.
            let w=max(select(w1,w1*(chance*chance*chance),d>seen.x),1e-5)*near;
            total+=w;
            for(var k=0u;k<9u;k++){(*sh)[k]+=gi.probes[index].sh[k].rgb*w;}
        }
    }
    let mean=select(1.0,total,total>0.0);
    for(var k=0u;k<9u;k++){(*sh)[k]/=mean;}
    return known*clamp(fade,0.0,1.0);
}
fn gi_sample(p:vec3f,n:vec3f)->GiSample{
    var out:GiSample;
    var sh:array<vec3f,9>;
    out.weight=gi_gather(p,n,&sh);
    out.sh=sh;
    return out;
}

// Harmonics evaluated in a direction, never negative.
fn gi_eval(sh:ptr<function,array<vec3f,9>>,n:vec3f)->vec3f{return gi_eval_pair(sh,n,n)[0];}
// In two directions at once.
fn gi_eval_pair(sh:ptr<function,array<vec3f,9>>,n:vec3f,r:vec3f)->mat2x3f{
    let a=sh_basis(n);
    let b=sh_basis(r);
    var c=mat2x3f();
    for(var i=0u;i<9u;i++){
        c[0]+=(*sh)[i]*a[i];
        c[1]+=(*sh)[i]*b[i];
    }
    return mat2x3f(max(c[0],vec3f(0)),max(c[1],vec3f(0)));
}

// Radiance a white Lambert surface reflects from the grid.
fn gi_irradiance(s:GiSample,n:vec3f)->vec3f{
    var sh=s.sh;
    return gi_eval(&sh,n)*gi.spacing.w;
}

// The grid around a surface point, without carrying the harmonics around.
struct GiLight {
    toward:vec3f,    // irradiance about the normal
    reflected:vec3f, // irradiance about the mirror direction
    weight:f32,      // share of the ambient light it replaces
}
fn gi_light(p:vec3f,side:vec3f,n:vec3f,r:vec3f)->GiLight{
    var out:GiLight;
    if gi_enabled() {
        var sh:array<vec3f,9>;
        out.weight=gi_gather(p,side,&sh);
        let seen=gi_eval_pair(&sh,n,r);
        out.toward=seen[0]*gi.spacing.w;
        out.reflected=seen[1]*gi.spacing.w;
    }
    return out;
}

// Light arriving around the mirror direction r. The distant environment, when
// there is one, keeps its detail but is scaled to the light that arrives there;
// otherwise the grid itself is the reflected radiance.
fn gi_reflected(s:GiSample,p:vec3f,r:vec3f,roughness:f32)->vec3f{
    let distant=ibl_lookup(p,r,r,roughness);
    return gi_mirrored(gi_irradiance(s,r),distant.reflected,distant.specular,roughness);
}
// The same from values already looked up: grid light around r, then the
// irradiance and the specular radiance of the distant environment there.
fn gi_mirrored(around:vec3f,open:vec3f,specular:vec3f,roughness:f32)->vec3f{
    let local=specular*min(around/max(open,vec3f(1e-4)),vec3f(4));
    return select(around,mix(local,around,smoothstep(0.35,0.85,roughness)),ibl_enabled());
}
