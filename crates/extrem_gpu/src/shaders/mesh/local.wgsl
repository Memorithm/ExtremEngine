// Photometric local lights (point, spot, sphere, rectangle) looked up through
// the main camera's view clusters. See `local_light.rs` for units.
struct LocalFrame {
    view_projection:mat4x4f,
    metric:vec4f,
    grid:vec4u,
    params:vec4f,
    flags:vec4u,
}
struct LocalLight {
    position:vec4f,
    color:vec4f,
    axis:vec4f,
    right:vec4f,
    up:vec4f,
}
@group(0) @binding(2) var<uniform> local_frame:LocalFrame;
@group(0) @binding(3) var<storage,read> local_lights:array<LocalLight>;
@group(0) @binding(4) var<storage,read> cluster_counts:array<u32>;
@group(0) @binding(5) var<storage,read> cluster_lights:array<u32>;

// Shadow views of the local lights, tiles of one layer of the shared
// shadow array. See `MeshRenderer::plan_local_shadows`.
struct ShadowSlot {
    matrix:mat4x4f,
    rect:vec4f,  // tile origin and size in atlas UV, world texel per metre
    clamp:vec4f, // tile UV inset by one texel
}
struct LocalShadows {
    header:vec4u, // layer, view count, atlas side
    slots:array<ShadowSlot,64>,
}
@group(1) @binding(16) var<uniform> local_shadows:LocalShadows;

// Fraction of the light reaching p, 1 without a shadow view. Points and
// spheres pick the cube face of the major axis, in `CUBE_FACES` order.
fn local_shadow(light:LocalLight,p:vec3f,n:vec3f,l:vec3f,d:f32)->f32{
    if light.up.w<0.0 {return 1.0;}
    let first=u32(light.up.w);
    if first>=local_shadows.header.y {return 1.0;}
    let nl=max(dot(n,l),0.0);
    // Offset along the normal by about one shadow texel at this distance.
    // The six faces of a point light share one tile size.
    let q=p+n*(1.5*d*local_shadows.slots[first].rect.w*(1.0-0.5*nl));
    var slot=first;
    let kind=light.color.w;
    if kind==0.0 || kind==2.0 {
        // Pick the face from the offset point, which is the one projected.
        let a=q-light.position.xyz;
        let m=abs(a);
        if m.x>=m.y && m.x>=m.z {slot+=select(1u,0u,a.x>0.0);}
        else if m.y>=m.z {slot+=select(3u,2u,a.y>0.0);}
        else {slot+=select(5u,4u,a.z>0.0);}
    }
    if slot>=local_shadows.header.y {return 1.0;}
    let s=local_shadows.slots[slot];
    let clip=s.matrix*vec4f(q,1);
    if clip.w<=0.0 {return 1.0;}
    let ndc=clip.xyz/clip.w;
    if ndc.z>=1.0 || any(abs(ndc.xy)>vec2f(1)) {return 1.0;}
    let uv=s.rect.xy+(ndc.xy*vec2f(0.5,-0.5)+0.5)*s.rect.z;
    let texel=1.0/f32(local_shadows.header.z);
    let reference=ndc.z-(0.00005+0.0002*(1.0-nl));
    let layer=i32(local_shadows.header.x);
    var lit=0.0;
    for(var i=0u;i<4u;i++){
        let o=vec2f(f32(i&1u)-0.5,f32(i>>1u)-0.5)*texel;
        let at=clamp(uv+o,s.clamp.xy,s.clamp.zw);
        lit+=textureSampleCompareLevel(cascade_map,cascade_compare,at,layer,reference);
    }
    return lit*0.25;
}

const NO_CLUSTER=0xffffffffu;

fn local_cluster(p:vec3f)->u32{
    if local_frame.flags.x==0u {return NO_CLUSTER;}
    let clip=local_frame.view_projection*vec4f(p,1);
    if clip.w<=0.0 {return NO_CLUSTER;}
    let ndc=clip.xy/clip.w;
    if any(abs(ndc)>=vec2f(1)) {return NO_CLUSTER;}
    let m=dot(local_frame.metric.xyz,p)+local_frame.metric.w;
    let near=local_frame.params.x;
    let far=local_frame.params.y;
    var s=(m-near)/(far-near);
    if local_frame.params.w==0.0 {
        if m<=0.0 {return NO_CLUSTER;}
        s=log(m/near)/log(far/near);
    }
    if s<0.0 || s>=1.0 {return NO_CLUSTER;}
    let g=local_frame.grid;
    let i=min(u32((ndc.x+1.0)*0.5*f32(g.x)),g.x-1u);
    let j=min(u32((1.0-ndc.y)*0.5*f32(g.y)),g.y-1u);
    let k=min(u32(s*f32(g.z)),g.z-1u);
    return (k*g.y+j)*g.x+i;
}

fn local_window(d:f32,range:f32)->f32{
    let r=d/range;
    let w=clamp(1.0-r*r*r*r,0.0,1.0);
    return w*w;
}

