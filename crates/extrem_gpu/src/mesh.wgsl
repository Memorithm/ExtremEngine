// Opaque vertex-color material with one directional Blinn-Phong light.
// Specular intensity 0 or shininess 0 reproduces the prior Lambert path.
struct Mark {
    origin:vec4f, // centre + radius
    response:vec4f, // intensity, type, reserved
}
struct FrameUniforms {
    view_projection: mat4x4<f32>,
    light_direction_intensity: vec4<f32>,
    light_color_ambient: vec4<f32>,
    camera_position_specular: vec4<f32>,
    options:vec4f,
    sun:mat4x4f,
    weather:vec4f,
    flame:vec4f,
    viewport:vec4f,
    volume:vec4f, // plume enabled, turbidity, foam enabled, bed available
    pool:vec4f, // centre XZ, reciprocal extents
    landscape:vec4f, // diffuse bounce, wind, detail map, pool present
    film_grid:vec4f, // world XZ corner, inverse cell size, enabled
    solar:vec4f, // unit solar direction, enabled
    air:vec4f, // fog, shafts, storm, lightning pulse
    vortex:vec4f, // centre XZ, enabled, prevailing Z
    season:vec4f, // season, soil moisture, snow, drought
    lunar:vec4f, // direction, phase index
    optics:vec4f, // celestial glints, stars, reserved
    history:vec4u,
    marks:array<Mark,88>,
    column:array<vec4f,16>,
    strike:vec4f,event:vec4f,potential:array<vec4u,64>,
    scar:vec4u,bark_cells:array<vec4u,2>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

@group(2) @binding(0) var mirror_map:texture_2d<f32>;
@group(2) @binding(1) var edge_sampler:sampler;
@group(2) @binding(2) var plume:texture_3d<f32>;
@group(2) @binding(4) var reactor:texture_3d<f32>;
@group(2) @binding(3) var rain_film:texture_2d<f32>;
@group(3) @binding(0) var bed_color:texture_2d<f32>;
@group(3) @binding(1) var bed_depth:texture_depth_2d;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) surface: vec4f,
    @location(4) local: vec3f,
    @location(5) local_normal: vec3f,
    @location(6) basis_x:vec3f,
    @location(7) basis_y:vec3f,
    @location(8) basis_z:vec3f,
};

@group(1) @binding(3) var water_map:texture_2d<f32>;

// Align the wave grid's endpoints with the first and last texel centres.
fn water_uv(uv:vec2f)->vec2f{
    let size=vec2f(textureDimensions(water_map));
    return (clamp(uv,vec2f(0),vec2f(1))*(size-1.0)+0.5)/size;
}

// Wind is evaluated from rest positions so neighbouring triangles share the
// same displaced edge. The root is fixed. CPU bounds reserve 16 cm per axis.

// Same bounded tangential and inward field as Front::wind_at.
fn flow(p:vec3f)->vec2f{
    if frame.vortex.z==0.0 {return vec2f(frame.weather.z,frame.vortex.w);}
    let d=p.xz-frame.vortex.xy;
    return vec2f(-d.y-0.14*d.x,d.x-0.14*d.y)*(64.0/max(16.0,dot(d,d)));
}

fn wind_at(p:vec3f,local_y:f32,height:f32)->vec3f{
    let t=frame.weather.x;
    let wind=clamp(frame.weather.z/4.0,-1.0,1.0)*frame.landscape.y;
    let tip=smoothstep(0.06,1.0,local_y+0.5);
    let wave=sin(t*1.9+p.z*1.2+p.x*0.68);
    let flutter=sin(dot(p,vec3f(9.2,3.8,11.3))+t*6.8);
    if frame.solar.w>0.0 {
        let v=flow(p);
        let b=v/max(4.0,length(v))*frame.landscape.y*tip*min(1.0,height*0.3);
        return vec3f(b.x,0,b.y)*0.15*(0.62+0.26*wave+0.12*flutter);
    }
    let bend=0.15*min(1.0,height*0.3)*wind*tip;
    return vec3f(0.56+0.31*wave+0.12*flutter,0.0,0.16*wave+0.1*flutter)*bend;
}

// The same rest-space threshold controls visibility in both passes.
fn burning_tree()->bool{
    return frame.history.x>0u && frame.marks[0].response.y==7.;
}
fn local_scar()->bool{return burning_tree() && frame.scar.x!=0u;}
fn bark_value(i:u32)->f32{
    let packed=frame.bark_cells[i/16u][(i/4u)%4u];
    return f32((packed>>((i%4u)*8u))&255u)/255.;
}
fn char_at(t:f32)->f32{
    let x=clamp(t,0.,1.)*31.;
    let i=min(u32(x),30u);
    return mix(bark_value(i),bark_value(i+1u),x-f32(i));
}
fn scar_source()->vec3f{
    return vec3f(.095,frame.marks[0].origin.w*f32(frame.scar.y)/31.,.274);
}
fn consumed(center:vec3f,pos:vec3f,color:vec3f)->f32{
    if !burning_tree(){return 0.;}
    let m=frame.marks[0];
    if distance(center,m.origin.xyz+vec3f(0,m.origin.w*.5,0))>.005{return 0.;}
    if local_scar(){return select(0.,2.,color.g>color.r);}
    let rank=pos.y+.5+.22*length(pos.xz)+.065*sin(pos.x*46.+pos.y*27.)+.037*sin(pos.z*57.);
    let front=m.response.x*1.52-rank-.07;
    let damage=smoothstep(-.06,.14,front);
    return select(damage,2.+damage,color.g>color.r);
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) material: vec4<f32>,
) -> VertexOutput {
    let model = mat4x4<f32>(model_0, model_1, model_2, model_3);
    let c0 = model_0.xyz;
    let c1 = model_1.xyz;
    let c2 = model_2.xyz;
    let cof0 = cross(c1, c2);
    let cof1 = cross(c2, c0);
    let cof2 = cross(c0, c1);
    let orientation = select(-1.0, 1.0, dot(c0, cof0) >= 0.0);
    let normal_matrix = mat3x3<f32>(
        cof0 * orientation,
        cof1 * orientation,
        cof2 * orientation,
    );
    var world_position = model * vec4<f32>(position, 1.0);
    if material.w==6.0 {
        let uv=water_uv(position.xz+0.5);
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        world_position.y+=(height*255.0-128.0)/1200.0;
    }
    if material.w==8.0 {world_position+=vec4f(wind_at(world_position.xyz,position.y,length(c1)),0);}
    var output: VertexOutput;
    output.basis_x=safe_unit(c0);
    output.basis_y=safe_unit(c1);
    output.basis_z=safe_unit(c2);
    output.clip_position = frame.view_projection * world_position;
    output.color = vec4<f32>(color, 1.0) * tint;
    if material.w==8. {output.color.a=consumed(model_3.xyz,position,color);}
    output.world_normal = normal_matrix * normal;
    output.world_position = world_position.xyz;
    output.surface = material;
    output.local = position * vec3f(length(c0),length(c1),length(c2));
    output.local_normal = select(normal,vec3f(position.xz+0.5,0),material.w==6.0);
    return output;
}

@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var albedo_map: texture_2d<f32>;
@group(1) @binding(2) var albedo_sampler: sampler;

@group(1) @binding(4) var sun_flux:texture_2d<f32>;
@group(1) @binding(5) var detail_map:texture_2d<f32>;
@group(1) @binding(6) var measured:texture_2d_array<f32>;
@group(1) @binding(7) var transport:texture_2d<f32>;

struct SunVertex {
    @builtin(position) pos:vec4f,
    @location(0) diffuse:vec3f,
    @location(1) normal:vec3f,
    @location(2) elevation:f32,
    @location(3) burn:f32,
}
@vertex
fn vs_sun(@location(0) position:vec3f,@location(1) color:vec3f,@location(2) normal:vec3f,
          @location(3) a:vec4f,@location(4) b:vec4f,
          @location(5) c:vec4f,@location(6) d:vec4f,
          @location(7) tint:vec4f,@location(8) surface:vec4f)->SunVertex{
    if surface.y==0.0 || surface.w==6.0 || surface.w==7.0{
        return SunVertex(vec4f(0,0,2,1),vec3f(0),vec3f(0,1,0),0.0,0.0);
    }
    var world=mat4x4f(a,b,c,d)*vec4f(position,1);
    if surface.w==8.0{world+=vec4f(wind_at(world.xyz,position.y,length(b.xyz)),0);}
    let cof=mat3x3f(cross(b.xyz,c.xyz),cross(c.xyz,a.xyz),cross(a.xyz,b.xyz));
    let n=cof*normal*sign(dot(a.xyz,cof[0]));
    return SunVertex(frame.sun*world,tint.rgb*color*(1.0-surface.z),n,world.y,select(0.,consumed(d.xyz,position,color),surface.w==8.));
}
fn oct_sign(v:vec2f)->vec2f{return select(vec2f(-1),vec2f(1),v>=vec2f(0));}
@fragment
fn fs_sun(f:SunVertex)->@location(0) vec4f{
    if f.burn>2.8 {discard;}
    // Keep opaque depth even for surfaces that should not emit into air.
    if frame.landscape.x==0.0 || (frame.landscape.w>0.0 && f.elevation<frame.weather.w){return vec4f(0);}
    let n=safe_unit(f.normal);
    var oct=n.xy/max(dot(abs(n),vec3f(1)),0.00001);
    if n.z<0.0 {oct=(1.0-abs(oct.yx))*oct_sign(oct);}
    let code=round((oct*0.5+0.5)*15.0);
    return vec4f(f.diffuse,(code.x+16.0*code.y)/255.0);
}

const DISK=array<vec2f,12>(
    vec2f(0.20,0.05),vec2f(-0.25,0.25),vec2f(0.03,-0.46),vec2f(0.33,0.42),
    vec2f(-0.60,-0.10),vec2f(0.56,-0.36),vec2f(-0.19,0.70),vec2f(-0.36,-0.69),
    vec2f(0.80,0.29),vec2f(-0.83,0.34),vec2f(0.41,-0.86),vec2f(0.34,0.92)
);

// Reconstruct the displacement to each sun-visible patch in world space.
// Collect both primary and re-reflected patch radiance. Only the front depth layer is known.
fn bounce_light(point:vec3f,n:vec3f)->vec3f{
    if frame.landscape.x==0.0 || frame.options.x==0.0 {return vec3f(0);}
    let rows=transpose(frame.sun);
    let axes=mat3x3f(rows[0].xyz,rows[1].xyz,rows[2].xyz);
    let lens=vec3f(length(axes[0]),length(axes[1]),length(axes[2]));
    let basis=mat3x3f(axes[0]/lens.x,axes[1]/lens.y,axes[2]/lens.z);
    let pos=frame.sun*vec4f(point,1);
    let size=vec2i(textureDimensions(shadow_map));
    var sum=vec3f(0);
    for(var i=0u;i<12u;i++){
        let delta=DISK[i]*1.18;
        let uv=(pos.xy+delta*lens.xy)*vec2f(0.5,-0.5)+0.5;
        let at=vec2i(uv*vec2f(size));
        if any(at<vec2i(0)) || any(at>=size){continue;}
        let d=textureLoad(shadow_map,at,0);
        let ray=basis*vec3f(delta,(d-pos.z)/lens.z);
        let r2=dot(ray,ray);
        let receive=dot(n,ray);
        if receive<0.01 || r2>3.24 || d>=1.0 {continue;}
        let sample=textureLoad(sun_flux,at,0);
        let packed=u32(round(sample.w*255.0));
        let oct=vec2f(f32(packed&15u),f32(packed>>4u))/7.5-1.0;
        var normal=vec3f(oct,1.0-abs(oct.x)-abs(oct.y));
        if normal.z<0.0 {normal=vec3f((1.0-abs(oct.yx))*oct_sign(oct),normal.z);}
        let emit=max(0.0,dot(safe_unit(normal),-ray));
        let attenuation=receive*emit/(r2*(r2+0.13));
        let path=textureLoad(transport,at/4,0);
        let match_depth=1.-smoothstep(.06,.24,abs(path.a-d)/lens.z);
        let mid=vec2i(((uv+pos.xy*vec2f(.5,-.5)+.5)*.5)*vec2f(size));
        if all(mid>=vec2i(0)) && all(mid<size) && textureLoad(shadow_map,mid,0)+.07*lens.z<(d+pos.z)*.5 {continue;}
        sum+=path.rgb*match_depth*attenuation*(1.0-smoothstep(1.0,3.24,r2));
    }
    return min(sum*.12,vec3f(.68));
}

