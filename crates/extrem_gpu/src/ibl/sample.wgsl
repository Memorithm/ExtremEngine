// Fragment-side image-based lighting, appended to the mesh shader. Layer
// 6*k..6*k+5 of the cube array is environment k: 0 is the distant
// environment, 1.. are local probes. Disabled while params.x is zero.
struct IblProbe {
    position:vec4f, // capture position, enabled
    box_min:vec4f,  // corner, blend distance
    box_max:vec4f,
};
struct IblUniforms {
    params:vec4f,              // enabled, intensity, probe count, top level
    sh:array<vec4f,45>,        // nine convolved coefficients per environment
    probes:array<IblProbe,4>,
    dfg:array<vec4f,512>,      // directional albedo (scale, bias), two texels per entry
};

@group(1) @binding(20) var<uniform> ibl:IblUniforms;
@group(1) @binding(21) var ibl_cube:texture_cube_array<f32>;
@group(1) @binding(22) var ibl_linear:sampler;

const IBL_LUT:u32=32u;
const IBL_MIN_ROUGHNESS:f32=0.03;

fn ibl_enabled()->bool{return ibl.params.x>0.0;}

fn ibl_probe_weight(k:u32,p:vec3f)->f32{
    let probe=ibl.probes[k];
    let depth=min(ibl_min3(p-probe.box_min.xyz),ibl_min3(probe.box_max.xyz-p));
    let inside=select(min(depth/probe.box_min.w,1.0),1.0,probe.box_min.w<=0.0);
    return select(inside,0.0,depth<0.0);
}
fn ibl_min3(v:vec3f)->f32{return min(v.x,min(v.y,v.z));}

// Weights of the distant environment (index 0) and of each probe in priority order.
fn ibl_weights(p:vec3f)->array<f32,5>{
    var w=array<f32,5>(1.0,0.0,0.0,0.0,0.0);
    let count=u32(ibl.params.z);
    var remaining=1.0;
    for (var k=0u;k<count;k++) {
        let x=ibl_probe_weight(k,p)*remaining;
        w[k+1u]=x;
        remaining-=x;
    }
    w[0]=remaining;
    return w;
}

fn ibl_parallax(k:u32,p:vec3f,d:vec3f)->vec3f{
    let probe=ibl.probes[k];
    let plane=select(probe.box_min.xyz,probe.box_max.xyz,d>vec3f(0.0));
    let safe=select(vec3f(1e-8),d,abs(d)>vec3f(1e-8));
    let t=select(vec3f(3.4e38),(plane-p)/safe,abs(d)>vec3f(1e-8));
    let hit=p+d*max(ibl_min3(t),0.0);
    let v=hit-probe.position.xyz;
    return select(d,normalize(v),dot(v,v)>=1e-12);
}

fn ibl_sh(k:u32,n:vec3f)->vec3f{return ibl_sh_pair(k,n,n)[0];}
// About two directions at once.
fn ibl_sh_pair(k:u32,n:vec3f,r:vec3f)->mat2x3f{
    let a=sh_basis(n);
    let b=sh_basis(r);
    var c=mat2x3f();
    for (var i=0u;i<9u;i++) {
        let sh=ibl.sh[k*9u+i].rgb;
        c[0]+=sh*a[i];
        c[1]+=sh*b[i];
    }
    return mat2x3f(max(c[0],vec3f(0.0)),max(c[1],vec3f(0.0)));
}
fn sh_basis(n:vec3f)->array<f32,9>{
    return array<f32,9>(
        0.282095,0.488603*n.y,0.488603*n.z,0.488603*n.x,
        1.092548*n.x*n.y,1.092548*n.y*n.z,0.315392*(3.0*n.z*n.z-1.0),
        1.092548*n.x*n.z,0.546274*(n.x*n.x-n.y*n.y));
}

// Radiance a white Lambert surface reflects at p with unit normal n.
fn ibl_irradiance(p:vec3f,n:vec3f)->vec3f{
    let w=ibl_weights(p);
    var c=vec3f(0.0);
    for (var k=0u;k<=u32(ibl.params.z);k++) {
        if k==0u || w[k]>0.0 {c+=ibl_sh(k,n)*w[k];}
    }
    return c*ibl.params.y;
}

