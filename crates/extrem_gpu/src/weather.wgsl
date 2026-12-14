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
    @location(2) world:vec3f,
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
    if attr.x>7.5 {
        // A connected sheet of 128 wedges. Wrap the last edge onto the first.
        let u=attr.z+(q.x+1.0)/256.0;
        let a=fract(u)*6.2831853;
        let age=attr.y;
        let strength=attr.w;
        let h=q.y*0.5+0.5;
        let arc=4.0*age*(1.0-age);
        let direction=vec2f(cos(a),sin(a));
        let rim=0.5+0.25*sin(8.0*a+1.6*sin(a*5.0)+age*4.0)+0.25*cos(15.0*a+age*7.0);
        let flare=sin(a*23.0+sin(5.0*a))*0.035+0.061*sin(a*8.0+age);
        let height=(0.22+0.79*strength)*arc*min(0.66,origin.w*1.63);
        let radius=origin.w*(1.02+0.94*age+h*(0.39*arc+flare));
        let wind=flow(origin.xyz)*h*age*age*0.058;
        let radial=direction*radius+wind;
        let lift=mix(-0.073,height*(0.39+0.84*rim+flare*0.56),h);
        let world=origin.xyz+vec3f(radial.x,lift,radial.y);
        return Sprite(frame.vp*vec4f(world,1),vec2f(u,h),attr,world);
    }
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
    return Sprite(frame.vp*vec4f(origin.xyz+offset*origin.w,1),q,attr,origin.xyz);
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
    if a.x>7.5 {
        if any(abs((p.world.xz-frame.pool.xy)*frame.pool.zw)>vec2f(0.5)){ discard; }
        let radial=vec2f(cos(q.x*6.2831853),sin(q.x*6.2831853));
        let grainy=billow(radial*19.0+vec2f(q.y*4.0-a.y*7.0));
        let holes=billow(radial*8.0+q.y*2.7-a.y*1.7);
        let tear=smoothstep(0.18,0.49,holes+0.34*(1.0-q.y)-0.23*a.y);
        let normal=normalize(vec3f(radial.x,0.28+0.33*grainy,radial.y));
        let eye=normalize(frame.eye.xyz-p.world);
        let rim=pow(1.0-abs(dot(normal,eye)),2.0);
        let glint=smoothstep(0.58,0.9,grainy+0.33*rim+0.16*q.y);
        let white=smoothstep(0.75,1.0,q.y)+0.78*glint;
        c=mix(vec3f(0.18,0.63,0.72),vec3f(0.98,1,1),min(1.0,white))*daylight;
        let alpha=tear*(0.21+0.57*min(1.0,white))*smoothstep(0.0,0.09,a.y)*(1.0-smoothstep(0.5,1.0,a.y));
        if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
        let fringe=1.0-smoothstep(0.63+0.31*grainy,1.0,q.y);
        return vec4f(c,alpha*k*fringe);
    } else if a.x>3.5 && a.x<4.5 {
        let r=dot(q,q);
        let spot=1.0-smoothstep(0.0,0.12,dot(q-vec2f(-0.21,0.32),q-vec2f(-0.21,0.32)));
        c=mix(vec3f(0.22,0.69,0.82),vec3f(1.0),clamp(spot+0.53*r+0.31,0.0,1.0))*daylight;
        k*=0.69+0.31*spot;
    } else if a.x>0.5 && a.x<1.5 {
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