fn visibility(point: vec3f, nl: f32) -> f32 {
    if frame.options.x == 0.0 || nl <= 0.0 { return 1.0; }
    let pos = frame.sun * vec4f(point,1);
    let uv = pos.xy * vec2f(0.5,-0.5) + vec2f(0.5);
    let extent = vec2i(textureDimensions(shadow_map));
    let texel = vec2i(uv * vec2f(extent));
    let bias=0.00027+0.00115*(1.0-nl);
    // Estimate blocker separation and broaden only distant shadows.
    var penumbra=0.0;
    for(var i=0u;i<4u;i++){
        let at=clamp(texel+vec2i(DISK[i]*9.0),vec2i(0),extent-1);
        penumbra+=max(0.0,pos.z-textureLoad(shadow_map,at,0)-bias);
    }
    let radius=1.35+min(3.2,penumbra*11.0);
    var total=0.0;
    for(var i=0u;i<12u;i++){
        let at=clamp(vec2i(uv*vec2f(extent)+DISK[i]*radius),vec2i(0),extent-1);
        total+=select(0.0,1.0,pos.z<=textureLoad(shadow_map,at,0)+bias);
    }
    return total/12.0;
}

fn noise2(p:vec2f) -> f32 {
    let a = fract(vec3f(p.xyx) * vec3f(0.1031,0.1030,0.0973));
    let b = a + vec3f(dot(a,a.yzx + vec3f(33.33)));
    return fract((b.x+b.y)*b.z);
}

struct FinishSample {
    tint:vec3f,
    slope:vec2f,
    rough_delta:f32,
}

// Centred value noise with analytical slopes in lattice coordinates.
// Attenuate each octave separately once its cells are smaller than a pixel.
fn relief(uv:vec2f,footprint:vec2f,rate:vec2f)->vec3f{
    let span=footprint*rate;
    let weight=1.0-smoothstep(0.33,1.0,max(span.x,span.y));
    if weight==0.0 {return vec3f(0);}
    let p=uv*rate;
    let a=floor(p);
    let f=fract(p);
    let t=f*f*(3.0-2.0*f);
    let dt=6.0*f*(1.0-f);
    let h00=noise2(a);
    let h10=noise2(a+vec2f(1,0));
    let h01=noise2(a+vec2f(0,1));
    let h11=noise2(a+vec2f(1));
    let lo=mix(h00,h10,t.x);
    let hi=mix(h01,h11,t.x);
    let grad=vec2f(mix(h10-h00,h11-h01,t.y),hi-lo)*dt;
    return vec3f(mix(lo,hi,t.y)-0.5,grad)*weight;
}

// A second sampling basis breaks up the square lattice. Project both the
// footprint and the slope back along the same axes as the rotated stone.
fn oblique(uv:vec2f,footprint:vec2f,rate:vec2f)->vec3f{
    let turn=mat2x2f(vec2f(0.8,0.6),vec2f(-0.6,0.8));
    let span=footprint*0.8+footprint.yx*0.6;
    let r=relief(turn*uv,span,rate);
    return vec3f(r.x,transpose(turn)*r.yz);
}

// Coordinates and knot seeds are object-local. The same fibres and pores
// influence colour, micro-normal and roughness, including in the mirror.
fn pattern(uv:vec2f,footprint:vec2f,mode:f32,metal:f32,color:vec3f)->FinishSample{
    if mode==0.0 {
        if metal<0.55 {return FinishSample(vec3f(1),vec2f(0),0.0);}
        // Brushing changes slope much more across the machining direction
        // than along it. A slower patchy oxide layer scatters the highlights.
        let polish=oblique(uv,footprint,vec2f(9,8));
        let patina=relief(uv,footprint,vec2f(22,15));
        let brush=relief(uv,footprint,vec2f(76,3));
        let fine=relief(uv,footprint,vec2f(291,12));
        let oxide=smoothstep(0.045,0.56,polish.x+patina.x*0.67+brush.x*0.21);
        let line=brush.x*0.24+fine.x*0.23;
        let scratch=smoothstep(0.22,0.42,brush.x+fine.x*0.43);
        let sheen=1.0+line+polish.x*0.14-0.21*scratch;
        let slope=vec2f(0.048*brush.y+0.026*fine.y,0.005*brush.z)-patina.yz*0.009;
        return FinishSample(vec3f(sheen)-vec3f(0.07,0.16,0.23)*oxide,slope,
                            0.086*oxide+0.09*scratch-0.4*line-0.034);
    }
    if mode==1.0 {
        let q=uv.x*4.0+0.5;
        let plank=floor(q);
        let seed=noise2(vec2f(plank,5.3));
        let board=uv.y*0.43+0.74*seed;
        let course=noise2(vec2f(plank,floor(board)));
        let fade=1.0-smoothstep(0.025,0.077,footprint.x);
        let local=uv+vec2f(27.5*course,9.3*seed);
        // Curl longitudinal fibres around the knot, then cut through
        // elliptical growth rings at a different angle on each board.
        let along=uv.y*0.57+seed;
        let knot_id=vec2f(plank,floor(along));
        let delta=vec2f(fract(q)-0.3-0.4*noise2(knot_id),
                        (fract(along)-0.25-0.5*noise2(knot_id+vec2f(3,19)))*3.6);
        let radius=length(delta);
        let live=smoothstep(0.52,0.94,noise2(knot_id+0.9));
        let knot=(1.0-smoothstep(0.02,0.18,radius))*live;
        let bend=relief(local,footprint,vec2f(4.4,1.3));
        let curl=delta.x*live*(1.0-smoothstep(0.05,0.29,radius));
        let warp=0.050*bend.x+0.007*sin(3.1*uv.y+seed*6.0)+0.183*curl;
        let fibre_uv=local+vec2f(warp,0);
        let fibre_span=vec2f(footprint.x+footprint.y*0.07,footprint.y);
        let cut=fract(q)*0.25-0.13+warp+0.19*(course-0.5);
        let cross_section=length(vec2f(cut,0.031+0.052*seed));
        let split=relief(fibre_uv,fibre_span,vec2f(42,3.8));
        let fibres=relief(fibre_uv,fibre_span,vec2f(105,16));
        let pores=relief(fibre_uv,fibre_span,vec2f(236,44));
        let phase=cross_section*256.0+1.35*split.x+seed*22.0;
        let weight=1.0-smoothstep(0.004,0.015,fibre_span.x);
        let late=smoothstep(-0.46,0.94,sin(phase));
        let rings=(late-0.44)*weight;
        let wear=relief(local,footprint,vec2f(26,9.3));
        let pits=relief(local,footprint,vec2f(72,116));
        let flake=smoothstep(0.13,0.49,split.x+0.42*fibres.x+0.3*wear.x);
        let furrow=smoothstep(0.16,0.47,fibres.x+0.31*split.x+0.28*pores.x);
        // Filleted board edges, staggered ends and paired countersunk screws.
        let pos=fract(vec2f(q,board))-0.5;
        let edge=vec2f(0.5)-abs(pos);
        let dist=edge/vec2f(4,0.43);
        let width=clamp(footprint*0.5,vec2f(0.0007),vec2f(0.017));
        let seam=1.0-smoothstep(vec2f(0.0029)-width,vec2f(0.0051)+width,dist);
        let joint=max(seam.x,seam.y)*fade;
        let rim=(1.0-smoothstep(vec2f(0.003),vec2f(0.012)+width,dist))*(1.0-seam);
        let nd=(dist-vec2f(0.042,0.061))*select(vec2f(-1),vec2f(1),pos>vec2f(0));
        let nail=length(nd);
        let pix=min(0.01,max(footprint.x,footprint.y)*0.42);
        let pin=(1.0-smoothstep(0.005-pix,0.009+pix,nail))*fade;
        let head=(1.0-smoothstep(0.002-pix,0.006+pix,nail))*weight;
        let age=smoothstep(0.25,0.94,0.24+0.52*course+0.58*wear.x+0.35*split.x);
        let hue=mix(vec3f(0.98,0.91,0.76),vec3f(0.86,1.30,1.96),age);
        let value=0.77+0.42*(seed-0.5)+0.34*course+0.28*bend.x+0.31*wear.x
                  -0.21*rings-0.27*split.x-0.44*fibres.x-0.52*pores.x-0.29*pits.x;
        let depth=(1.0-0.76*knot*fade)*(1.0-0.84*joint)*(1.0-0.84*pin);
        let grain=max(0.055,value*(1.0-0.34*furrow-0.19*flake));
        let tint=hue*grain*depth+vec3f(0.13,0.29,0.54)*head;
        let facets=vec2f(0.091*fibres.y+0.051*split.y+0.040*pores.y,
                         0.015*fibres.z+0.018*pores.z);
        let slope=facets*(1.0+0.51*flake)+pits.yz*0.047+sign(pos)*rim*0.41*fade+nd*pin*37.0
                  +vec2f(0.048*cos(phase)*weight*cut/cross_section,0.0);
        let rough=-0.038+0.192*age+0.11*pits.x+0.17*joint+0.12*knot+0.11*flake-0.31*head;
        let tex=uv*1.25+vec2f(.75*seed,.33*course);
        let lod=clamp(log2(max(1.,1280.*max(footprint.x,footprint.y))),0.,10.);
        let scan=textureSampleLevel(measured,albedo_sampler,tex,2,lod);
        let norm=textureSampleLevel(measured,albedo_sampler,tex,3,lod);
        let wood=clamp(scan.rgb*scan.rgb/vec3f(.45,.192,.075),vec3f(.15),vec3f(2.4));
        let grain_color=mix(vec3f(1.),wood,.79)*(.87+.26*norm.a);
        return FinishSample(tint*grain_color,slope*.76+(norm.xy*2.-1.)*vec2f(.86,-.86),
            rough*.65+.61*(scan.a-.57));
    }
    if mode==2.0 {
        // Each sawn slab exposes a different part of a layered mineral bed.
        let slab=noise2(floor(uv));
        let local=uv+vec2f(slab*28.7,slab*59.1);
        let clouds=relief(local,footprint,vec2f(2.4,6.1));
        let stratum=oblique(local+0.042*clouds.yz,footprint,vec2f(6,21));
        let warp=local+0.008*stratum.yz;
        let sand=relief(warp,footprint,vec2f(24,56));
        let grit=oblique(warp+0.004*sand.yz,footprint,vec2f(82,104));
        let dust=relief(local,footprint,vec2f(183));
        let cavities=grit.x+0.44*sand.x+0.35*dust.x;
        let pores=smoothstep(0.21,0.47,cavities);
        let band=clouds.x+0.34*stratum.x+0.22*sand.x+0.09*grit.x;
        let vein=1.0-smoothstep(0.006,0.048+min(0.14,length(footprint)*2.1),abs(0.2+band));
        let layer=smoothstep(-0.28,0.36,band);
        let edge=fract(uv)-0.5;
        let width=clamp(0.5*footprint,vec2f(0.002),vec2f(0.025));
        let fade=1.0-smoothstep(vec2f(0.014),vec2f(0.09),footprint);
        let cut=abs(edge)+vec2f(0.003*sand.x+0.007*pores);
        let mortar=smoothstep(vec2f(0.489)-width,vec2f(0.495)+width,cut)*fade;
        let joint=max(mortar.x,mortar.y);
        let bevel=smoothstep(vec2f(0.476)-width,vec2f(0.492),cut)*fade*(1.0-mortar);
        let slope=sign(edge)*bevel*0.32-stratum.yz*0.017-sand.yz*0.042+
                  grit.yz*(0.059+0.138*pores)+dust.yz*0.041;
        let value=0.72+0.29*slab+0.17*clouds.x+0.22*stratum.x+0.21*sand.x
                  +0.29*grit.x+0.41*dust.x-0.41*pores-0.095*vein;
        let hue=mix(vec3f(0.95,0.99,1.09),vec3f(1.05,0.98,0.86),layer);
        return FinishSample(mix(hue*max(0.07,value),vec3f(0.22+0.16*sand.x),joint),slope,
                            0.13*clouds.x+0.12*grit.x+0.12*pores+0.13*joint-0.1*vein);
    }
    if mode==3.0 {
        let bed=relief(uv,footprint,vec2f(1.6));
        let grains=oblique(uv,footprint,vec2f(17,21));
        let rubble=relief(uv,footprint,vec2f(49,31));
        let grit=oblique(uv+grains.yz*0.004,footprint,vec2f(64,78));
        let quartz=relief(uv+vec2f(grains.x,rubble.x)*0.004,footprint,vec2f(164,147));
        // Grass and earth share the legacy Stone slot. Keep green tints
        // free of the wind-shaped sand profile.
        let mineral=1.0-smoothstep(0.01,0.10,color.g-color.r);
        let dry=select(0.42,1.0-frame.season.y,frame.solar.w>0.0)*mineral;
        let bend=relief(uv,footprint,vec2f(0.75,1.3));
        let phase=dot(uv,vec2f(8.0,31.0))+4.0*bed.x+0.52*grains.x+6.1*bend.x;
        let ripple=dry*(1.0-smoothstep(0.026,0.10,footprint.y))*(0.67+0.59*bend.x);
        let ridge=(sin(phase)+0.28*sin(2.0*phase))*ripple;
        // Scatter grit at independent positions and leave a small depression
        // around each grain. Retire this layer before the cells alias.
        let cell=uv*17.0+bed.yz*0.81;
        let fleck=noise2(floor(cell)+vec2f(29,57));
        let drift=vec2f(noise2(floor(cell)+7.1),noise2(floor(cell)-2.3))-0.5;
        let stone=fract(cell)-0.5+drift*0.52;
        let radius=length(stone*vec2f(1.0,1.24+0.33*grains.x));
        let close=1.0-smoothstep(0.005,0.02,max(footprint.x,footprint.y));
        let chip=(1.0-smoothstep(0.055,0.22,radius))*smoothstep(0.73,0.975,fleck)*mineral*close;
        let dark=smoothstep(0.18,0.54,grit.x+0.4*grains.x);
        let value=0.86+0.30*bed.x+0.28*grains.x+0.34*rubble.x+0.45*grit.x+0.75*quartz.x
                  +0.18*ridge-0.48*chip-0.31*dark;
        let tint=mix(vec3f(1),vec3f(1.34,1.08,0.77),dry);
        let slope=-0.081*grains.yz-0.093*grit.yz-0.110*quartz.yz+stone*chip*2.7
                  -vec2f(0.055,0.203)*(cos(phase)+0.5*cos(2.0*phase))*ripple;
        return FinishSample(tint*max(0.072,value),slope,0.094*grains.x+0.052*dry-0.16*chip);
    }
    if mode==4.0 {
        let wave=sin(uv.x*10.0+sin(uv.y*8.0))+cos(uv.y*12.0+cos(uv.x*6.0));
        return FinishSample(vec3f(0.78+0.14*wave+0.3*smoothstep(1.6,2.0,wave)),vec2f(0),0.0);
    }
    return FinishSample(textureSampleLevel(albedo_map,albedo_sampler,uv,0.0).rgb,vec2f(0),0.0);
}

