
// Align the wave grid's endpoints with the first and last texel centres.
fn water_uv(uv:vec2f)->vec2f{
    let size=vec2f(textureDimensions(water_map));
    return (clamp(uv,vec2f(0),vec2f(1))*(size-1.0)+0.5)/size;
}

// Wind is evaluated from rest positions so neighbouring triangles share the
// same displaced edge. The root is fixed. CPU bounds reserve 16 cm per axis.

// Same bounded tangential and inward field as Front::wind_at.
fn flow(p:vec3f)->vec2f{return flow_with(p,frame.weather.z);}
fn flow_with(p:vec3f,strength:f32)->vec2f{
    if frame.vortex.z==0.0 {return vec2f(strength,frame.vortex.w);}
    let d=p.xz-frame.vortex.xy;
    return vec2f(-d.y-0.14*d.x,d.x-0.14*d.y)*(64.0/max(16.0,dot(d,d)));
}

fn wind_at(p:vec3f,local_y:f32,height:f32)->vec3f{
    return wind_sample(p,local_y,height,frame.weather.x,frame.weather.z);
}

// Wind displacement at time `t` (seconds) for a wind speed `strength`; the
// geometry prepass also evaluates it for the previous frame.
fn wind_sample(p:vec3f,local_y:f32,height:f32,t:f32,strength:f32)->vec3f{
    let wind=clamp(strength/4.0,-1.0,1.0)*frame.landscape.y;
    let tip=smoothstep(0.06,1.0,local_y+0.5);
    let wave=sin(t*1.9+p.z*1.2+p.x*0.68);
    let flutter=sin(dot(p,vec3f(9.2,3.8,11.3))+t*6.8);
    if frame.solar.w>0.0 {
        let v=flow_with(p,strength);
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

// Vertex stage shared by the forward views and the probe capture.
fn mesh_vertex(
    position: vec3<f32>,
    color: vec3<f32>,
    normal: vec3<f32>,
    model_0: vec4<f32>,
    model_1: vec4<f32>,
    model_2: vec4<f32>,
    model_3: vec4<f32>,
    tint: vec4<f32>,
    material: vec4<f32>,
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
    return mesh_vertex(position, color, normal, model_0, model_1, model_2, model_3, tint, material);
}