// Projected solid angle of a rectangle seen from p, clamped at the horizon.
fn local_rect_factor(light:LocalLight,p:vec3f,n:vec3f)->f32{
    let c=light.position.xyz;
    let r=light.right.xyz*light.axis.w;
    let u=light.up.xyz*light.right.w;
    var q=array<vec3f,4>(
        normalize(c-r-u-p),normalize(c+r-u-p),normalize(c+r+u-p),normalize(c-r+u-p));
    var f=vec3f(0);
    for(var i=0u;i<4u;i++){
        let a=q[i];
        let b=q[(i+1u)%4u];
        let theta=acos(clamp(dot(a,b),-1.0,1.0));
        f+=normalize(cross(a,b))*theta;
    }
    f*=0.5;
    return max(dot(f,n)*sign(dot(f,c-p)),0.0);
}

// Radiance of one light, in cd/m² before exposure.
fn local_one(light:LocalLight,p:vec3f,n:vec3f,v:vec3f,base:vec3f,rough:f32,metal:f32,glossy:bool)->vec3f{
    let to=light.position.xyz-p;
    let d=length(to);
    let reach=local_window(d,light.position.w);
    if reach<=0.0 {return vec3f(0);}
    let w=reach*local_shadow(light,p,n,to/max(d,1e-9),d);
    if w<=0.0 {return vec3f(0);}
    let kind=light.color.w;
    let r=reflect(-v,n);
    var e=0.0;
    var spec_dir=to/max(d,1e-9);
    var spec_e=0.0;
    var size=0.0;
    if kind==3.0 {
        if dot(light.axis.xyz,-to)<=0.0 {return vec3f(0);}
        e=local_rect_factor(light,p,n)*w;
        // Representative point: the reflected ray's hit, clamped to the rectangle.
        var q=light.position.xyz;
        let facing=dot(r,light.axis.xyz);
        if facing< -1e-4 {
            let hit=p+r*(dot(to,light.axis.xyz)/facing)-light.position.xyz;
            q+=light.right.xyz*clamp(dot(hit,light.right.xyz),-light.axis.w,light.axis.w)
              +light.up.xyz*clamp(dot(hit,light.up.xyz),-light.right.w,light.right.w);
        }
        let dq=max(length(q-p),1e-4);
        spec_dir=(q-p)/dq;
        let area=4.0*light.axis.w*light.right.w;
        spec_e=area*max(dot(-spec_dir,light.axis.xyz),0.0)*max(dot(n,spec_dir),0.0)*w/(dq*dq);
        size=max(light.axis.w,light.right.w);
    } else {
        var radius=0.0;
        if kind==2.0 {radius=light.axis.w;}
        let dist=max(max(d,radius),1e-4);
        let l=to/max(d,1e-9);
        var angular=1.0;
        if kind==1.0 {
            let t=clamp((dot(-l,light.axis.xyz)-light.axis.w)/(light.right.w-light.axis.w),0.0,1.0);
            angular=t*t;
        }
        e=max(dot(n,l),0.0)*angular*w/(dist*dist);
        spec_e=e;
        if kind==2.0 {
            let toward=dot(to,r)*r-to;
            spec_dir=normalize(to+toward*clamp(radius/max(length(toward),1e-6),0.0,1.0));
            size=radius;
        }
    }
    if !glossy {return light.color.rgb*base*(e/3.14159265);}
    let h=safe_unit(spec_dir+v);
    let nv=clamp(dot(n,v),0.0001,1.0);
    let nl=clamp(dot(n,spec_dir),0.0,1.0);
    let nh=clamp(dot(n,h),0.0,1.0);
    let vh=clamp(dot(v,h),0.0,1.0);
    let f0=mix(vec3f(0.04),base,metal);
    let fresnel=f0+(vec3f(1.0)-f0)*pow(1.0-vh,5.0);
    let alpha=rough*rough;
    // Area lights widen the lobe and keep its energy.
    let wide=clamp(alpha+size/(2.0*max(d,1e-4)),alpha,1.0);
    let a2=wide*wide;
    let dd=nh*nh*(a2-1.0)+1.0;
    let distribution=a2/(3.14159265*dd*dd)*(alpha*alpha)/a2;
    let k=(rough+1.0)*(rough+1.0)/8.0;
    let smith=0.25/((nv*(1.0-k)+k)*(nl*(1.0-k)+k));
    let diffuse=(vec3f(1.0)-fresnel)*(1.0-metal)*base/3.14159265;
    var specular=distribution*smith*fresnel*spec_e;
    if nl<=0.0 {specular=vec3f(0);}
    return light.color.rgb*(diffuse*e+specular);
}

// Pre-exposed radiance of every local light reaching p. Zero without lights.
fn local_radiance(p:vec3f,n:vec3f,v:vec3f,base:vec3f,rough:f32,metal:f32,glossy:bool)->vec3f{
    let count=local_frame.grid.w;
    if count==0u {return vec3f(0);}
    var sum=vec3f(0);
    let cluster=local_cluster(p);
    let cap=local_frame.flags.y;
    if cluster!=NO_CLUSTER && cluster_counts[cluster]<=cap {
        let listed=cluster_counts[cluster];
        for(var i=0u;i<listed;i++){
            sum+=local_one(local_lights[cluster_lights[cluster*cap+i]],p,n,v,base,rough,metal,glossy);
        }
    } else {
        for(var i=0u;i<count;i++){
            sum+=local_one(local_lights[i],p,n,v,base,rough,metal,glossy);
        }
    }
    return sum*local_frame.params.z;
}