fn safe_unit(v:vec3f)->vec3f{
    return v*inverseSqrt(max(1e-12,dot(v,v)));
}

// Analytic distant landscape. The foreground still writes mesh depth.
fn smooth_noise(p:vec2f) -> f32 {
    let a=floor(p);
    let b=smoothstep(vec2f(0),vec2f(1),fract(p));
    return mix(mix(noise2(a),noise2(a+vec2f(1,0)),b.x),
               mix(noise2(a+vec2f(0,1)),noise2(a+vec2f(1)),b.x),b.y);
}
fn daylight()->f32{
    return select(1.0,0.065+0.935*smoothstep(-0.19,0.26,frame.solar.y)+0.52*frame.air.w,frame.solar.w>0.0);
}
fn vegetation()->vec3f{
    var hue=vec3f(1);
    if frame.season.x==0.0 {hue=vec3f(0.91,1.17,0.87);}
    if frame.season.x==2.0 {hue=vec3f(2.9,0.58,0.28);}
    if frame.season.x==3.0 {hue=vec3f(0.74,0.59,0.95);}
    return mix(vec3f(2.3,0.79,0.34),hue,smoothstep(0.0,0.4,frame.season.y));
}
// Direction-space star field. Project on the upper hemisphere, independent
// of the camera position, so a moving observer sees no parallax.
fn starlight(dir:vec3f)->vec3f{
    let uv=dir.xz/(1.0+abs(dir.y));
    let cell=uv*108.0;
    let id=floor(cell);
    let seed=noise2(id);
    let offset=vec2f(noise2(id+9.7),noise2(id-7.1))*0.72+0.14;
    let delta=fract(cell)-offset;
    let d2=dot(delta,delta);
    let point=exp(-d2*410.0)+0.085*exp(-d2*49.0);
    let flicker=0.86+0.14*sin(frame.weather.x*1.6+seed*300.0);
    let color=mix(vec3f(0.55,0.75,1),vec3f(1,0.86,0.56),noise2(id+2.0));
    let dust=smooth_noise(uv*16.0)*0.7+smooth_noise(uv*68.0)*0.3;
    let band=dir.x+0.58*dir.y+0.13*dir.z+0.16*(dust-0.5);
    return color*point*pow(seed,7.0)*flicker+vec3f(0.055,0.067,0.12)*exp(-band*band*40.0)*dust*dust;
}

fn phase_fraction()->f32{return 0.5-0.5*cos(frame.lunar.w*0.78539816);}

// Orthographic projection of a lit sphere. Signed phase distinguishes
// waxing from waning. Surface detail stays fixed as the terminator moves.
fn moon_disc(dir:vec3f)->vec3f{
    let moon=frame.lunar.xyz;
    let cosine=clamp(dot(dir,moon),0.0,1.0);
    let glow=phase_fraction()*(0.15*pow(cosine,75.0)+0.34*pow(cosine,420.0));
    var rgb=vec3f(0.44,0.68,1)*glow;
    if cosine>0.996 {
        let east=safe_unit(cross(moon,vec3f(0,1,0)));
        let uv=vec2f(dot(dir,east),dot(dir,cross(east,moon)))/0.052;
        let r2=dot(uv,uv);
        let z=sqrt(max(0.0,1.0-r2));
        let phase=frame.lunar.w*0.78539816;
        let incidence=uv.x*sin(phase)-z*cos(phase);
        let detail=0.53*smooth_noise(uv*3.4)+0.28*smooth_noise(uv*11.0)+0.19*smooth_noise(uv*36.0);
        let maria=mix(0.48,1.0,smoothstep(0.31,0.60,detail));
        let lit=smoothstep(-0.02,0.02,incidence)*(0.71+0.36*max(0.0,incidence));
        rgb=mix(rgb,vec3f(0.84,0.92,1.0)*maria*(0.018+lit),1.0-smoothstep(0.95,1.05,r2));
    }
    return rgb*smoothstep(-0.05,0.09,moon.y);
}

fn atmosphere(dir:vec3f,discs:bool,sun:vec3f,px:f32)->vec3f{
    let t=frame.weather.x;
    let h=max(0.0,dir.y);
    let dot_s=clamp(dot(dir,sun),0.0,1.0);
    let day=select(1.,smoothstep(-0.19,0.27,sun.y),frame.solar.w>0.);
    let low=1.0-smoothstep(0.0,0.48,abs(sun.y));
    let dusk=low*smoothstep(-0.34,0.02,sun.y);
    let horizon=exp(-h*5.7);
    let warm=pow(dot_s,5.0)*dusk;
    let haze=mix(vec3f(0.72,0.84,0.94),vec3f(1.0,0.5,0.18),max(low,frame.season.w*0.52));
    let blue=mix(vec3f(0.039,0.17,0.47),vec3f(0.092,0.124,0.184),low);
    let night=vec3f(0.002,0.005,0.021)+vec3f(0.018,0.054,0.11)*horizon;
    var sky=mix(night,mix(blue,haze,horizon),day);
    sky+=vec3f(1.,0.38,0.056)*warm*exp(-h*2.7)+vec3f(0.14,0.06,0.035)*horizon*dusk;
    if frame.optics.y>0.0 && day<1.0{
        sky+=starlight(dir)*(1.-frame.weather.y)*(1.0-day)*smoothstep(0.07,0.29,h);
    }
    let gold=mix(vec3f(1.,0.96,0.88),vec3f(1.,0.48,0.09),low);
    let halo=pow(dot_s,34.);
    sky+=gold*day*(halo*0.36+pow(dot_s,196.)*0.315);
    if discs {
        let disc=0.37*pow(dot_s,970.)+5.0*(1.-smoothstep(0.015-px,0.015+px,length(dir-sun)));
        sky+=gold*disc*smoothstep(-0.05,0.05,sun.y);
        sky+=moon_disc(dir)*(1.0-day);
    }
    // Project the wind field onto a curved cloud deck. Integrate its
    // thickness and light-side relief with the same filtered octaves.
    let height=sqrt(h*h+0.032);
    let uv=dir.xz/height;
    let wet=frame.weather.y;
    var q=uv*vec2f(1.62,1.52)-vec2f(frame.weather.z,frame.vortex.w)*t*0.0065;
    var span=px*1.23/(height*height);
    let roll=mat2x2f(vec2f(0.8,0.6),vec2f(-0.6,0.8));
    var offset=sun.xz*0.26;
    var thickness=0.5;
    var glare=0.;
    var gain=0.46;
    for(var i=0;i<6;i++){
        let field=relief(q,vec2f(span),vec2f(1));
        thickness+=gain*field.x;
        glare-=gain*dot(field.yz,offset);
        offset=roll*offset;
        q=roll*q*2.19+vec2f(27.4,11.3);
        gain*=0.623;
        span*=2.19;
    }
    if frame.vortex.z>0.0 {
        let d=frame.camera_position_specular.xz+5.0*uv-frame.vortex.xy;
        let r=length(d);
        let band=cos(4.0*atan2(d.y,d.x+0.00001)-r*0.87-t*2.7+thickness*3.0);
        thickness=smoothstep(1.2,4.0,r)*(0.48+0.27*band+thickness*0.35);
    }
    let cover=smoothstep(0.49-0.4*wet,0.645,thickness)*(1.0-0.83*frame.season.w);
    let rim=(1.-smoothstep(0.44,0.78,thickness-0.85*glare))*(1.-wet);
    let shade=mix(vec3f(0.42,0.55,0.7),vec3f(0.27,0.215,0.25),low);
    let lit=mix(shade,gold*1.4,rim)+gold*(warm+halo)*rim*0.77;
    let grey=mix(mix(vec3f(0.021,0.039,0.079),lit,day),vec3f(0.13,0.17,0.24)*daylight(),wet)*(1.24-thickness*0.58);
    sky=mix(sky*(1.0-0.61*frame.air.z),grey,cover*(0.62+0.34*max(wet,day)));
    sky+=vec3f(.48,.59,1.)*(.048*frame.air.w+.21*frame.strike.w)*cover;
    return sky;
}

// Water glints query this same apparent horizon at the light azimuth.
fn ridge_uv(axis:vec2f,layer:f32)->vec2f {
    return axis*(8.1-layer*1.55)+vec2f(layer*7.9+3.1,layer*1.8);
}
fn ridge_height(dir:vec3f,layer:f32)->f32{
    let u=ridge_uv(dir.xz/max(length(dir.xz),0.001),layer);
    return 0.005+0.042*layer+0.074*smooth_noise(u)+0.034*smooth_noise(u*3.1)
        +0.013*smooth_noise(u*11.3)+0.005*smooth_noise(u*35.7);
}

fn landscape_color(dir:vec3f,discs:bool)->vec3f{
    let sun=select(safe_unit(frame.light_direction_intensity.xyz),frame.solar.xyz,frame.solar.w>0.);
    // The projected angular footprint remains defined inside reflections
    // where derivatives cannot be taken in non-uniform control flow.
    let px=1./max(128.,frame.viewport.y);
    let axis=dir.xz/max(length(dir.xz),0.001);
    let east=vec2f(-axis.y,axis.x);
    var sky=vec3f(0.);
    var remaining=1.;
    if dir.y<0.32 {
        // Front to back. Each range has a seamless profile in azimuth;
        // sample only exposed faces and stop at the first opaque layer.
        for(var i=0;i<3;i++){
            let layer=f32(i);
            let depth=ridge_height(dir,layer)-dir.y;
            let alpha=smoothstep(-px*1.2,px*1.2,depth);
            if alpha==0. {continue;}
            let u=ridge_uv(axis,layer);
            // Slant gullies in opposite directions on adjacent faces.
            let relief_uv=axis*(1.+0.68*dir.y)+east*((smooth_noise(u*1.4)-0.5)*(0.018+dir.y*1.1))+layer*17.;
            let span=vec2f(px*1.07);
            let fold=relief(relief_uv,span,vec2f(21.3));
            let gully=relief(relief_uv+0.019*fold.x,span,vec2f(71.));
            let crag=relief(relief_uv+0.005*gully.x,span,vec2f(241.));
            let cliff=relief(relief_uv,span,vec2f(432.));
            let slope=fold.yz*1.4+gully.yz*0.81+crag.yz*0.49+cliff.yz*0.58;
            let n=safe_unit(vec3f(-axis.x-slope.x,0.8+0.8*dot(axis,slope),-axis.y-slope.y));
            let light=max(0.,dot(n,frame.light_direction_intensity.xyz));
            let exposure=smoothstep(0.079,0.186,dir.y+gully.x*0.075+fold.x*0.1);
            let stone=mix(vec3f(0.048,0.072,0.07),vec3f(0.39,0.31,0.23),exposure);
            let snow=frame.season.z*smoothstep(0.07,0.21,dir.y+gully.x*0.12+0.04*crag.x);
            let rock=mix(stone,vec3f(0.85,0.9,1),snow)*(0.78+0.32*fold.x+0.31*gully.x+0.47*crag.x+0.69*cliff.x);
            let moonlit=select(1.,phase_fraction(),sun.y<0. && frame.solar.w>0.);
            let beam=frame.light_color_ambient.rgb*light*(1.-0.8*frame.air.z)*moonlit;
            let wall=rock*(vec3f(0.27,0.34,0.47)+beam*1.43);
            let dawn=(1.-smoothstep(0.,0.45,abs(sun.y)))*smoothstep(-0.34,0.02,sun.y);
            let scatter=pow(max(0.,dot(dir,sun)),12.);
            let air=mix(vec3f(0.28,0.45,0.64),vec3f(0.39,0.32,0.35),dawn);
            let fog=air*(0.69+0.31*scatter)+vec3f(0.95,0.46,0.16)*scatter*dawn;
            let valley=max(0.,0.125-dir.y+0.038*layer+0.039*fold.x+0.014*gully.x);
            let opacity=clamp(0.015+layer*0.154+valley*1.6+0.26*frame.weather.y,0.,0.88);
            sky+=remaining*alpha*mix(wall,fog,opacity)*daylight();
            remaining*=1.0-alpha;
            if remaining<=0. {break;}
        }
    }
    if remaining>0. {sky+=remaining*atmosphere(dir,discs,sun,px);}
    if dir.y<0.0{
        let at=frame.camera_position_specular.xyz;
        let ground=at.xz-dir.xz*(at.y/min(-0.001,dir.y));
        var meadow=mix(vec3f(0.079,0.138,0.087),vec3f(0.29,0.36,0.18),smooth_noise(ground*0.53));
        if frame.solar.w>0.0 {meadow=mix(meadow*vegetation(),vec3f(0.86,0.9,1),frame.season.z)*daylight();}
        sky=mix(sky,meadow*(0.7+0.3*smooth_noise(ground*15.0)),smoothstep(0.0,0.14,-dir.y));
    }
    return sky;
}

