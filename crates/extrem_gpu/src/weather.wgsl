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
        // Position seeds the lobes. Keep the angular sampling periodic so
        // the endpoint of every wedge agrees with the next, including u=1.
        let seed=origin.xz*1.72;
        let lobe=billow(direction*2.7+seed+age*0.36)-0.5;
        let fold=billow(direction*8.6+seed.yx-age*0.68)-0.5;
        let finger=billow(direction*15.0-seed+age*0.44)-0.5;
        let height=(0.24+0.78*strength)*arc*min(0.66,origin.w*1.63);
        let flare=0.37+0.35*lobe-0.27*fold+0.08*finger;
        let radius=origin.w*(0.95+0.63*age+0.31*lobe+0.14*fold+h*arc*flare);
        let wind=flow(origin.xyz)*h*age*age*0.058;
        let radial=direction*radius+wind;
        let lift=mix(-0.119,height*max(0.27,0.91+1.02*lobe+0.74*fold+0.38*finger),h);
        let world=origin.xyz+vec3f(radial.x,lift,radial.y);
        return Sprite(frame.vp*vec4f(world,1),vec2f(u,h),attr,world);
    }
    let axes=transpose(frame.vp);
    let right=normalize(axes[0].xyz);
    let up=normalize(axes[1].xyz);
    var offset=right*q.x+up*q.y;
    if attr.x<0.5 {
        let drift=flow(origin.xyz)*-0.075;
        let exposure=.38+.39*fract(origin.w*137.);
        offset=right*q.x*.034+vec3f(drift.x,1,drift.y)*q.y*exposure;
    } else if attr.x<1.5 {
        offset=right*q.x+up*q.y*1.65;
    } else if attr.x>=2.5 && attr.x<3.5 {
        // Long, fine incandescent trails lean with the rising hot parcels.
        let drift=flow(origin.xyz);
        let lean=clamp(dot(drift,right.xz)*0.14,-1.2,1.2);
        offset=right*(q.x*0.52+q.y*lean)+up*q.y*(1.3+attr.z);
    } else if attr.x>3.5 && attr.x<4.5 {
        // Leave space for secondary beads around the ballistic centre.
        let lean=clamp(dot(flow(origin.xyz),right.xz)*0.043,-0.5,0.5);
        offset=right*(q.x*1.24+lean*q.y)+up*q.y*(1.9-0.67*attr.y);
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
        // The sheet thins with age. Stretch the turbulent field towards
        // the lip and form fluid filaments along the edges of the holes.
        let h=q.y;
        let age=a.y;
        let drift=vec2f(h*1.3-age*2.2,-h*1.1-age*0.9);
        let warp=billow(radial*6.1+drift);
        let coord=radial*16.0+drift*1.9+warp;
        let folds=billow(coord);
        let veins=billow(coord*2.37+h*3.1);
        // Keep the finest droplets attached as the sheet rises and falls.
        let mist=billow(radial*(39.0+53.0*h)+drift*2.7);
        // Irregular perforation and tiny beads remain fixed in sheet
        // coordinates when the aperture is sampled from multiple positions.
        let fibre=radial*129.0+vec2f(61.0*h,-87.0*h)+veins*2.7;
        let grain0=billow(fibre+age*2.0);
        let spraylet=billow(fibre*1.83-vec2f(5.3,1.4)*age);
        let membrane=0.16*(grain0-0.5)+0.30*warp+0.40*folds+0.30*veins+0.33*(1.0-h)-0.44*age;
        let breakup=smoothstep(0.24,0.70,h+0.18*age);
        let edge=membrane-0.23-0.6*smoothstep(0.51,1.0,h)+0.29*breakup*(mist-0.5);
        let filaments=smoothstep(-0.065,0.047,edge);
        let spray=breakup*smoothstep(0.70,0.94,mist+0.28*edge);
        let beads=smoothstep(0.82,0.98,spraylet)*breakup;
        let coverage=max(filaments,max(beads,0.55*spray));
        let rim=max(1.0-smoothstep(0.019,0.094,abs(edge)),spray);

        // Two-sided water film. Approximate a broken sky reflection and
        // a darker, transmitted underside without sampling the render target.
        let ripple=0.88*(folds-0.5)+0.7*(veins-0.5)+0.42*(mist-0.5)+0.41*(grain0-0.5);
        let axis=radial+vec2f(-radial.y,radial.x)*ripple;
        let normal=normalize(vec3f(axis.x,-0.30+1.3*ripple+0.35*(warp-0.5),axis.y));
        let ray=p.world-frame.eye.xyz;
        let eye=ray*inverseSqrt(max(0.00001,dot(ray,ray)));
        let reflected=reflect(eye,normal);
        let fresnel=pow(1.0-clamp(abs(dot(normal,eye)),0.0,1.0),3.0);
        let sky=smoothstep(-0.09,0.27,reflected.y);
        let glint=pow(clamp(dot(reflected,frame.light.xyz),0.0,1.0),32.0);
        let froth=smoothstep(0.29,0.62,0.53*mist+0.39*veins+0.25*folds-0.41*h)*frame.volume.z;
        let white=clamp(0.65*rim+0.9*beads+0.49*fresnel+0.40*froth+1.8*glint,0.0,1.0);
        let sheen=mix(vec3f(0.015,0.058,0.083),vec3f(0.55,0.68,0.72),sky);
        c=mix(sheen,vec3f(0.98,1,1),white)*daylight;
        let fade=smoothstep(0.0,0.07,age)*(1.0-smoothstep(0.50,1.0,age));
        let alpha=coverage*(0.27+0.62*white)*fade;
        if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
        return vec4f(c,alpha*k);
    } else if a.x>3.5 && a.x<4.5 {
        // A rounded bead and two smaller beads pulling apart. All three
        // ride the same simulated trajectory, with one contact on return.
        let span=0.56+0.23*a.y;
        let side=sin(a.z*37.0)*0.56;
        let body=dot(q,q)/(0.079+0.096*a.z);
        let tip=q-vec2f(side,span);
        let tail=q+vec2f(side*0.74,span*0.96);
        let r=min(body,min(dot(tip,tip)*36.0,dot(tail,tail)*84.0));
        let axes=transpose(frame.vp);
        let sun=vec2f(dot(normalize(axes[0].xyz),frame.light.xyz),
                      dot(normalize(axes[1].xyz),frame.light.xyz));
        let glare=q-sun*0.28;
        let spot=1.0-smoothstep(0.0,0.090,dot(glare,glare));
        let edge=smoothstep(0.26,0.79,r);
        let shine=select(0.97,max(spot,edge),body<=r);
        c=mix(vec3f(0.17,0.33,0.39),vec3f(1.0),shine)*daylight;
        k*=0.74+0.24*shine;
        if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
        return vec4f(c,k*a.w*(1.0-smoothstep(0.58,1.12,r)));
    } else if a.x>0.5 && a.x<1.5 {
        // Optional isolated flame sprites. The hearth itself is volumetric.
        let shape=eddies(q,a.y,a.z);
        q.x=(q.x+0.42*(shape-0.5))*(1.4+q.y*0.78);
        c=mix(vec3f(1,1,0.69),vec3f(1,0.21,0.016),smoothstep(0.18,0.94,a.y*0.74+length(q)*0.46));
    } else if a.x>=1.5 && a.x<2.5 {
        let cloud=eddies(q,a.y,a.z);
        c=mix(vec3f(0.23,0.24,0.27),vec3f(0.66,0.70,0.75),cloud)*daylight;
        if frame.optics.z>0. {c=vec3f(.86,.92,.99)*daylight;}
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
    if a.x<.5 {
        let sparkle=fract(sin(dot(p.attr.yz,vec2f(34.1,15.3)))*153.);
        k*=.34+.42*sparkle;
        c=mix(c,vec3f(1.,.83,.57),.22*sparkle);
    }
    let alpha=(1.0-smoothstep(0.04,1.0,dot(q,q)))*k*a.w;
    if frame.options.y>0.0 {c=pow(c,vec3f(2.2));}
    return vec4f(c,alpha);
}