// Prefiltered radiance along d for a perceptual roughness, probes parallax-corrected.
fn ibl_specular(p:vec3f,d:vec3f,roughness:f32)->vec3f{
    let w=ibl_weights(p);
    let lod=clamp(roughness,IBL_MIN_ROUGHNESS,1.0)*ibl.params.w;
    var c=vec3f(0.0);
    for (var k=0u;k<=u32(ibl.params.z);k++) {
        if k>0u && w[k]<=0.0 {continue;}
        var ray=d;
        if k>0u {ray=ibl_parallax(k-1u,p,d);}
        c+=textureSampleLevel(ibl_cube,ibl_linear,ray,i32(k),lod).rgb*w[k];
    }
    return c*ibl.params.y;
}

// The environment around a surface point, in one walk over the probes.
struct EnvironmentLight {
    toward:vec3f,    // irradiance about the normal
    reflected:vec3f, // irradiance about the mirror direction
    specular:vec3f,  // prefiltered radiance along the mirror direction
}
fn ibl_lookup(p:vec3f,n:vec3f,r:vec3f,roughness:f32)->EnvironmentLight{
    var out:EnvironmentLight;
    if ibl_enabled() {
        let w=ibl_weights(p);
        let lod=clamp(roughness,IBL_MIN_ROUGHNESS,1.0)*ibl.params.w;
        for (var k=0u;k<=u32(ibl.params.z);k++) {
            let ray=select(r,ibl_parallax(max(k,1u)-1u,p,r),k>0u);
            let sh=ibl_sh_pair(k,n,r);
            out.toward+=sh[0]*w[k];
            out.reflected+=sh[1]*w[k];
            out.specular+=textureSampleLevel(ibl_cube,ibl_linear,ray,i32(k),lod).rgb*w[k];
        }
        out.toward*=ibl.params.y;
        out.reflected*=ibl.params.y;
        out.specular*=ibl.params.y;
    }
    return out;
}

fn ibl_dfg_texel(x:u32,y:u32)->vec2f{
    let i=y*IBL_LUT+x;
    let e=ibl.dfg[i/2u];
    return select(e.xy,e.zw,(i&1u)==1u);
}
// Bilinear (scale, bias) lookup, identical to PbrLut::lookup.
fn ibl_dfg(n_v:f32,roughness:f32)->vec2f{
    let m=f32(IBL_LUT-1u);
    let x=clamp(n_v,0.0,1.0)*m;
    let y=clamp(roughness,0.0,1.0)*m;
    let x0=u32(floor(x));
    let y0=u32(floor(y));
    let x1=min(x0+1u,IBL_LUT-1u);
    let y1=min(y0+1u,IBL_LUT-1u);
    let fx=x-f32(x0);
    let fy=y-f32(y0);
    let top=mix(ibl_dfg_texel(x0,y0),ibl_dfg_texel(x1,y0),fx);
    let bottom=mix(ibl_dfg_texel(x0,y1),ibl_dfg_texel(x1,y1),fx);
    return mix(top,bottom,fy);
}

// Ambient response of a surface and its specular part, kept apart for the
// screen reflection pass, which may replace that part.
struct AmbientResponse {
    radiance:vec3f,
    specular:vec3f,        // reflected environment radiance, before its weight
    specular_weight:vec3f,
}
// Split-sum response of an opaque dielectric/metal surface to diffuse and
// specular environment light, with multiple-scattering compensation, as
// brdf::evaluate_ambient without layers. Occlusion already scales the inputs.
fn ibl_response(n:vec3f,v:vec3f,base:vec3f,metal:f32,roughness:f32,irradiance:vec3f,specular:vec3f)->AmbientResponse{
    let n_v=clamp(dot(n,v),1e-4,1.0);
    let f0=mix(vec3f(0.04),base,metal);
    let dfg=ibl_dfg(n_v,roughness);
    let ems=1.0-(dfg.x+dfg.y);
    let fss_ess=f0*dfg.x+vec3f(dfg.y);
    let f_avg=f0+(vec3f(1.0)-f0)/21.0;
    let fms_ems=fss_ess*f_avg/(vec3f(1.0)-ems*f_avg)*ems;
    let k_d=max(vec3f(1.0)-fss_ess-fms_ems,vec3f(0.0));
    return AmbientResponse(fss_ess*specular+fms_ems*irradiance+base*(1.0-metal)*k_d*irradiance,
        specular,fss_ess);
}