fn sky_color(dir:vec3f)->vec3f{
    if physical_sky_enabled() {return physical_sky(dir,1./max(128.,frame.viewport.y));}
    return landscape_color(dir,frame.options.w==0.0 || frame.optics.x>0.0);
}

fn aerial_layer(p:vec3f,layer:vec4f)->vec4f{
    return vec4f(physical_aerial(p,layer.rgb),layer.a);
}

fn output_rgb(rgb:vec3f)->vec4f {
    // All mesh, flame, water and fog layers stay in linear light.
    return vec4f(max(rgb,vec3f(0)),1);
}

// A soft toe in daylight and an extended shoulder for the sun and fire.
// Keep chroma through the toe by using the same toe gain for every channel.
// The mirror and pool-bed textures only need their storage transfer function.
fn encode_target(layer:vec4f)->vec4f {
    var c=layer.rgb;
    // Developed renderers keep finite linear radiance for the development pass.
    if frame.options.y==2.0 {
        return vec4f(min(select(vec3f(0),max(c,vec3f(0)),c==c),vec3f(65504)),1);
    }
    if frame.options.z>0.0 && frame.options.w==0.0 {
        c=min(c,vec3f(256));
        let y=dot(c,vec3f(0.2126,0.7152,0.0722));
        let toe=mix(0.20,0.043,min(daylight(),1.0));
        let input_gain=(3.25*y+toe)/(y*(3.25*y+0.71)+0.24);
        let channel_gain=(3.25*c+toe)/(c*(3.25*c+0.71)+0.24);
        let peak=max(c.r,max(c.g,c.b));
        c*=mix(vec3f(input_gain),channel_gain,smoothstep(0.07,0.57,peak));
    }
    c=min(c,vec3f(1));
    if frame.options.y==0.0 {c=pow(c,vec3f(1.0/2.2));}
    return vec4f(c,1);
}

fn fire_light(p:vec3f,n:vec3f)->vec3f {
    var delta=frame.flame.xyz+vec3f(0,0.38,0)-p;
    if burning_tree(){
        let m=frame.marks[0];
        delta.y+=m.origin.w*m.response.x*.71;
        if local_scar(){delta+=scar_source()-vec3f(0,.23,0);}
    }
    let d=dot(delta,delta);
    return vec3f(1.0,0.285,0.041)*frame.flame.w*(0.16+max(0.0,dot(n,safe_unit(delta))))/(0.18+d);
}

// Interleave orthogonal slices of advected noise. The warped coordinates
// stay in emitter space across camera changes, including in the mirror.
fn flame_noise(p:vec3f)->f32{
    return .53*smooth_noise(p.xy+vec2f(.71,-.25)*p.z)+.47*smooth_noise(p.zy+vec2f(-.51,.19)*p.x+19.);
}
fn flame_band(h:f32)->vec4f{
    let f=clamp(h*15.,0.,15.);
    let i=min(14u,u32(f));
    return mix(frame.column[i],frame.column[i+1u],f-f32(i));
}

// Artist-controlled linear-light ramp, not a temperature measurement.
fn incandescent(u:f32)->vec3f{
    let red=mix(vec3f(.46,.018,.002),vec3f(2.84,.235,.005),smoothstep(.0,.48,u));
    let gold=mix(red,vec3f(5.6,1.19,.041),smoothstep(.40,.81,u));
    return mix(gold,vec3f(8.7,3.8,.74),smoothstep(.77,1.,u));
}

// Display relative temperature by integrating the actual three-dimensional grid.
fn gas_uv(q:vec3f)->vec3f{
    let span=select(vec3f(2.1,1.96,2.1),vec3f(4.5,6.1,4.5),burning_tree());
    return q/span+vec3f(.5,0,.5);
}
fn thermal_pass(p:vec3f,bg:vec4f)->vec4f{
    let eye=frame.camera_position_specular.xyz;
    let ray=p-eye;
    let dir=safe_unit(ray);
    let at=eye-frame.flame.xyz;
    let near=max(0.,-dot(at,dir)-1.48);
    let far=min(length(ray),near+3.4);
    if far<=near{return bg;}
    let ds=(far-near)/84.;
    var glow=vec3f(0.);
    var tau=1.;
    for(var i=0;i<84;i++){
        let uv=gas_uv(at+dir*(near+ds*(f32(i)+.5)));
        let f=textureSampleLevel(reactor,edge_sampler,uv,0.);
        let slice=1.-smoothstep(.012,.065,abs(uv.z-.5));
        let heat=max(f.r,f.b*.54);
        if heat<.006 {continue;}
        let tint=mix(vec3f(.018,.1,.86),vec3f(.77,.028,.37),smoothstep(.0,.13,heat));
        let color=mix(tint,vec3f(2.8,.34,.018),smoothstep(.13,.41,heat));
        let hot=mix(color,vec3f(2.6,1.6,.64),smoothstep(.48,1.,heat+.17*f.g));
        let edge=1.-smoothstep(.012,.064,abs(fract(heat*8.)-.5));
        let weight=1.-exp(-ds*(.63+slice*26.)*pow(heat,.70));
        glow+=tau*weight*(hot+edge*slice*.77);
        tau*=1.-weight;
    }
    return output_rgb(glow+bg.rgb*tau*.46);
}
fn potential_cell(v:vec2i)->f32{
    let q=clamp(v,vec2i(0),vec2i(31));
    let i=u32(q.y*32+q.x);
    let word=frame.potential[i/16u][(i/4u)%4u];
    return f32((word>>(8u*(i%4u))) & 255u)/255.;
}
fn wet_display(p:vec3f)->vec3f{
    let grid=(p.xz-frame.strike.xz)/.16+16.;
    if abs(p.y-frame.event.x)>.025 || any(grid<vec2f(0.)) || any(grid>vec2f(31.)){return vec3f(0);}
    let i=vec2i(floor(grid));
    let f=fract(grid);
    let a=mix(potential_cell(i),potential_cell(i+vec2i(1,0)),f.x);
    let b=mix(potential_cell(i+vec2i(0,1)),potential_cell(i+vec2i(1)),f.x);
    let v=mix(a,b,f.y);
    let contour=1.-smoothstep(.015,.095,abs(fract(v*10.)-.5));
    let tint=mix(vec3f(.014,.24,1.4),vec3f(.02,1.2,.89),smoothstep(.035,.42,v));
    let core=mix(tint,vec3f(2.1,.64,.04),smoothstep(.41,.84,v));
    return core*smoothstep(.005,.098,v)*(.15+.72*v+.53*contour);
}
// The actual channel is rendered in a separate depth-tested ribbon pass.
// Keep the irradiance on surfaces and the channel geometry independent.
fn discharge(p:vec3f,bg:vec4f)->vec4f{
    let power=frame.strike.w;
    var c=bg.rgb;
    if frame.event.y<8.{c+=wet_display(p);}
    if power<=0.{return output_rgb(c);}
    let d=p-frame.strike.xyz;
    let r2=dot(d,d);
    let tint=vec3f(.55,.69,1.);
    let ray=safe_unit(p-frame.camera_position_specular.xyz);
    let axis=safe_unit(frame.strike.xyz+vec3f(0,3.,0)-frame.camera_position_specular.xyz);
    let halo=pow(max(0.,dot(ray,axis)),39.);
    let leaf=burning_tree() && p.y>frame.event.x+.18;
    let proximity=select(.3,.034,leaf);
    let local=(1.38*bg.rgb+proximity)/(.52+r2);
    if abs(p.y-frame.event.x)<.018 && !burning_tree() {
        let v=safe_unit(frame.camera_position_specular.xyz-frame.strike.xyz);
        let x=dot(d.xz,vec2f(-v.z,v.x));
        let z=dot(d.xz,v.xz);
        let film=smooth_noise(vec2f(18.*x,79.*z));
        let width=.026+.062*max(0.,z);
        let track=exp(-abs(x+.16*(film-.5))/width)*smoothstep(-.05,.17,z)*exp(-.49*max(z,0.));
        c+=power*frame.weather.y*tint*track*smoothstep(.22,.91,film)*1.48;
    }
    c+=power*tint*(bg.rgb*.63+.002+.017*max(0.,ray.y)+local+.035*halo);
    return output_rgb(c);
}

