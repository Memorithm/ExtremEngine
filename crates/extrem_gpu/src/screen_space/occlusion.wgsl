// Horizon-based ambient occlusion. Each slice holds the view ray; the highest
// horizon on either side bounds the open arc, whose cosine-weighted integral
// is analytic. Appended to common.wgsl.
struct Visibility {
    extent:vec4f,
    values:array<f32>,
}
@group(0) @binding(2) var normal_plane:texture_2d<f32>;
@group(0) @binding(3) var<storage,read_write> traced:array<f32>;
@group(0) @binding(4) var<storage,read_write> filtered:Visibility;

fn facing(n:vec3f,v:vec3f)->vec3f{
    let c=dot(n,v);
    // Two-sided blades and interpolated normals past the silhouette.
    if c<-0.25 {return -n;}
    if c<0.0 {return normalize(n-1.001*c*v);}
    return n;
}

// Integral of the open arc from the view ray to horizon h, normal at g.
fn arc(h:f32,g:f32)->f32{return 0.25*(cos(g)+2.0*h*sin(g)-cos(2.0*h-g));}

fn horizon_visibility(px:vec2u)->f32{
    let depth=textureLoad(depth_plane,px,0);
    if depth>=1.0 {return 1.0;}
    let raw=textureLoad(normal_plane,px,0).xyz;
    if dot(raw,raw)<0.25 {return 1.0;}
    let pixel=vec2f(px)+0.5;
    let p=relative(pixel,depth);
    let v=towards_eye(pixel,p);
    let n=facing(normalize(raw),v);
    let basis=basis_of(v);
    let radius=view.occlusion.x;
    let slices=u32(view.occlusion.y);
    let steps=u32(view.occlusion.z);
    let rank=tile_rank(px);
    let pattern=over_time((vec2f(f32(rank),f32(tile_rank(px+vec2u(1u,2u))))+0.5)/16.0);
    let spin=pattern.x;
    let phase=pattern.y;
    let clip=view.project*vec4f(p,1.0);
    let reach=max(view.size.x,view.size.y);
    var open=0.0;
    var total=0.0;
    for(var i=0u;i<slices;i++){
        let phi=PI*(f32(i)+spin)/f32(slices);
        let d=basis*vec2f(cos(phi),sin(phi));
        let axis=cross(v,d);
        let in_slice=n-axis*dot(n,axis);
        let weight=length(in_slice);
        if weight<1e-3 {continue;}
        let m=in_slice/weight;
        let g=atan2(dot(m,d),dot(m,v));
        // Exact screen direction and pixel length of one metre along d.
        let q=view.project*vec4f(d,0.0);
        let rate=(q.xy*clip.w-clip.xy*q.w)/(clip.w*clip.w)*vec2f(0.5,-0.5)*view.size.xy;
        let speed=length(rate);
        let length_px=min(radius*speed,reach);
        // Cosine of the tangent plane towards +d; its negative towards -d.
        let low=-sin(g);
        let along=cos(g)*d-sin(g)*v;
        var horizon=vec2f(low,-low);
        if length_px>1.0 {
            let direction=rate/speed;
            for(var side=0;side<2;side++){
                let way=select(-1.0,1.0,side==0);
                let base=horizon[side];
                var best=base;
                for(var j=0u;j<steps;j++){
                    let t=(f32(j)+phase)/f32(steps);
                    let at=floor(pixel+way*direction*(1.0+t*t*(length_px-1.0)));
                    if any(at<vec2f(0.0)) || any(at>=view.size.xy) {break;}
                    let z=textureLoad(depth_plane,vec2u(at),0);
                    if z>=1.0 {continue;}
                    let s=relative(at+0.5,z)-p;
                    let distance=length(s);
                    // Keep the sample's height over the tangent plane while
                    // turning it into the slice: flat ground never occludes.
                    let height=dot(s,n);
                    if height<=0.002*distance || distance>=radius {continue;}
                    let rise=min(height/weight,distance);
                    let run=sqrt(distance*distance-rise*rise);
                    let turned=(way*run*along+rise*m)/distance;
                    let fade=clamp(2.0*(1.0-distance/radius),0.0,1.0);
                    best=max(best,mix(base,dot(turned,v),fade));
                }
                horizon[side]=best;
            }
        }
        let right=min(acos(clamp(horizon.x,-1.0,1.0)),g+0.5*PI);
        let left=max(-acos(clamp(horizon.y,-1.0,1.0)),g-0.5*PI);
        open+=weight*(arc(right,g)+arc(left,g));
        total+=weight*(arc(g+0.5*PI,g)+arc(g-0.5*PI,g));
    }
    if total<=0.0 {return 1.0;}
    return clamp(open/total,0.0,1.0);
}

@compute @workgroup_size(8,8)
fn trace_occlusion(@builtin(global_invocation_id) id:vec3u){
    let size=vec2u(view.size.xy);
    if any(id.xy>=size) {return;}
    traced[id.y*size.x+id.x]=horizon_visibility(id.xy);
}

// Averages the 4x4 slice pattern over neighbours of the same surface.
@compute @workgroup_size(8,8)
fn filter_occlusion(@builtin(global_invocation_id) id:vec3u){
    let size=vec2u(view.size.xy);
    if any(id.xy>=size) {return;}
    if all(id.xy==vec2u(0u)) {filtered.extent=vec4f(view.size.xy,1.0,0.0);}
    let at=id.y*size.x+id.x;
    let depth=textureLoad(depth_plane,id.xy,0);
    if depth>=1.0 {filtered.values[at]=1.0;return;}
    let pixel=vec2f(id.xy)+0.5;
    let p=relative(pixel,depth);
    let n=textureLoad(normal_plane,id.xy,0).xyz;
    let tolerance=2.0*length(relative(pixel+vec2f(1.0,0.0),depth)-p);
    var sum=0.0;
    var total=0.0;
    for(var y=-2;y<=2;y++){
        for(var x=-2;x<=2;x++){
            let q=vec2i(id.xy)+vec2i(x,y);
            if any(q<vec2i(0)) || any(q>=vec2i(size)) {continue;}
            let z=textureLoad(depth_plane,q,0);
            if z>=1.0 {continue;}
            let offset=relative(vec2f(q)+0.5,z)-p;
            let plane=dot(offset,n)/tolerance;
            let same=max(dot(n,textureLoad(normal_plane,q,0).xyz),0.0);
            let w=TILE_FILTER[x+2]*TILE_FILTER[y+2]*exp(-plane*plane)*pow(same,16.0)+1e-6;
            sum+=w*traced[u32(q.y)*size.x+u32(q.x)];
            total+=w;
        }
    }
    filtered.values[at]=clamp(sum/total,0.0,1.0);
}
