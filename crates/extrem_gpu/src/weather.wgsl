struct Frame {
    vp:mat4x4f, light:vec4f, ambient:vec4f, eye:vec4f, options:vec4f, sun:mat4x4f,
    weather:vec4f, flame:vec4f,
    viewport:vec4f, volume:vec4f, pool:vec4f, landscape:vec4f, film_grid:vec4f,
    solar:vec4f, // unit solar direction, enabled
    air:vec4f, // fog, shafts, storm, lightning pulse
    vortex:vec4f, // centre XZ, enabled, prevailing Z
    season:vec4f, // season, soil moisture, snow, drought
    lunar:vec4f, // direction, phase index
    optics:vec4f, // celestial glints, stars, reserved
}
@group(0) @binding(0) var<uniform> frame:Frame;
struct Sprite {
    @builtin(position) pos:vec4f,
    @location(0) uv:vec2f,
    @location(1) attr:vec4f,
}


// Same bounded tangential and inward field as Front::wind_at.
fn flow(p:vec3f)->vec2f{
    if frame.vortex.z==0.0 {return vec2f(frame.weather.z,frame.vortex.w);}
    let d=p.xz-frame.vortex.xy;
    return vec2f(-d.y-0.14*d.x,d.x-0.14*d.y)*(64.0/max(16.0,dot(d,d)));
}

@vertex
fn vs(@builtin(vertex_index) i:u32,@location(0) origin:vec4f,@location(1) attr:vec4f)->Sprite{
    let corners=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(1,1),vec2f(-1,-1),vec2f(1,1),vec2f(-1,1));
    let q=corners[i];
    let axes=transpose(frame.vp);
    let right=normalize(axes[0].xyz);
    let up=normalize(axes[1].xyz);
    var offset=right*q.x+up*q.y;
    if attr.x<0.5 {
        let drift=flow(origin.xyz)*-0.075;
        offset=right*q.x*0.032+vec3f(drift.x,1,drift.y)*q.y;
    } else if attr.x<1.5 {
        offset=right*q.x+up*q.y*1.65;
    }
    return Sprite(frame.vp*vec4f(origin.xyz+offset*origin.w,1),q,attr);
}

@fragment
fn fs(p:Sprite)->@location(0) vec4f {
    let a=p.attr;
    var q=p.uv;
    var c=vec3f(0.75,0.89,1);
    var k=smoothstep(0.45,1.75,1.0/p.pos.w);
    if a.x>0.5 && a.x<1.5 {
        q.x+=0.19*sin(q.y*4.0+a.z*22.0+a.y*6.0);
        q.x*=1.1+q.y*0.38;
        let temp=clamp(a.y*0.74+length(q)*0.46,0.0,1.0);
        c=mix(vec3f(1,1,0.69),vec3f(1,0.21,0.016),smoothstep(0.18,0.94,temp));
    } else if a.x>=1.5 && a.x<2.5 {
        q+=0.12*vec2f(sin(q.y*7.0+a.z*35.0),sin(q.x*8.0+a.z*49.0));
        c=mix(vec3f(0.19,0.21,0.25),vec3f(0.68,0.72,0.77),a.y*0.72+q.y*0.11);
        k*=0.42;
    } else if a.x>=2.5 && a.x<3.5 {
        c=vec3f(1.0,0.72,0.15);
    }
    if a.x>4.5 {c=vec3f(0.94,0.98,1);}
    if frame.solar.w>0.0 && (a.x<0.5 || a.x>=3.5) {c*=0.36+0.64*smoothstep(-0.2,0.3,frame.solar.y)+0.4*frame.air.w;}
    let alpha=(1.0-smoothstep(0.04,1.0,dot(q,q)))*k*a.w;
    if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
    return vec4f(c,alpha);
}