fn flame_volume(point:vec3f,background:vec4f)->vec4f{
    let heat=frame.flame.w;
    if heat<.018 || frame.options.z==0. {return background;}
    let eye=frame.camera_position_specular.xyz;
    let ray=point-eye;
    let axis=safe_unit(ray);
    let local_burn=local_scar();
    let tree=burning_tree() && !local_burn;
    let burn=frame.marks[0].response.x;
    let height=frame.marks[0].origin.w;
    let spread=select(0.,smoothstep(.14,.58,burn),tree);
    let contact=.63*(1.-smoothstep(0.,2.2,frame.event.y));
    let lift=select(0.,height*max(contact,max(0.,burn-.49)*1.21),tree);
    let wind=flow(frame.flame.xyz);
    let size=sqrt(heat);
    let breadth=.61+.44*size+spread*3.1*size;
    let reach=select(0.,max(0.,height*min(1.02,burn*1.52)-lift)*size,tree);
    let scale=select(vec3f(breadth,.15+1.12*size+reach,breadth),vec3f(.36,.09+.56*size,.36),local_burn);
    let t=frame.weather.x;
    let tilt=wind*(.129/(1.+.11*length(wind)))*select(1.,.28,tree);
    let lean=vec3f(tilt.x,0,tilt.y);
    let local=eye-frame.flame.xyz-select(vec3f(0,lift,0),scar_source(),local_burn);
    let start=(local-lean*local.y)/scale;
    let dir=(axis-lean*axis.y)/scale;
    let inv=vec3f(1.)/select(dir,vec3f(.000001),abs(dir)<vec3f(.000001));
    let a=(vec3f(-.62,0,-.62)-start)*inv;
    let b=(vec3f(.62,1.08,.62)-start)*inv;
    let lo=min(a,b);
    let hi=max(a,b);
    let near=max(0.,max(lo.x,max(lo.y,lo.z)));
    let far=min(length(ray),min(hi.x,min(hi.y,hi.z)));
    if far<=near {return background;}
    let steps=clamp(ceil((far-near)*118./breadth),4.,144.);
    let ds=(far-near)/steps;
    let shift=.5;
    var trans=1.;
    var light=vec3f(0);
    for(var i=0u;i<u32(steps);i++){
        let at=start+dir*(near+(f32(i)+shift)*ds);
        let h=at.y;
        let band=flame_band(h);
        let lag=h*(1.9+1.55*spread)-t;
        let twist=vec2f(sin(lag*8.6+at.z*15.+band.w),cos(lag*9.3-at.x*13.));
        let curl=twist*(.011+.028*h)+.020*vec2f(cos(17.*lag+at.x*24.),sin(lag*14.+at.z*23.));
        let xz=at.xz+curl-band.xy*(.44-.31*spread);
        let r=length(xz);
        if r>.53 {continue;}
        let travel=h*(3.25+4.1*spread)-t*3.17;
        let g=vec3f(xz.x*4.8,travel+curl.x*5.,xz.y*4.8);
        let drift=vec2f(flame_noise(g),flame_noise(g.zyx+vec3f(4.,.23*t,17.)))-.5;
        let pulse=sin(5.2*travel+3.*drift.x);
        let p=xz+drift*(.109+.45*h)+vec2f(band.w*.082*h,.041*h*pulse);
        let q=vec3f(p.x*11.,travel*1.43+p.x*2.+curl.y*6.,p.y*11.);
        let roll=flame_noise(q);
        let fine=flame_noise(q*2.39+roll*1.91);
        let lace=flame_noise(q*5.31+fine*2.47);
        // Fire rises on either side of the fuel, then breaks into fingers.
        let foot=abs(abs(p.x)-.128)+.29*abs(p.y);
        let tongue=min(length(p-vec2f(.087+.04*pulse,.032)),length(p+vec2f(.068,.027)));
        let finger=length(p+vec2f(.218,-.035))+.041-.025*twist.x;
        var width=min(finger,mix(foot,tongue,smoothstep(.04,.36,h)));
        var radius=.112-.169*h+.021*pulse+.035*band.w;
        if tree {
            // Flames wrap the trunk and split outwards at the crown.
            let fork=spread*smoothstep(.12,.58,h+.25*burn);
            let arm=.052+.187*fork;
            let lobes=min(length(p-vec2f(.06,-.02)),
                min(length(p-vec2f(-arm,.045)),length(p-vec2f(arm,.096))));
            width=mix(abs(length(p)-.125),lobes,fork);
            radius=.095-.112*h+.011*fork+.028*pulse;
        }
        let cooling=select(0.,(1.-heat)*smoothstep(.0,.62,frame.weather.y),!tree);
        let breakup=cooling*(.018+.12*smoothstep(.27,.75,roll+.19*twist.x));
        let edge=radius-width-breakup+(roll-.5)*(.24+.20*h)+.133*(fine-.5)+.058*(lace-.5)+band.w*.036;
        let bottom=mix(1.,smoothstep(0.,.26,h+.19*(roll-.5)-.18*r),smoothstep(0.,.36,lift));
        let grate=select(1.-smoothstep(.25,.36,abs(at.z)),1.,tree);
        let holes=smoothstep(.19,.62,roll+.19*band.w+.28*(fine-.5));
        let mask=grate*bottom*(1.-smoothstep(.8,1.05,h))*(1.-smoothstep(.4,.53,r))*mix(1.,holes,smoothstep(.08,.56,h));
        if edge<-.044 || mask<.001 {continue;}
        // Folded reaction sheets emit more strongly than the transparent interior.
        let vein=flame_noise(q*8.74+vec3f(fine,lace,roll)*2.1);
        let sheet=exp(-abs(edge-.008+.018*(vein-.5))*83.);
        let inside=smoothstep(-.012,.025,edge);
        let density=(sheet+.105*inside)*mask*(.21+1.24*fine)*select(1.,.80,tree);
        let hot=clamp(.54+.23*(vein-.5)+.53*(fine-.5)+.33*(lace-.5)+.17*sheet-.59*h+.12*band.w+.08*pulse,0.,1.);
        let absorb=1.-exp(-density*ds*8.8/breadth);
        let local_gas=textureSampleLevel(reactor,edge_sampler,gas_uv(eye+axis*(near+(f32(i)+shift)*ds)-frame.flame.xyz),0.);
        let reaction=clamp(.65*local_gas.r+.61*local_gas.g+.12*local_gas.a,0.,1.);
        let factor=mix(1.,.57+.76*reaction,frame.event.w);
        let source=incandescent(hot+frame.event.w*(reaction-.31)*.28)*(.08+.52*heat+.4*band.z)*factor;
        light+=trans*absorb*source;
        trans*=1.-absorb;
    }
    return output_rgb(background.rgb*trans+light);
}

// Composite just the portion of the optical field in front of this fragment.
// The two channels are reconstructed from the same moving gas parcels.
fn smoke_layer(point:vec3f,surface:vec4f)->vec4f{
    if frame.landscape.w==2.0 && frame.options.w==0.0{
        let d=distance(point,frame.camera_position_specular.xyz);
        let murk=frame.volume.y;
        let extinction=vec3f(0.73,0.22,0.135)+murk*vec3f(0.9,0.71,0.68);
        let trans=exp(-d*extinction);
        let base=surface.rgb;
        let t=frame.weather.x;
        let q=(point.xz+point.y*vec2f(0.73,0.45))*10.0;
        let filaments=sin(q.x+t)+cos(q.y-t*1.25)+0.4*sin(dot(q,vec2f(0.51,0.87))+t*1.1);
        let bands=exp(-5.0*abs(filaments))*max(0.0,frame.light_direction_intensity.w*0.17);
        let scatter=mix(vec3f(0.016,0.23,0.27),vec3f(0.08,0.19,0.12),murk);
        return output_rgb(base*trans*(0.79+bands)+scatter*daylight()*(vec3f(1)-trans));
    }
    let background=flame_volume(point,surface);
    if frame.volume.x==0.0 {return background;}
    let extent=vec3f(6,select(5.,9.,burning_tree()),4);
    let eye=frame.camera_position_specular.xyz;
    let offset=eye-frame.flame.xyz+vec3f(3,0,2);
    let ray=point-eye;
    let dir=safe_unit(ray);
    let inv=vec3f(1.0)/select(dir,vec3f(0.000001),abs(dir)<vec3f(0.000001));
    let a=-offset*inv;
    let b=(extent-offset)*inv;
    let lo=min(a,b);
    let hi=max(a,b);
    let start=max(0.0,max(lo.x,max(lo.y,lo.z)));
    let end=min(length(ray),min(hi.x,min(hi.y,hi.z)));
    if end<=start{return background;}
    let steps=clamp(ceil((end-start)*16.0),2.0,104.0);
    let ds=(end-start)/steps;
    var trans=1.0;
    var light=vec3f(0);
    let sun=normalize(frame.light_direction_intensity.xyz);
    for(var i=0u;i<u32(steps);i++){
        let at=offset+dir*(start+(f32(i)+0.5)*ds);
        let sample_pos=at/extent;
        let f=textureSampleLevel(plume,edge_sampler,sample_pos,0.0).rg;
        if f.x<0.003 {continue;}
        let edge=min(sample_pos,vec3f(1)-sample_pos);
        let fade=smoothstep(0.0,0.10,min(edge.x,min(edge.z,1.0-sample_pos.y)));
        let uv=vec2f(at.x+0.7*at.z,at.y-1.3*frame.weather.x);
        let curl=smooth_noise(uv*5.2+smooth_noise(uv*2.1)*2.8);
        let density=f.x*fade*(.22+curl*1.25)*select(1.,1.62,burning_tree());
        let absorb=1.0-exp(-density*ds*3.2);
        // Integrate extinction towards the light inside the actual volume.
        var sun_depth=0.;
        for(var j=0;j<5;j++){
            let probe=sample_pos+sun*(.085+.15*f32(j))/extent;
            if any(probe<vec3f(0))||any(probe>=vec3f(1)){break;}
            sun_depth+=.15*textureSampleLevel(plume,edge_sampler,probe,0.).r;
        }
        let lit=exp(-3.2*sun_depth);
        let tracer=clamp(f.y/f.x,0.,1.);
        let mist=smoothstep(.37,.95,tracer);
        let hot=min(1.,tracer/.36)*(1.-mist);
        let local=vec3f(at.x-3.,at.y,at.z-2.);
        let gas=textureSampleLevel(reactor,edge_sampler,gas_uv(local),0.);
        let radiant=frame.event.w*min(1.,.51*gas.r+.86*gas.g);
        let glow=vec3f(.61,.147,.024)*frame.flame.w*(pow(hot,3.)+.66*radiant)/(.54+dot(local,local));
        let smoke=mix(vec3f(0.029,0.036,0.042),mix(vec3f(.079,.081,.088),vec3f(.51,.57,.6),mist),lit*.81)*daylight()+glow;
        light+=smoke*trans*absorb;
        trans*=1.0-absorb;
        if trans<0.018{break;}
    }
    if trans==1.0{return background;}
    let base=background.rgb;
    return output_rgb(base*trans+light);
}

// Single scattering. Evaluate shadow visibility along the ray in linear light.
fn through_gas(point:vec3f,background:vec4f)->vec4f{
    if frame.event.z>0. && frame.event.w>0. {return thermal_pass(point,background);}
    let bg=discharge(point,smoke_layer(point,background));
    if frame.solar.w==0.0 || frame.options.w!=0.0 || frame.landscape.w==2.0 || (frame.air.x==0.0 && frame.vortex.z==0.0) {return bg;}
    let eye=frame.camera_position_specular.xyz;
    let ray=safe_unit(point-eye);
    let steps=select(12,24,frame.vortex.z>0.0);
    let ds=min(select(34.0,18.0,frame.vortex.z>0.0),length(point-eye))/f32(steps);
    let forward=pow(max(0.0,dot(ray,frame.light_direction_intensity.xyz)),9.0);
    let beam=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*frame.air.y*(0.053+forward*0.34);
    let fog=mix(vec3f(0.48,0.6,0.74),vec3f(0.96,0.61,0.29),frame.season.w)*daylight()*(1.0-0.57*frame.air.z);
    let drift=vec2f(frame.weather.z,frame.vortex.w)*frame.weather.x*0.036;
    var trans=1.0;
    var color=vec3f(0);
    for(var i=0;i<steps;i++){
        let p=eye+ray*((f32(i)+0.5)*ds);
        let density=(0.45+smooth_noise(p.xz*0.23-drift))*exp(-0.38*max(0.0,p.y));
        var extinction=density*frame.air.x*frame.air.x*0.21;
        if frame.vortex.z>0.0 {
            // Moving spray bands around a clear core, rotating with the local flow.
            let delta=p.xz-frame.vortex.xy;
            let radius=length(delta);
            let omega=64.0/max(16.0,dot(delta,delta));
            let angle=atan2(delta.y,delta.x+0.00001)-mix(4.0,omega,smoothstep(4.0,6.0,radius))*frame.weather.x;
            let phase=angle*2.0+radius*2.6-p.y*3.1;
            let curls=smooth_noise(vec2f(radius*4.0+sin(angle)*2.0,p.y*6.0+cos(angle)*2.0));
            let spray=smoothstep(-0.2,1.3,sin(phase)+curls*0.85);
            let wall=radius-1.08-0.32*max(0.0,p.y);
            extinction+=exp(-wall*wall*2.5)*(0.06+0.93*spray)*smoothstep(0.52,1.18,radius);
        }
        let opacity=1.0-exp(-ds*extinction);
        var visible=1.0;
        if frame.air.y>0.0 && frame.options.x>0.0 {
            let sun=frame.sun*vec4f(p,1);
            let uv=sun.xy*vec2f(0.5,-0.5)+vec2f(0.5);
            let size=textureDimensions(shadow_map);
            if all(uv>=vec2f(0)) && all(uv<vec2f(1)) && sun.z>0.0 && sun.z<1.0 {
                visible=step(sun.z-0.0005,textureLoad(shadow_map,vec2i(uv*vec2f(size)),0));
            }
        }
        let d=p-frame.flame.xyz-vec3f(0,0.6,0);
        color+=trans*opacity*(fog+beam*visible+vec3f(1,0.31,0.047)*frame.flame.w/(0.6+dot(d,d)));
        trans*=1.0-opacity;
    }
    let base=bg.rgb;
    return output_rgb(color+trans*base);
}

fn reflection_color(pixel:vec2f,distortion:vec2f,ray:vec3f)->vec3f{
    if frame.viewport.z==0.0{return sky_color(ray);}
    let uv=pixel/frame.viewport.xy;
    let edge=min(uv,vec2f(1)-uv);
    let factor=smoothstep(0.0,0.08,min(edge.x,edge.y));
    let uv2=uv+distortion*vec2f(0.065,-0.10)*factor;
    var c=textureSampleLevel(mirror_map,edge_sampler,uv2,0.0).rgb;
    if frame.options.y==0.0 {c=pow(c,vec3f(2.2));}
    return c;
}

fn pool_uv(xz:vec2f)->vec2f {
    return (xz-frame.pool.xy)*frame.pool.zw+0.5;
}
fn bottom_depth(uv:vec2f)->f32{
    let dims=vec2i(textureDimensions(bed_depth));
    let texel=clamp(vec2i(uv*vec2f(dims)),vec2i(0),dims-1);
    return textureLoad(bed_depth,texel,0)*16.0-0.1;
}

