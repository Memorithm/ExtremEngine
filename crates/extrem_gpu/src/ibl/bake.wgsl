// Image-based lighting bake, appended to sky/common.wgsl. Every cube is a
// 2D array of six faces (+X, -X, +Y, -Y, +Z, -Z), rows top to bottom.
struct Bake {
    size:u32,        // output face size
    samples:u32,     // GGX samples per texel
    roughness:f32,   // perceptual roughness of the output level
    texel_angle:f32, // solid angle of one source level-0 texel
};

@group(0) @binding(0) var<uniform> bake:Bake;
@group(0) @binding(1) var bake_sky_view:texture_2d<f32>;
@group(0) @binding(2) var bake_linear:sampler;
@group(0) @binding(3) var<uniform> bake_sky:SkyUniforms;
@group(0) @binding(4) var bake_out:texture_storage_2d_array<rgba16float,write>;
@group(0) @binding(5) var bake_faces:texture_2d_array<f32>;
@group(0) @binding(6) var bake_cube:texture_cube<f32>;
@group(0) @binding(7) var<storage,read_write> bake_sh:array<vec4f,9>;
@group(0) @binding(8) var bake_media:texture_2d<f32>;
@group(0) @binding(9) var<uniform> bake_media_frame:VolumetricFrame;

const IBL_PI:f32=3.14159265358979;

fn ibl_cube_dir(face:u32,uv:vec2f)->vec3f{
    let s=2.0*uv.x-1.0;
    let t=2.0*uv.y-1.0;
    var d=vec3f(-s,-t,-1.0);
    switch face {
        case 0u {d=vec3f(1.0,-t,-s);}
        case 1u {d=vec3f(-1.0,-t,s);}
        case 2u {d=vec3f(s,1.0,t);}
        case 3u {d=vec3f(s,-1.0,-t);}
        case 4u {d=vec3f(s,-t,1.0);}
        default {}
    }
    return normalize(d);
}

fn ibl_texel_dir(id:vec3u,size:u32)->vec3f{
    return ibl_cube_dir(id.z,(vec2f(id.xy)+0.5)/f32(size));
}

// Pre-exposed sky radiance without the solar disc (sample.wgsl minus the sun),
// seen through the clouds and the fog when they are enabled.
@compute @workgroup_size(8,8,1)
fn capture_sky(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(bake_out).x;
    if id.x>=size || id.y>=size {return;}
    let d=ibl_texel_dir(id,size);
    let a=sky_frame_dir(bake_sky,d);
    let uv=view_uv(bake_sky,bake_sky.shell.z,a.x,a.y,vec2f(VIEW_SIZE));
    var l=textureSampleLevel(bake_sky_view,bake_linear,uv,0.0).rgb;
    if bake_media_frame.ground.w>0.0 {
        let layer=textureSampleLevel(bake_media,bake_linear,octa_uv(d),0.0);
        l=l*layer.a+layer.rgb;
    }
    textureStore(bake_out,vec2i(id.xy),i32(id.z),vec4f(l,1.0));
}

// One box-filtered mip level from the level above.
@compute @workgroup_size(8,8,1)
fn downsample(@builtin(global_invocation_id) id:vec3u){
    let size=textureDimensions(bake_out).x;
    if id.x>=size || id.y>=size {return;}
    let p=vec2i(id.xy)*2;
    let f=i32(id.z);
    let c=textureLoad(bake_faces,p,f,0)+textureLoad(bake_faces,p+vec2i(1,0),f,0)
        +textureLoad(bake_faces,p+vec2i(0,1),f,0)+textureLoad(bake_faces,p+vec2i(1,1),f,0);
    textureStore(bake_out,vec2i(id.xy),f,vec4f(c.rgb*0.25,1.0));
}

fn ibl_radical_inverse(i:u32)->f32{return f32(reverseBits(i))*2.3283064e-10;}

