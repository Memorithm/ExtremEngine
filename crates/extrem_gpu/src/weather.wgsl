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
    } else if attr.x>=2.5 && attr.x<3.5 {
        // Long, fine incandescent trails lean with the rising hot parcels.
        let drift=flow(origin.xyz);
        let lean=clamp(dot(drift,right.xz)*0.14,-1.2,1.2);
        offset=right*(q.x*0.52+q.y*lean)+up*q.y*(1.3+attr.z);
    } else if attr.x>=5.5 {
        let drift=flow(origin.xyz);
        let stretch=clamp(dot(drift,right.xz)*0.13,-1.0,1.0);
        if attr.x<6.5 {
            offset=right*(q.x*(1.0+abs(stretch)*0.42)+q.y*stretch*0.32)+up*q.y*0.76;
        } else {
            offset=right*(q.x+q.y*stretch)+up*q.y*0.64;
        }
    }
    return Sprite(frame.vp*vec4f(origin.xyz+offset*origin.w,1),q,attr);
}

fn grain(p:vec2f)->f32{
    let a=fract(vec3f(p.xyx)*vec3f(0.1031,0.1030,0.0973));
    let b=a+vec3f(dot(a,a.yzx+vec3f(33.33)));
    return fract((b.x+b.y)*b.z);
}

// A two-scale density mask rotates independently for each parcel.
fn billow(uv:vec2f)->f32{
    let cell=floor(uv);
    let s=smoothstep(vec2f(0),vec2f(1),fract(uv));
    return mix(mix(grain(cell),grain(cell+vec2f(1,0)),s.x),
               mix(grain(cell+vec2f(0,1)),grain(cell+vec2f(1)),s.x),s.y);
}

fn eddies(q:vec2f,age:f32,seed:f32)->f32{
    let angle=seed*6.283+(2.0+seed*3.0)*age;
    let axis=vec2f(cos(angle),sin(angle));
    let uv=vec2f(dot(q,axis),dot(q,vec2f(-axis.y,axis.x)))+vec2f(seed*11.0,age);
    return 0.63*billow(uv*2.7)+0.37*billow(uv*7.9);
}

@fragment
fn fs(p:Sprite)->@location(0) vec4f {
    let a=p.attr;
    var q=p.uv;
    var c=vec3f(0.75,0.89,1);
    var k=smoothstep(0.45,1.75,1.0/p.pos.w);
    let daylight=select(1.0,0.30+0.70*smoothstep(-0.2,0.3,frame.solar.y)+0.4*frame.air.w,frame.solar.w>0.0);
    if a.x>0.5 && a.x<1.5 {
        // Optional isolated flame sprites. The hearth itself is volumetric.
        let shape=eddies(q,a.y,a.z);
        q.x=(q.x+0.42*(shape-0.5))*(1.4+q.y*0.78);
        c=mix(vec3f(1,1,0.69),vec3f(1,0.21,0.016),smoothstep(0.18,0.94,a.y*0.74+length(q)*0.46));
    } else if a.x>=1.5 && a.x<2.5 {
        let cloud=eddies(q,a.y,a.z);
        c=mix(vec3f(0.23,0.24,0.27),vec3f(0.66,0.70,0.75),cloud)*daylight;
        k*=0.42*smoothstep(0.05,0.75,cloud);
    } else if a.x>=2.5 && a.x<3.5 {
        c=mix(vec3f(1,0.97,0.51),vec3f(1.0,0.26,0.02),a.y);
        k*=0.82+0.18*cos(a.z*31.0+a.y*25.0);
    } else if a.x>=5.5 && a.x<6.5 {
        let cloud=eddies(q,a.y,a.z);
        c=mix(vec3f(0.55,0.36,0.21),vec3f(0.97,0.80,0.55),cloud)*daylight;
        k*=smoothstep(0.04,0.77,cloud);
    } else if a.x>=6.5 && a.x<7.5 {
        c=mix(vec3f(0.74,0.48,0.18),vec3f(1.0,0.87,0.54),a.z)*daylight;
        k*=0.86+0.14*sin(a.y*19.0+a.z*9.0);
    } else {
        if a.x>4.5 && a.x<5.5 {c=vec3f(0.94,0.98,1);}
        c*=daylight;
    }
    let alpha=(1.0-smoothstep(0.04,1.0,dot(q,q)))*k*a.w;
    if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
    return vec4f(c,alpha);
}