// March along a refracted ray in metres. Only the highest solid at each
// horizontal position is represented. Limit the path at the pool walls.
fn underwater(p:vec3f,dir:vec3f,tint:vec3f,shade:f32)->vec3f{
    let uv=pool_uv(p.xz);
    let offset=p.y-frame.weather.w;
    let down=max(0.12,-dir.y);
    let drift=dir.xz*frame.pool.zw;
    let remaining=select(uv,vec2f(1)-uv,drift>vec2f(0));
    let wall=remaining/max(abs(drift),vec2f(0.000001));
    let limit=max(0.0,min(6.0,min(wall.x,wall.y)));
    let deep=mix(vec3f(0.006,0.12,0.17),tint*vec3f(0.10,0.22,0.28),0.52);
    var travel=0.0;
    var at=uv;
    var hit=false;
    for(var i=0u;i<20u;i++){
        let gap=(bottom_depth(at)+offset)/down-travel;
        if gap<=0.001 || travel>=limit {hit=true;break;}
        travel=min(limit,travel+min(gap,0.031+0.28*travel));
        at=uv+drift*travel;
    }
    if !hit || bottom_depth(at)>15.8 {return deep;}
    var bed=textureSampleLevel(bed_color,edge_sampler,at,0.0).rgb;
    if frame.options.y==0.0 {bed=pow(bed,vec3f(2.2));}
    let t=frame.weather.x;
    let floor_pos=p.xz+dir.xz*travel;
    // Moving light bands are anchored to the bed, independent of the eye.
    let phase=floor_pos*13.0+vec2f(sin(6.0*floor_pos.y+t),cos(8.0*floor_pos.x-t));
    let bands=sin(phase.x+t*1.1)+sin(phase.y-t*1.3)+0.6*cos(dot(phase,vec2f(0.8,0.66))+t);
    let caustic=exp(-6.0*abs(bands))*shade*min(frame.light_direction_intensity.w*0.42,1.0);
    bed*=0.86+0.58*caustic;
    let murk=frame.volume.y;
    let extinction=vec3f(4.4,1.05,0.63)+vec3f(7.5,6.0,5.1)*murk*murk;
    let trans=exp(-extinction*travel);
    let scatter=mix(deep,vec3f(0.075,0.19,0.155),murk);
    return bed*trans+scatter*(vec3f(1)-trans);
}

// Specular trail on the live water normals. Resolve sub-grid capillary
// waves in world space. Visibility is queried at the water receiver.
fn celestial_trail(p:vec3f,n:vec3f,v:vec3f,shade:f32)->vec3f{
    if frame.optics.x==0.0 {return vec3f(0);}
    let t=frame.weather.x;
    let l=frame.light_direction_intensity.xyz;
    let capillary=vec2f(sin(dot(p.xz,vec2f(31,83))+t*4.9),cos(dot(p.xz,vec2f(19,-103))+t*6.8));
    let micro=normalize(n+vec3f(capillary.x,0,capillary.y)*0.024);
    let ray=reflect(-v,micro);
    let delta=ray-l;
    let lateral=dot(delta.xz,vec2f(-l.z,l.x));
    let streak=exp(-lateral*lateral*570.0-delta.y*delta.y*58.0);
    let glint=exp(-dot(delta,delta)*468.0);
    let ridge=max(ridge_height(l,0.0),max(ridge_height(l,1.0),ridge_height(l,2.0)));
    let exposure=smoothstep(ridge-0.04,ridge+0.04,l.y);
    let energy=min(1.0,frame.light_direction_intensity.w*2.7)*shade*exposure;
    let tint=select(vec3f(0.54,0.78,1),mix(vec3f(1,0.42,0.11),vec3f(1,0.97,0.9),smoothstep(0.20,0.7,l.y)),frame.solar.y>=0.0);
    return tint*(0.43*streak+1.24*glint)*energy*(1.0-0.78*frame.weather.y);
}

// Fixed world-space arrival field. Growth along a spine costs less than
// filling its sides. Only the threshold moves, so branches never slide.
fn crystal(p:vec2f,clock:f32,pixel:f32)->vec4f {
    let grain=smooth_noise(p*655.);
    let w=vec2f(smooth_noise(p*35.),smooth_noise(p*29.+13.))-.5;
    let q=(p+.006*w+.00038*grain)*6.8;
    var best=4.;
    var second=4.;
    var ribs=0.;
    var axis=0.;
    for(var i=-1;i<=1;i++){
        for(var j=-1;j<=1;j++){
            let id=floor(q)+vec2f(f32(i),f32(j));
            let seed=noise2(id+7.86);
            let origin=id+.15+.7*vec2f(noise2(id),noise2(id-3.61));
            let delta=q-origin;
            let radius=length(delta);
            if radius>1.3 {continue;}
            let polar=atan2(delta.y,delta.x)+seed*4.;
            let sector=floor(polar*.95492966+.5);
            let a=polar-sector*1.04719755;
            let local=radius*vec2f(cos(a),abs(sin(a)));
            let s=noise2(id+sector*1.72);
            let pitch=.033+.064*s;
            let branch=local.x-.57735*local.y;
            let line=branch/pitch+.37*sin(branch*32.+s*14.)+.17*sin(branch*66.);

            let arm=noise2(vec2f(floor(line+.5),seed+sector));
            let tip=.014+(.035+.38*arm*arm)*smoothstep(.0,.38,local.x);
            let side=abs(fract(line+.5)-.5)*pitch;
            let angle=local.y-.58*side;
            let twig=abs(fract(angle*(44.+20.*s))-.5)*.018;
            let spur=min(side,.45*side+twig);
            let gap=min(local.y,spur+min(.075,.52*max(0.,local.y-tip)));
            let d=radius*(.066+.026*s)+gap*.67+twig*.25+seed*.04+.15*smoothstep(.86,1.3,radius);
            if d<best{
                second=best;
                best=d;
                let width=max(.003,pixel*6.8);
                ribs=(.29+.59*arm)*(1.-smoothstep(.0008,.005+width,gap))+.45*(1.-smoothstep(.0,.003+width,twig))*(1.-smoothstep(.005,.024,gap));
                ribs+=.47*(1.-smoothstep(.001,.006+width,local.y));
                axis=seed;
            }else{second=min(second,d);}
        }
    }
    let bands=smooth_noise(p*vec2f(18.,12.))-.5;
    let age=clock+.077-best+.030*bands+.003*(grain-.5);
    let seam=1.-smoothstep(.0001,.00085+pixel,second-best);
    return vec4f(age,ribs,seam,axis);
}

// Small lenticular inclusions with an offset dark rim and a sun-facing glint.
fn air_pockets(uv:vec2f,pixel:f32)->f32{
    let id=floor(uv);
    let seed=noise2(id+9.);
    let q=fract(uv)-.22-.56*vec2f(noise2(id),noise2(id+1.));
    let r=.024+.155*seed*seed*seed;
    let d=length(q);
    let aa=max(.009,pixel);
    let ring=1.-smoothstep(.005,.013+aa,abs(d-r));
    let cap=1.-smoothstep(r-aa,r+aa,d);
    let shine=1.-smoothstep(.0,.48*r+aa,length(q+vec2f(.36,.43)*r));
    return smoothstep(.44,.81,seed)*(.64*ring+1.55*shine-.34*cap);
}

// Each site cycles independently through growth, rupture and a receding ring.
fn boil(uv:vec2f,t:f32,heat:f32)->vec4f{
    var domes=vec4f(0);
    for(var i=-1;i<=1;i++){
        for(var j=-1;j<=1;j++){
            let id=floor(uv)+vec2f(f32(i),f32(j));
            let seed=noise2(id);
            let rate=noise2(id+2.72);
            let age=fract(t*(.67+rate*1.41)+seed);
            let q=uv-id-vec2f(.16)-.68*vec2f(seed,rate)-.064*vec2f(sin(t*7.+seed*21.),cos(t*6.+rate*35.));
            let r=length(q);
            let power=smoothstep(0.,.22,heat-.78*noise2(id+3.1));
            let size=.028+(.22+seed*.235)*smoothstep(0.,.75,age);
            let d=r/size;
            let cap=(1.-smoothstep(.9,1.04,d))*(1.-smoothstep(.71,.79,age))*power;
            let ring=(1.-smoothstep(.002,.047,abs(r-size-(age-.74)*1.7)))*smoothstep(.72,.79,age)*(1.-age)*3.8*power;
            let shine=pow(max(0.,1.-length(q/size-vec2f(-.29,-.47))),12.);
            let rim=smoothstep(.68,.98,d);
            domes+=vec4f(q/size*.41*cap+ring*q*.25,cap,(shine*3.2+rim*.59)*cap+.34*ring);
        }
    }
    return domes;
}

fn shade_pool(input:VertexOutput)->vec4f{
    let p=input.world_position;
    let t=frame.weather.x;
    let uv=input.local_normal.xy;
    let state=textureSampleLevel(water_map,albedo_sampler,water_uv(uv),0.0);
    let grad=(state.yz*255.0-vec2f(128.0))/150.0;
    let wave=vec2f(sin(11.0*p.x+6.0*p.z+t*2.5)+cos(16.0*p.z-t*3.7),
                   sin(18.0*p.z-5.0*p.x+t*2.0)+cos(7.0*p.x+t*2.2));
    let drift=flow(p);
    let tiny=vec2f(smooth_noise(p.xz*12.0-drift*t*0.27),smooth_noise(p.zx*17.0-drift.yx*t*0.22))-0.5;
    let phase=frame.optics.z;
    let speed=length(drift);
    let pixel=max(.00001,length(fwidth(p.xz))*.58);
    var ice=vec4f(-1.,0.,0.,0.);
    if phase<0. {
        let wall=2.*max(abs(uv.x-.5),abs(uv.y-.5));
        ice=crystal(p.xz,wall-1.15-phase*1.32,pixel);
    }
    let frozen=smoothstep(-.002-pixel,.002+pixel,ice.x);
    let along=drift/max(speed,.001);
    let x=dot(p.xz,along);
    let z=dot(p.xz,vec2f(-along.y,along.x));
    let fetch=smoothstep(.1,8.,speed);
    let chop=sin(14.*x+1.6*sin(z*3.)-10.*t)+.67*sin(28.*x-7.*z-14.*t)+.29*sin(53.*x+14.*z-18.*t);
    var ripple=(grad*1.35+wave*.004+fetch*(tiny*.16+along*.063*chop))*(1.-frozen);
    if frozen>0. {
        let slope=vec2f(smooth_noise(p.xz*36.),smooth_noise(p.zx*31.))-.5;
        ripple+=frozen*(slope*.021+vec2f(ice.w-.5,ice.y-.3)*.016);
    }
    var peaks=vec4f(0.);
    if phase>0. {
        peaks=boil(p.xz*8.,t,phase)+boil(p.xz*18.7+3.,t*1.33,phase)*.72;
        ripple+=peaks.xy+phase*(tiny*.18+wave*.045);
    }
    let n=normalize(vec3f(-ripple.x,1.0,-ripple.y));
    let v=safe_unit(frame.camera_position_specular.xyz-p);
    if frame.landscape.w==2.0 {
        // Approximate the sky window and the dark region at grazing angles.
        let up=refract(-v,-n,1.333);
        if dot(up,up)<0.001{return output_rgb(vec3f(0.024,0.24,0.31)*daylight());}
        return output_rgb(sky_color(up)*0.84+vec3f(0.02,0.12,0.13)*daylight());
    }
    let r=reflect(-v,n);
    let l=normalize(frame.light_direction_intensity.xyz);
    let fresnel=0.072+0.89*pow(1.0-clamp(dot(v,n),0.0,1.0),3.6);
    let shade=visibility(p,max(0.0,dot(n,l)));
    var pool=mix(vec3f(0.008,0.091,0.133),input.color.rgb,0.32)*(0.55+0.3*shade);
    if frame.volume.w>0.0{
        let dir=refract(-v,n,0.751);
        pool=underwater(p,dir,input.color.rgb,shade);
    }
    let reflected_light=reflection_color(input.clip_position.xy,ripple,r);
    var specular=vec3f(pow(max(0.0,dot(r,l)),320.0)*shade*frame.light_direction_intensity.w);
    if frame.solar.w>0.0 {
        specular=celestial_trail(p,n,v,shade)*(1.-frozen)+specular*frozen;
    }
    var foam=0.0;
    if frame.volume.z>0.0 {
        let bubbles=0.46*smooth_noise(p.xz*86.0+wave*0.64)+0.54*smooth_noise(p.xz*14.0+grad*1.4);
        foam=smoothstep(0.035,0.69,state.a*(0.14+1.4*bubbles))*(0.33+0.67*smoothstep(0.24,0.67,bubbles));
    }
    let fire=fire_light(p,n)*(0.13+2.6*pow(max(0.0,dot(r,safe_unit(frame.flame.xyz+vec3f(0,0.55,0)-p))),64.0));
    let clear=mix(pool*daylight(),reflected_light,fresnel)+specular+fire;
    var result=mix(clear,vec3f(0.86,0.97,1)*(0.58+0.39*shade)*daylight(),foam*0.95);
    if frozen>0. {
        let age=smoothstep(.0,.21,ice.x);
        let under=p.xz-v.xz*.012;
        let cloud=smooth_noise(p.xz*15.)*.55+smooth_noise(p.xz*64.)*.3+smooth_noise(p.xz*317.)*.15;
        let air=air_pockets(under*48.,pixel*48.)+.56*air_pockets(under*113.,pixel*113.);
        let ridge=(1.-smoothstep(.0,.005,ice.x))*.25;
        let vein=(.31*ice.y+.26*ice.z)*(.20+cloud)*(.98-.54*age)+ridge;
        let light=daylight()*(.52+.48*shade);
        let haze=age*(.08+.64*cloud*cloud);
        let glass=mix(pool*vec3f(.49,.72,.90)*daylight(),reflected_light,.15+.72*fresnel);
        let slab=mix(glass,vec3f(.39,.65,.78)*light,haze)+specular*.36;
        let inclusion=(.03+.48*age)*air*(.08+cloud);
        result=mix(result,slab+vec3f(.77,.94,1.)*light*(vein+inclusion),frozen);
    }
    if phase>0. {result=result*(1.-.4*min(1.,peaks.z))+peaks.w*vec3f(.83,.94,1.);}
    return output_rgb(result);
}