// GGX convolution with N = V = R and source lookups filtered by sample density.
@compute @workgroup_size(8,8,1)
fn prefilter(@builtin(global_invocation_id) id:vec3u){
    let size=bake.size;
    if id.x>=size || id.y>=size {return;}
    let n=ibl_texel_dir(id,size);
    if bake.roughness<=0.0 {
        textureStore(bake_out,vec2i(id.xy),i32(id.z),vec4f(textureSampleLevel(bake_cube,bake_linear,n,0.0).rgb,1.0));
        return;
    }
    let alpha=bake.roughness*bake.roughness;
    let a2=alpha*alpha;
    var up=vec3f(1.0,0.0,0.0);
    if abs(n.y)<0.999 {up=vec3f(0.0,1.0,0.0);}
    let t=normalize(cross(up,n));
    let b=cross(n,t);
    let top=f32(textureNumLevels(bake_cube)-1u);
    var sum=vec3f(0.0);
    var weight=0.0;
    for (var i=0u;i<bake.samples;i++) {
        let u1=f32(i)/f32(bake.samples);
        let u2=ibl_radical_inverse(i);
        let phi=2.0*IBL_PI*u1;
        let cos_t=sqrt(max((1.0-u2)/(1.0+(a2-1.0)*u2),0.0));
        let sin_t=sqrt(max(1.0-cos_t*cos_t,0.0));
        let h=normalize(t*(sin_t*cos(phi))+b*(sin_t*sin(phi))+n*cos_t);
        let v_h=dot(n,h);
        let l=h*(2.0*v_h)-n;
        let n_l=dot(n,l);
        if n_l<=0.0 {continue;}
        let n_h=clamp(v_h,0.0,1.0);
        let f=n_h*n_h*(a2-1.0)+1.0;
        let pdf=a2/(IBL_PI*f*f)*0.25;
        let sample_angle=1.0/(f32(bake.samples)*pdf+1e-4);
        let lod=clamp(0.5*log2(sample_angle/bake.texel_angle)+1.0,0.0,top);
        sum+=textureSampleLevel(bake_cube,bake_linear,l,lod).rgb*n_l;
        weight+=n_l;
    }
    textureStore(bake_out,vec2i(id.xy),i32(id.z),vec4f(sum/max(weight,1e-6),1.0));
}

fn ibl_area(x:f32,y:f32)->f32{return atan2(x*y,sqrt(x*x+y*y+1.0));}

var<workgroup> partial:array<array<vec4f,9>,64>;

// Nine spherical-harmonic coefficients of one face mip, premultiplied by the
// clamped-cosine band response over pi (see BAND_RESPONSE).
@compute @workgroup_size(64,1,1)
fn project(@builtin(local_invocation_index) lid:u32){
    let size=textureDimensions(bake_faces).x;
    let count=6u*size*size;
    var acc:array<vec4f,9>;
    for (var k=0u;k<9u;k++) {acc[k]=vec4f(0.0);}
    let inv=1.0/f32(size);
    for (var i=lid;i<count;i+=64u) {
        let face=i/(size*size);
        let y=(i/size)%size;
        let x=i%size;
        let d=ibl_cube_dir(face,(vec2f(f32(x),f32(y))+0.5)*inv);
        let x0=2.0*f32(x)*inv-1.0;
        let y0=2.0*f32(y)*inv-1.0;
        let x1=x0+2.0*inv;
        let y1=y0+2.0*inv;
        let w=ibl_area(x0,y0)-ibl_area(x0,y1)-ibl_area(x1,y0)+ibl_area(x1,y1);
        let c=textureLoad(bake_faces,vec2i(i32(x),i32(y)),i32(face),0).rgb;
        let basis=array<f32,9>(
            0.282095,0.488603*d.y,0.488603*d.z,0.488603*d.x,
            1.092548*d.x*d.y,1.092548*d.y*d.z,0.315392*(3.0*d.z*d.z-1.0),
            1.092548*d.x*d.z,0.546274*(d.x*d.x-d.y*d.y));
        for (var k=0u;k<9u;k++) {acc[k]+=vec4f(c*(basis[k]*w),w);}
    }
    for (var k=0u;k<9u;k++) {partial[lid][k]=acc[k];}
    workgroupBarrier();
    for (var stride=32u;stride>0u;stride/=2u) {
        if lid<stride {
            for (var k=0u;k<9u;k++) {partial[lid][k]+=partial[lid+stride][k];}
        }
        workgroupBarrier();
    }
    if lid==0u {
        let total=partial[0][0].w;
        let response=array<f32,9>(1.0,2.0/3.0,2.0/3.0,2.0/3.0,0.25,0.25,0.25,0.25,0.25);
        for (var k=0u;k<9u;k++) {
            bake_sh[k]=vec4f(partial[0][k].rgb*(4.0*IBL_PI/total)*response[k],0.0);
        }
    }
}
