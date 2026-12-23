// Screen-space reflections. The opaque pass left, per pixel, its shading
// normal, roughness and the weight it gave to the environment's specular
// radiance. Rays drawn from the GGX lobe march the depth plane; each hit
// replaces the environment along that ray by the scene radiance found there.
// Rays that leave the screen, pass behind objects or reach a back face keep
// the environment. Appended to common.wgsl and ibl/sample.wgsl.
@group(0) @binding(2) var normal_plane:texture_2d<f32>;
@group(0) @binding(5) var scene_color:texture_2d<f32>;
@group(0) @binding(6) var surface_plane:texture_2d<f32>; // shading normal, roughness
@group(0) @binding(7) var weight_plane:texture_2d<f32>;  // specular weight
@group(0) @binding(8) var traced_out:texture_storage_2d<rgba16float,write>;
@group(0) @binding(9) var traced:texture_2d<f32>;
@group(0) @binding(10) var environment_plane:texture_2d<f32>; // radiance that weight was applied to

struct Probe {
    behind:bool, // the ray is behind the depth plane here
    hit:bool,    // and close enough to have touched the surface
    pixel:vec2u,
}

fn probe_at(from_ndc:vec3f,delta:vec3f,u:f32)->Probe{
    let ndc=from_ndc+delta*u;
    let at=(ndc.xy*vec2f(0.5,-0.5)+0.5)*view.size.xy;
    let px=vec2u(clamp(at,vec2f(0.0),view.size.xy-1.0));
    let scene=textureLoad(depth_plane,px,0);
    if scene>=1.0 || ndc.z<=scene {return Probe(false,false,px);}
    let gap=length(relative(at,ndc.z)-relative(at,scene));
    return Probe(true,gap<view.march.y,px);
}

// Hit pixel and confidence (0 when the ray finds nothing).
fn march(p:vec3f,d:vec3f,jitter:f32)->vec3f{
    let start=view.project*vec4f(p,1.0);
    var reach=view.march.x;
    let step=view.project*vec4f(d,0.0);
    // Stay in front of the near plane: w and z are linear along the ray.
    if step.w<0.0 {reach=min(reach,-0.98*start.w/step.w);}
    if step.z<0.0 {reach=min(reach,-0.99*start.z/step.z);}
    let end=start+step*reach;
    let a=start.xyz/start.w;
    var delta=end.xyz/end.w-a;
    // Clip to the screen.
    var keep=1.0;
    for(var i=0;i<2;i++){
        if delta[i]>1e-9 {keep=min(keep,(1.0-a[i])/delta[i]);}
        if delta[i]< -1e-9 {keep=min(keep,(-1.0-a[i])/delta[i]);}
    }
    delta*=max(keep,0.0);
    let length_px=length(delta.xy*0.5*view.size.xy);
    if length_px<1.5 {return vec3f(0.0);}
    let count=min(view.march.z,ceil(length_px));
    let first=1.0/length_px;
    var before=first;
    var in_front=true;
    for(var i=0.0;i<count;i+=1.0){
        let u=first+(1.0-first)*(i+jitter)/count;
        var found=probe_at(a,delta,u);
        if found.behind && (in_front || found.hit) {
            // Bisect towards the first crossing of the visible surface.
            let entering=in_front;
            var lo=before;
            var hi=u;
            for(var k=0;k<6;k++){
                let mid=0.5*(lo+hi);
                let t=probe_at(a,delta,mid);
                if (entering && t.behind) || (!entering && t.hit) {hi=mid;found=t;} else {lo=mid;}
            }
            if found.hit {
                let facing=textureLoad(normal_plane,found.pixel,0).xyz;
                if dot(facing,d)>=0.0 {return vec3f(0.0);}
                let uv=(vec2f(found.pixel)+0.5)*view.size.zw;
                let border=min(min(uv.x,1.0-uv.x),min(uv.y,1.0-uv.y));
                let hit=relative(vec2f(found.pixel)+0.5,textureLoad(depth_plane,found.pixel,0));
                let far=length(hit-p)/view.march.x;
                let trust=smoothstep(0.0,0.06,border)*(1.0-smoothstep(0.8,1.0,far));
                return vec3f(vec2f(found.pixel),trust);
            }
            // Entered deeper than the thickness: the ray passes behind an
            // object and may still touch what stands further along.
        }
        in_front=!found.behind;
        before=u;
    }
    return vec3f(0.0);
}

fn radical_inverse(i:u32)->f32{return f32(reverseBits(i))*2.3283064365386963e-10;}

// Half vector of a visible GGX normal, in world space.
fn visible_normal(n:vec3f,v:vec3f,alpha:f32,xi:vec2f)->vec3f{
    let t=basis_of(n);
    let local=vec3f(dot(v,t[0]),dot(v,t[1]),max(dot(v,n),1e-3));
    let vh=normalize(vec3f(alpha*local.xy,local.z));
    let lateral=dot(vh.xy,vh.xy);
    let t1=select(vec3f(1.0,0.0,0.0),vec3f(-vh.y,vh.x,0.0)*inverseSqrt(max(lateral,1e-12)),lateral>1e-12);
    let t2=cross(vh,t1);
    let r=sqrt(xi.x);
    let phi=2.0*PI*xi.y;
    let x=r*cos(phi);
    let s=0.5*(1.0+vh.z);
    let y=mix(sqrt(max(1.0-x*x,0.0)),r*sin(phi),s);
    let nh=x*t1+y*t2+sqrt(max(1.0-x*x-y*y,0.0))*vh;
    let h=normalize(vec3f(alpha*nh.xy,max(nh.z,1e-6)));
    return t[0]*h.x+t[1]*h.y+n*h.z;
}