// Fetch depth only for the upper receiver of each column. Never blend
// heights across a roof edge. The two remaining components are slopes of
// small travelling rings generated by impacts recorded on the CPU.
fn rain_at(world:vec3f)->vec3f {
    if frame.film_grid.w==0.0 {return vec3f(frame.viewport.w,0,0);}
    let grid=(world.xz-frame.film_grid.xy)*frame.film_grid.z;
    let size=vec2i(textureDimensions(rain_film));
    let cell=vec2i(floor(grid));
    if any(cell<vec2i(0)) || any(cell>=size) {return vec3f(frame.viewport.w,0,0);}
    let here=textureLoad(rain_film,cell,0);
    let height=dot(here.rg,vec2f(256,1))*(255.0/128.0);
    if world.y<height-0.012 {return vec3f(0);}
    if world.y>height+0.012 {return vec3f(frame.viewport.w,0,0);}
    var wave=vec2f(0);
    if here.b>0.08 && frame.film_grid.z>=4.0 {
        for(var j=-1;j<=1;j++){
            for(var i=-1;i<=1;i++){
                let q=cell+vec2i(i,j);
                if any(q<vec2i(0)) || any(q>=size) {continue;}
                let neighbour=textureLoad(rain_film,q,0);
                if neighbour.a==0.0 || any(here.rg!=neighbour.rg) {continue;}
                let delta=grid-(vec2f(q)+0.5);
                let r=max(0.001,length(delta));
                let band=(r-(1.0-neighbour.a)*1.12)*7.0;
                wave+=delta/r*(band*exp(-band*band)*neighbour.a);
            }
        }
    }
    return vec3f(1.0-exp(-3.2*here.b),wave*0.31);
}

// A point belongs to a mark only at the receiver elevation. Scorch marks
// can extend down to the adjacent floor. Disturb both colour and microsurface.
struct Weathering{
    tint:vec3f,
    slope:vec2f,
    rough:f32,
}
fn weathering(p:vec3f,n:vec3f,roughness:f32,tint:vec3f,mode:f32)->Weathering{
    var out=Weathering(tint,vec2f(0),roughness);
    if n.y<0.44 {return out;}
    for(var i=0u;i<frame.history.x;i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let kind=m.response.y;
        if kind>=6. {continue;}
        let soot=kind==3.0;
        if abs(delta.y)>select(0.018,0.42,soot) || (soot && delta.y>0.105){continue;}
        let q=delta.xz/m.origin.w;
        let d2=dot(q,q);
        if d2>=1.0 {continue;}
        let grit=smooth_noise(p.xz*53.0);
        let edge=0.76+0.38*smooth_noise(q*6.8);
        let r=sqrt(d2)/edge;
        let amount=m.response.x*(1.0-smoothstep(0.52,0.98,r));
        let axis=q/max(0.05,length(q));
        if kind==0.0 {
            let fibre=sin(74.0*q.y+9.0*q.x+grit*6.0);
            let scratch=amount*(0.39+0.61*smoothstep(-0.02,0.72,fibre));
            out.tint=mix(out.tint,vec3f(0.58,0.36,0.16),scratch);
            out.rough=mix(out.rough,0.96,scratch);
            out.slope+=vec2f(0.12,0.36)*scratch*fibre;
        }else if kind==1.0{
            let rim=exp(-92.0*(r-0.64)*(r-0.64));
            out.tint*=1.0-amount*0.68+0.38*m.response.x*rim;
            out.slope-=axis*(0.63*amount-0.36*rim*m.response.x);
            out.rough=mix(out.rough,0.89,amount);
        }else if kind==2.0{
            let a=atan2(q.y,q.x+0.00001);
            let rays=abs(sin(a*5.0+2.7*smooth_noise(q*5.0)+0.32*grit))*r;
            let cracks=1.0-smoothstep(0.016,0.067,rays);
            let chips=smoothstep(0.27,0.76,grit)*(1.0-smoothstep(0.21,0.68,r));
            out.tint=mix(out.tint,vec3f(0.024,0.019,0.017),min(1.0,amount*(cracks+chips)));
            out.rough=mix(out.rough,0.98,amount);
            out.slope+=axis*amount*(chips-cracks)*0.43;
        }else if soot {
            let scorch=amount*(0.71+0.29*grit);
            let charred=mix(vec3f(0.014,0.009,0.007),vec3f(0.16,0.047,0.013),r);
            out.tint=mix(out.tint,charred,scorch*select(0.74,1.0,mode==1.0));
            out.rough=mix(out.rough,0.95,scorch);
        }else if kind==4.0{
            out.tint*=1.0-0.41*amount;
            out.rough=mix(out.rough,0.13,amount);
        }else{
            out.tint=mix(out.tint,vec3f(0.64,0.39,0.15)*(0.72+grit*0.48),amount);
            out.rough=mix(out.rough,0.97,amount);
        }
    }
    for(var i=frame.history.x;i<frame.history.x+frame.history.y;i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let size=vec2f(m.origin.w,m.response.x);
        let tag=floor(m.response.w*0.5);
        let opacity=m.response.w-2.0*tag;
        if tag==0.0 {
            if delta.y>0.004 || delta.y < -0.75 {continue;}
            let edge=max(abs(delta.xz)-size,vec2f(0));
            let dist=dot(edge,edge)+delta.y*delta.y;
            let falloff=0.1+min(0.27,size.x+size.y)*0.43;
            out.tint*=1.0-opacity*(1.0-smoothstep(0.0,falloff*falloff*2.7,dist));
            continue;
        }
        if abs(delta.y)>0.018 || dot(delta.xz,delta.xz)>dot(size,size){continue;}
        let forward=m.response.yz;
        let side=vec2f(-forward.y,forward.x);
        let q=vec2f(dot(delta.xz,side),dot(delta.xz,forward))/size;
        // Two rounded pads, a narrow arch, and a broken chevron tread.
        let toe=length(vec2f(q.x,(q.y-0.35)*1.43));
        let heel=length(vec2f(q.x*1.14,(q.y+0.58)*2.25));
        let outer=min(toe,heel);
        let sole=1.0-smoothstep(0.81,1.01,outer);
        let ridges=sin(q.y*24.0-abs(q.x)*3.9);
        let tread=0.67+0.33*smoothstep(-0.15,0.44,ridges);
        let imprint=opacity*sole*tread;
        let rim=opacity*(1.0-smoothstep(0.0,0.2,abs(outer-0.93)));
        out.tint*=1.0-imprint*select(0.72,0.48,tag==3.0)+rim*0.24;
        out.slope+=(-q.x*side*(0.56*rim)+forward*0.26*ridges*imprint);
        if tag==2.0 {out.rough=mix(out.rough,0.12,imprint);}
    }
    return out;
}

