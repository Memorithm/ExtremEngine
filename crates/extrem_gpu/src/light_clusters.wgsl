// Bins local lights into the main camera's view clusters. One invocation per
// cluster; the CPU reference is `local_light::bin_reference`.
struct LocalFrame {
    view_projection:mat4x4f,
    metric:vec4f, // affine depth metric a.xyz, b
    grid:vec4u,   // tiles x, tiles y, slices, light count
    params:vec4f, // near, far, exposure, orthographic
    flags:vec4u,  // clustered, lights per cluster
}
struct PackedLight {
    position:vec4f, // xyz, range
    color:vec4f,    // rgb candela (cd/m² for rectangles), kind
    axis:vec4f,     // spot axis or rectangle normal, a
    right:vec4f,    // rectangle right, b
    up:vec4f,       // rectangle up, shadow tile
}
@group(0) @binding(0) var<uniform> frame:LocalFrame;
@group(0) @binding(1) var<storage,read> rays:array<vec4f>;
@group(0) @binding(2) var<storage,read> lights:array<PackedLight>;
@group(0) @binding(3) var<storage,read_write> counts:array<u32>;
@group(0) @binding(4) var<storage,read_write> indices:array<u32>;

fn slice_bound(k:u32)->f32{
    let t=f32(k)/f32(frame.grid.z);
    if frame.params.w>0.0 {return frame.params.x+(frame.params.y-frame.params.x)*t;}
    return frame.params.x*pow(frame.params.y/frame.params.x,t);
}

fn touches(light:PackedLight,lo:vec3f,hi:vec3f)->bool{
    let p=light.position.xyz;
    let e=max(lo-p,vec3f(0))+max(p-hi,vec3f(0));
    if dot(e,e)>light.position.w*light.position.w {return false;}
    if light.color.w==1.0 {
        let centre=(lo+hi)*0.5;
        let radius=0.5*length(hi-lo);
        let cos_outer=light.axis.w;
        let sin_outer=sqrt(max(0.0,1.0-cos_outer*cos_outer));
        let v=centre-p;
        let along=dot(v,light.axis.xyz);
        let across=sqrt(max(0.0,dot(v,v)-along*along));
        if cos_outer*across-along*sin_outer>radius || along< -radius {return false;}
    }
    return true;
}

@compute @workgroup_size(64)
fn bin(@builtin(global_invocation_id) id:vec3u){
    let nx=frame.grid.x;
    let ny=frame.grid.y;
    if id.x>=nx*ny*frame.grid.z {return;}
    let i=id.x%nx;
    let j=(id.x/nx)%ny;
    let k=id.x/(nx*ny);
    var lo=vec3f(3.4e38);
    var hi=vec3f(-3.4e38);
    for(var s=0u;s<2u;s++){
        let m=slice_bound(k+s);
        for(var c=0u;c<4u;c++){
            let corner=(j+c/2u)*(nx+1u)+i+c%2u;
            let o=rays[2u*corner].xyz;
            let d=rays[2u*corner+1u].xyz;
            let t=(m-dot(frame.metric.xyz,o)-frame.metric.w)/dot(frame.metric.xyz,d);
            let p=o+d*t;
            lo=min(lo,p);
            hi=max(hi,p);
        }
    }
    let extent=hi-lo;
    let pad=1e-4*max(extent.x,max(extent.y,extent.z))+1e-5;
    lo-=vec3f(pad);
    hi+=vec3f(pad);
    let cap=frame.flags.y;
    var count=0u;
    for(var n=0u;n<frame.grid.w;n++){
        if touches(lights[n],lo,hi){
            if count<cap {indices[id.x*cap+count]=n;}
            count++;
        }
    }
    counts[id.x]=count;
}