fn reflects(weight:vec4f,roughness:f32)->bool{
    return max(weight.r,max(weight.g,weight.b))>1e-4 && roughness<view.limit.x;
}

// Mean change of specular radiance over the lobe, before the weight.
@compute @workgroup_size(8,8)
fn trace_reflections(@builtin(global_invocation_id) id:vec3u){
    let size=vec2u(view.size.xy);
    if any(id.xy>=size) {return;}
    let surface=textureLoad(surface_plane,id.xy,0);
    let weight=textureLoad(weight_plane,id.xy,0);
    let depth=textureLoad(depth_plane,id.xy,0);
    if depth>=1.0 || !reflects(weight,surface.w) {
        textureStore(traced_out,id.xy,vec4f(0.0));
        return;
    }
    let pixel=vec2f(id.xy)+0.5;
    let p=relative(pixel,depth);
    let v=towards_eye(pixel,p);
    let n=normalize(surface.xyz);
    let ground=textureLoad(normal_plane,id.xy,0).xyz;
    let roughness=surface.w;
    // One pixel of clearance hides the stairs of the depth plane.
    let origin=p+ground*length(relative(pixel+vec2f(1.0,0.0),depth)-p);
    let rank=tile_rank(id.xy);
    let phase=over_time(vec2f((f32(tile_rank(id.xy+vec2u(1u,2u)))+0.5)/16.0)).x;
    let rays=select(u32(view.march.w),1u,roughness<0.04);
    let trust=1.0-smoothstep(0.75*view.limit.x,view.limit.x,roughness);
    // The surface saw the distant environment occluded and scaled to the light
    // around it; what a hit replaces along its own ray carries the same change.
    let distant=ibl_specular(p+view.eye.xyz,reflect(-v,n),roughness);
    let change=min(textureLoad(environment_plane,id.xy,0).rgb/max(distant,vec3f(1e-6)),vec3f(64.0));
    var sum=vec3f(0.0);
    var count=0.0;
    for(var i=0u;i<rays;i++){
        let k=i*16u+rank;
        let xi=vec2f((f32(k)+0.5)/f32(16u*rays),radical_inverse(k)+0.5/f32(16u*rays));
        let h=visible_normal(n,v,roughness*roughness,over_time(xi));
        let d=reflect(-v,h);
        if dot(d,n)<=0.0 {continue;}
        count+=1.0;
        if dot(d,ground)<=0.0 {continue;}
        let hit=march(origin,d,phase);
        if hit.z<=0.0 {continue;}
        let found=textureLoad(scene_color,vec2u(hit.xy),0).rgb;
        let missing=ibl_specular(p+view.eye.xyz,d,0.5*roughness)*change;
        sum+=hit.z*(found-missing);
    }
    textureStore(traced_out,id.xy,vec4f(sum*trust/max(count,1.0),1.0));
}

@vertex
fn vs_composite(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(f32(i32(i&1u)*4-1),f32(i32(i>>1u)*4-1),0.0,1.0);
}

fn brightness(c:vec3f)->f32{return dot(max(c,vec3f(0.0)),vec3f(0.2126,0.7152,0.0722));}

// Filters the lobe samples over neighbours that share the surface and adds
// the weighted change to the scene. Mirrors are left unfiltered.
@fragment
fn fs_composite(@builtin(position) at:vec4f)->@location(0) vec4f{
    let px=vec2u(at.xy);
    let surface=textureLoad(surface_plane,px,0);
    let weight=textureLoad(weight_plane,px,0);
    let depth=textureLoad(depth_plane,px,0);
    if depth>=1.0 || !reflects(weight,surface.w) {discard;}
    let p=relative(at.xy,depth);
    let n=normalize(surface.xyz);
    let size=vec2i(view.size.xy);
    let tolerance=2.0*length(relative(at.xy+vec2f(1.0,0.0),depth)-p);
    let spread=smoothstep(0.04,0.2,surface.w);
    // Never remove more than the environment contributed here.
    let environment=textureLoad(environment_plane,px,0).rgb;
    var samples:array<vec4f,25>;
    var typical=0.0;
    var total=0.0;
    for(var i=0;i<25;i++){
        let offset=vec2i(i%5,i/5)-2;
        let q=vec2i(px)+offset;
        samples[i]=vec4f(0.0);
        if any(q<vec2i(0)) || any(q>=size) {continue;}
        var w=TILE_FILTER[offset.x+2]*TILE_FILTER[offset.y+2];
        if any(offset!=vec2i(0)) {
            if spread<=0.0 {continue;}
            let other=textureLoad(surface_plane,q,0);
            let plane=dot(relative(vec2f(q)+0.5,textureLoad(depth_plane,q,0))-p,n)/tolerance;
            let turn=max(dot(n,other.xyz),0.0);
            let gloss=(other.w-surface.w)/0.1;
            w*=spread*exp(-plane*plane-gloss*gloss)*pow(turn,mix(256.0,32.0,surface.w));
        }
        let s=textureLoad(traced,q,0);
        w*=s.a;
        samples[i]=vec4f(s.rgb,w);
        typical+=w*log2(brightness(environment+s.rgb)+1e-4);
        total+=w;
    }
    if total<=0.0 {discard;}
    // A few rays landing on the sun's glint must not print the tile pattern:
    // bound each sample by sixteen times the typical radiance around it.
    let limit=16.0*exp2(typical/total);
    var sum=vec3f(0.0);
    for(var i=0;i<25;i++){
        let s=samples[i];
        let lit=brightness(environment+s.rgb);
        let keep=select(1.0,limit/max(lit,1e-6),spread>0.0 && lit>limit);
        sum+=s.w*((environment+s.rgb)*keep-environment);
    }
    return vec4f(max(sum/total,-environment)*weight.rgb,0.0);
}