fn shade_surface(input:VertexOutput,span:vec3f) -> vec4f {
    var n=safe_unit(input.world_normal);
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let v=safe_unit(frame.camera_position_specular.xyz-input.world_position);
    let p=input.local*input.surface.x;
    let mode=input.surface.w;
    let w=abs(input.local_normal);
    var uv=p.xy;
    var footprint=span.xy;
    var tangent=input.basis_x;
    var bitangent=input.basis_y;
    if w.y>=max(w.x,w.z){
        if mode==1.0 {
            uv=p.zx;
            footprint=span.zx;
            tangent=input.basis_z;
            bitangent=input.basis_x;
        }else{
            uv=p.xz;
            footprint=span.xz;
            bitangent=input.basis_z;
        }
    }else if w.x>w.z{
        uv=p.zy;
        footprint=span.zy;
        tangent=input.basis_z;
    }
    if mode==8.0 {
        // Tree colours identify thin, two-sided blades. Restrict the bark
        // response to brown wood, leaving dry litter and grass stems alone.
        let green=smoothstep(0.0,0.042,input.color.g-input.color.r);
        let bark=smoothstep(0.76,0.81,input.color.g/max(0.0001,input.color.r))*(1.0-green);
        var albedo=input.color.rgb;
        if bark>0.0 {
            // Object-space fluting moves with the wood. Each of the two
            // projections fades independently as its ridges go sub-pixel.
            let warp=0.052*(smooth_noise(p.xy*3.1+p.zy*1.6)-0.5);
            let xy=relief(p.xy+vec2f(warp,0),span.xy,vec2f(39,7));
            let zy=relief(p.zy+vec2f(-warp,9.3),span.zy,vec2f(53,9));
            let split=1.0-smoothstep(-0.49,-0.15,xy.x+zy.x);
            albedo*=1.0+bark*(0.6*(xy.x+zy.x)-0.37*split);
            let slope=input.basis_x*xy.y+input.basis_z*zy.y;
            n=safe_unit(n-0.31*bark*(slope-n*dot(n,slope)));
        }
        let f=p;
        let fibres=smooth_noise(f.xz*vec2f(61.,78.)+vec2f(6.,-5.)*f.y);
        let pits=smooth_noise(f.xy*vec2f(159.,39.)+f.zy*vec2f(186.,14.));
        let furrow=smoothstep(.22,.48,fibres+.20*(pits-.5));
        let mask=(1.-green)*(1.-smoothstep(1.6,3.,distance(frame.camera_position_specular.xyz,input.world_position)));
        albedo*=mix(1.,(.52+1.6*furrow)*(.55+1.15*pits),mask);
        for(var i=0u;i<frame.history.x;i++){
            let m=frame.marks[i];
            if m.response.y==6. {
                let v0=(input.world_position-m.origin.xyz)/m.origin.w;
                let grain=smooth_noise(input.world_position.xz*160.+input.world_position.y*8.);
                let d=length(v0*vec3f(.75,.56,1.))+.38*grain+.13*smooth_noise(input.world_position.xy*80.);
                albedo=mix(albedo,mix(vec3f(.092,.038,.016),vec3f(.95,.52,.193)*(.45+grain),1.-smoothstep(.78,.93,d)),1.-smoothstep(.94,1.09,d));
            }
        }
        // Two object-space projections keep the photographed furrows aligned with the trunk.
        var relief_color=vec3f(1.);
        var pores=0.;
        if bark>0. {
            let lod=clamp(log2(max(1.,1280.*max(span.y,max(span.x,span.z)))),0.,10.);
            let weight=w.x/max(.0001,w.x+w.z);
            let xy=p.xy*vec2f(1.25,-1.25);
            let zy=p.zy*vec2f(1.25,-1.25)+.27;
            let col=mix(textureSampleLevel(measured,albedo_sampler,xy,0,lod),textureSampleLevel(measured,albedo_sampler,zy,0,lod),weight);
            let a=textureSampleLevel(measured,albedo_sampler,xy,1,lod);
            let b=textureSampleLevel(measured,albedo_sampler,zy,1,lod);
            let perturb=mix(input.basis_x*(2.*a.r-1.)+input.basis_y*(2.*a.g-1.),input.basis_z*(2.*b.r-1.)+input.basis_y*(2.*b.g-1.),weight);
            n=safe_unit(n+.73*bark*(perturb-n*dot(n,perturb)));
            pores=mix(a.a,b.a,weight);
            relief_color=clamp(col.rgb*col.rgb*5.4,vec3f(.18),vec3f(2.6))*(.48+pores);
            albedo=mix(albedo,.27*albedo+.171*relief_color,bark);
            albedo*=1.+(.5-col.a)*.22;
        }
        let ndl=dot(l,n);
        let light=visibility(input.world_position,abs(ndl));
        let transmission=pow(max(0.0,dot(-l,v)),3.0)*green;
        let diffuse=mix(max(0.0,ndl),abs(ndl)*0.63+0.14,green);
        if frame.solar.w>0.0 {
            // Silvery olive leaves retain some of their green in dry soil.
            let season=mix(vegetation(),vec3f(1),0.38*(1.0-frame.season.w));
            albedo=mix(albedo*mix(vec3f(1),season,green),vec3f(0.85,0.9,1),frame.season.z*max(0.0,n.y));
        }
        let sun=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*light;
        let fill=frame.light_color_ambient.w*vec3f(0.7,0.84,0.99)*(0.82+0.18*n.y);
        let sheen=green*max(ndl,0.0)*pow(max(0.0,dot(n,safe_unit(l+v))),23.0);
        let marbling=smooth_noise(p.xz*15.+p.y*7.);
        let silver=mix(vec3f(.62,.78,.59),vec3f(1.07,1.11,1.01),marbling);
        albedo*=mix(vec3f(1.),silver,green);
        let light_leaf=.84*bounce_light(input.world_position,n)+fill*(.81+.45*marbling)+sun*(diffuse*0.36+transmission*vec3f(0.32,0.41,0.19));
        var damage=select(input.color.a,input.color.a-2.,input.color.a>=2.);
        let at=input.world_position-frame.strike.xyz;
        let split=abs(at.x-.095-.062*sin(at.y*4.)-.092*(smooth_noise(at.xy*11.)-.5));
        let path=(1.-smoothstep(.21,.46,length(at.xz)))*step(at.y,.04)*step(-.018,at.z);
        if local_scar() && input.color.a<2.{
            let m=frame.marks[0];
            damage=char_at((input.world_position.y-m.origin.y)/max(.5,m.origin.w))*path*(1.-smoothstep(.045,.15,split));
        }
        let grain3=input.world_position;
        let twist=smooth_noise(grain3.xy*13.+grain3.zy*7.);
        let fibre=vec2f(grain3.x*87.+grain3.z*39.+twist*1.7,grain3.y*21.+grain3.z*31.);
        let fissure=.76*smooth_noise(fibre)+.24*smooth_noise(fibre*2.7);
        let flake=smooth_noise(grain3.xy*167.+grain3.zy*97.);
        let charred=vec3f(.046,.044,.043)*(.18+1.65*flake)+vec3f(.31,.28,.25)*smoothstep(.5,.91,fissure);
        let dead=mix(albedo,vec3f(.33,.096,.014),smoothstep(.0,.31,damage));
        albedo=mix(dead,charred*(.33+.86*relief_color),smoothstep(.2,.82,damage));
        let residual=frame.optics.w;
        if local_scar() && input.color.a<2. {
            // Permanent, splintered edge. Its colour is independent of embers and heat.
            let grain=smooth_noise(at.xy*vec2f(126.,36.)+at.zy*69.);
            let plate=smooth_noise(at.zy*vec2f(52.,9.)+at.xy*vec2f(46.,3.));
            let rim=.009+.031*grain+.015*plate;
            let peeled=(1.-smoothstep(rim*.52,rim,split))*path;
            let groove=(1.-smoothstep(.001,.008+.005*plate,split))*path;
            let wood=mix(vec3f(.26,.108,.042),vec3f(.81,.59,.32),grain);
            albedo=mix(albedo,wood,peeled*(1.-damage));
            albedo*=1.-.85*groove;
        }
        let ember=vec3f(1.49,.082,.003)*residual*damage*(1.36-.9*pores)*(1.-smoothstep(.21,.32,fissure))*
            smoothstep(.5,.8,flake+.21*residual)*(.68+.32*sin(frame.weather.x*5.6+fissure*29.));
        return output_rgb(albedo*(light_leaf+fire_light(input.world_position,n))+sun*sheen*.096+ember);
    }
    let finish=pattern(uv,footprint,mode,input.surface.z,input.color.rgb);
    var micro=clamp(input.surface.y+finish.rough_delta,0.08,1.0);
    var slope=finish.slope;
    if mode==5.0 && frame.landscape.z>0.0{
        let detail=textureSampleLevel(detail_map,albedo_sampler,uv,0.0).rgb;
        slope=clamp((detail.rg*255.0-128.0)/127.0,vec2f(-1),vec2f(1));
        micro=clamp(micro*detail.b,0.08,1.0);
    }
    if dot(slope,slope)>0.0 {
        let u=safe_unit(tangent-n*dot(n,tangent));
        let b=safe_unit(bitangent-n*dot(n,bitangent)-u*dot(u,bitangent));
        n=safe_unit(n*sqrt(max(0.001,1.0-dot(slope,slope)))+u*slope.x+b*slope.y);
    }
    var rain=vec3f(0);
    if (frame.solar.w==0.0 || frame.viewport.w>0.0) && frame.options.z>0.0 && frame.options.w>=0.0 && n.y>0.1 {
        rain=rain_at(input.world_position);
    }
    let wet=rain.x*smoothstep(0.1,0.96,n.y)*(1.0-frame.season.z);
    var film=0.0;
    if wet>0.0 {
        let at=input.world_position.xz;
        let streak=0.62*smooth_noise(at*vec2f(2.2,0.87))+0.25*smooth_noise(at*5.2)+0.13*smooth_noise(at*17.0);
        film=wet*smoothstep(0.38,0.69,streak+wet*0.13);
    }
    n=safe_unit(n+vec3f(rain.y,0,rain.z)*film);
    var base = input.color.rgb*finish.tint;
    if mode==1.0 || mode==3.0 {
        base*=mix(vec3f(1),vec3f(0.73,0.66,0.58),wet);
    }
    if frame.season.z>0.0 && n.y>0.23 && frame.film_grid.w>0.0 {
        let cell=vec2i(floor((input.world_position.xz-frame.film_grid.xy)*frame.film_grid.z));
        if all(cell>=vec2i(0)) && all(cell<vec2i(textureDimensions(rain_film))) {
            let height=dot(textureLoad(rain_film,cell,0).rg,vec2f(256,1))*(255.0/128.0);
            if input.world_position.y>=height-0.012 {
                base=mix(base,vec3f(0.86,0.92,1),frame.season.z*smoothstep(0.23,0.89,n.y));
            }
        }
    }
    if frame.history.x+frame.history.y>0u {
        let worn=weathering(input.world_position,n,micro,base,mode);
        base=worn.tint;
        micro=worn.rough;
        n=safe_unit(n+vec3f(worn.slope.x,0,worn.slope.y));
    }
    let h = safe_unit(l+v);
    let nv = clamp(dot(n,v),0.0001,1.0);
    let nl = clamp(dot(n,l),0.0,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(v,h),0.0,1.0);
    let rough = mix(micro,max(0.085,micro*0.24),wet);
    let metal = input.surface.z;
    let f0 = mix(vec3f(0.04),base,metal);
    let fresnel = f0 + (vec3f(1.0)-f0)*pow(1.0-vh,5.0);
    let a2 = rough*rough*rough*rough;
    let d = nh*nh*(a2-1.0)+1.0;
    let distribution = a2 / (3.14159265*d*d);
    let k = (rough+1.0)*(rough+1.0)/8.0;
    let smith = 0.25/((nv*(1.0-k)+k)*(nl*(1.0-k)+k));
    let diffuse = (vec3f(1.0)-fresnel)*(1.0-metal)*base/3.14159265;
    let direct = (diffuse + distribution*smith*fresnel)*frame.light_color_ambient.rgb
        * (nl * frame.light_direction_intensity.w * visibility(input.world_position,nl));
    var sky = mix(vec3f(0.52,0.48,0.45),vec3f(0.88,0.95,1.0),0.5+0.5*n.y);
    if frame.options.z>0.0 {
        // Cool skylight on tilted planes, earth bounce on their undersides.
        let upper=vec3f(0.66,0.81,1.02);
        let lower=vec3f(0.49,0.35,0.23);
        let ambient_tint=mix(lower,upper,0.5+0.5*n.y);
        let overcast=clamp(frame.weather.y,0.0,1.0);
        sky=mix(ambient_tint,sky,0.58*overcast+0.25*frame.season.z);
    }
    let ambient = (base*(1.0-metal)+f0*(1.05-0.45*rough))*sky*frame.light_color_ambient.w;
    let indirect=diffuse*bounce_light(input.world_position,n);
    var rgb=direct+ambient+indirect;
    if frame.options.z>0.0 {
        if wet>0.001 {
            let ray=reflect(-v,n);
            var sheen=sky_color(ray);
            // Reuse the pool reflection only on coplanar paving in the main view.
            if frame.options.w==0.0 && frame.viewport.z>0.0 && abs(input.world_position.y-frame.weather.w)<0.004 {
                sheen=reflection_color(input.clip_position.xy,n.xz*0.73,ray);
            }
            rgb=mix(rgb*(1.0-0.34*wet),sheen,film*(0.12+0.78*pow(1.0-nv,2.4)));
        }
        if metal>0.54 {
            let ray=reflect(-v,n);
            let sheen=sky_color(ray);
            let horizon=smoothstep(-0.19,0.11,ray.y);
            let broad=mix(vec3f(0.084,0.053,0.039),vec3f(0.45,0.61,0.77),horizon)*daylight();
            let shine=mix(sheen,broad,smoothstep(0.12,0.54,rough));
            let edge=pow(1.0-nv,3.8);
            let patina=smooth_noise(input.world_position.xy*vec2f(22.,31.)+input.world_position.zy*13.);
            let brushed=smooth_noise(input.world_position.xy*vec2f(12.,613.)+input.world_position.zy*14.);
            rgb=(rgb*.69+shine*mix(base,vec3f(1),edge)*(.98-.63*rough))*(.64+.39*patina+.27*brushed);
        } else if rough<0.25 && input.surface.w==0.0 {
            let env=sky_color(reflect(-v,n));
            rgb=mix(rgb,env,(0.32+0.38*pow(1.0-nv,3.0))*(1.0-rough));
        }
        rgb+=fire_light(input.world_position,n)*(0.105+base);
        let pit=input.world_position-frame.flame.xyz;
        if !burning_tree() && frame.optics.w>0. && abs(pit.x)<.51 && abs(pit.z)<.50 && abs(pit.y)<.36 && mode!=1. {
            let iron=input.world_position;
            let pits=smooth_noise(iron.xy*201.+iron.zy*145.);
            let oxide=smooth_noise(iron.xz*32.+iron.y*14.+pits*.48);
            let soot=smoothstep(.18,.84,oxide);
            rgb=rgb*(.45+.73*pits)*mix(vec3f(.7,.74,.82),vec3f(.91,.55,.31),soot);
        }
        let delta=input.world_position-frame.flame.xyz;
        if mode==1. && abs(delta.y)<.13 && length(delta.xz)<.58 && frame.optics.w>0. {
            // Fixed grain, with luminous cracks that cool after the flame dies.
            let grain=smooth_noise(input.world_position.xz*vec2f(163.,23.));
            let ash=smooth_noise(input.world_position.xz*207.);
            let crust=smooth_noise(input.world_position.xz*vec2f(21.,16.)+.31*grain);
            let line=1.-smoothstep(.013,.082,abs(crust-.52));
            let coal=(1.-smoothstep(.24,.56,length(delta.xz)))*frame.optics.w;
            let flicker=.8+.2*sin(frame.weather.x*6.+ash*6.);
            rgb*=1.-coal*(.96-.19*ash);
            rgb+=vec3f(2.42,.19,.003)*coal*coal*(.022+line*grain*grain)*flicker;
        }
    }
    return output_rgb(rgb);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Take derivatives in uniform control flow, ahead of any discard.
    let span=fwidth(input.local)*input.surface.x;
    if input.surface.w==8. && input.color.a>2.8 {discard;}
    if frame.options.w<0.0 {
        if input.surface.w==6.0 || input.surface.w==7.0 { discard; }
        let uv=water_uv(pool_uv(input.world_position.xz));
        let height=textureSampleLevel(water_map,albedo_sampler,uv,0.0).x;
        if input.world_position.y>frame.weather.w+(height*255.0-128.0)/1200.0 { discard; }
        if input.surface.y>0.0 {return encode_target(shade_surface(input,span));}
    }
    if frame.options.w>0.0 && (input.surface.w==6.0 || input.world_position.y<=frame.weather.w+0.0001){discard;}
    if input.surface.w==7.0 {
        let ray=safe_unit(input.world_position-frame.camera_position_specular.xyz);
        return encode_target(through_gas(input.world_position,output_rgb(sky_color(ray))));
    }
    if input.surface.w==6.0 {return encode_target(aerial_layer(input.world_position,through_gas(input.world_position,shade_pool(input))));}
    if input.surface.y>0.0 {return encode_target(aerial_layer(input.world_position,through_gas(input.world_position,shade_surface(input,span))));}
    let normal = normalize(input.world_normal);
    let direction_to_light = normalize(frame.light_direction_intensity.xyz);
    let diffuse = max(dot(normal, direction_to_light), 0.0) * frame.light_direction_intensity.w;
    var specular = 0.0;
    let specular_intensity = frame.camera_position_specular.w;
    if (specular_intensity > 0.0 && input.surface.x > 0.0 && diffuse > 0.0) {
        let view_direction = normalize(frame.camera_position_specular.xyz - input.world_position);
        let half_vector = normalize(direction_to_light + view_direction);
        specular = pow(max(dot(normal, half_vector), 0.0), input.surface.x) * specular_intensity;
    }
    let illumination = vec3<f32>(frame.light_color_ambient.w)
        + frame.light_color_ambient.xyz * diffuse
        + frame.light_color_ambient.xyz * specular;
    if frame.options.y == 2.0 {
        return encode_target(vec4<f32>(input.color.rgb * illumination, 1.0));
    }
    return vec4<f32>(clamp(input.color.rgb * illumination, vec3<f32>(0.0), vec3<f32>(1.0)), input.color.a);
}
