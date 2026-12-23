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
    let season=frame.season.x;
    var hue=select(vec3f(1),vec3f(0.91,1.17,0.87),season==0.0);
    hue=select(hue,vec3f(2.9,0.58,0.28),season==2.0);
    hue=select(hue,vec3f(0.74,0.59,0.95),season==3.0);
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
    if (frame.optics.y>0.0) & (day<1.0) {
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
    let d=frame.camera_position_specular.xz+5.0*uv-frame.vortex.xy;
    let r=length(d);
    let band=cos(4.0*atan2(d.y,d.x+0.00001)-r*0.87-t*2.7+thickness*3.0);
    let spiral=smoothstep(1.2,4.0,r)*(0.48+0.27*band+thickness*0.35);
    thickness=select(thickness,spiral,frame.vortex.z>0.0);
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
    // Front to back. Each range has a seamless profile in azimuth;
    // sample only exposed faces and stop at the first opaque layer.
    for(var i=0;i<select(0,3,dir.y<0.32);i++){
        let layer=f32(i);
        let depth=ridge_height(dir,layer)-dir.y;
        let alpha=smoothstep(-px*1.2,px*1.2,depth);
        if (alpha>0.) & (remaining>0.) {
            let u=ridge_uv(axis,layer);
            // Slant gullies in opposite directions on adjacent faces.
            let relief_uv=axis*(1.+0.68*dir.y)+east*((smooth_noise(u*1.4)-0.5)*(0.018+dir.y*1.1))+layer*17.;
            let span=vec2f(px*1.07);
            let fold=relief_flat(relief_uv,span,vec2f(21.3));
            let gully=relief_flat(relief_uv+0.019*fold.x,span,vec2f(71.));
            let crag=relief_flat(relief_uv+0.005*gully.x,span,vec2f(241.));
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
        }
    }
    if remaining>0. {sky+=remaining*atmosphere(dir,discs,sun,px);}
    let at=frame.camera_position_specular.xyz;
    let ground=at.xz-dir.xz*(at.y/min(-0.001,dir.y));
    var meadow=mix(vec3f(0.079,0.138,0.087),vec3f(0.29,0.36,0.18),smooth_noise(ground*0.53));
    meadow=select(meadow,mix(meadow*vegetation(),vec3f(0.86,0.9,1),frame.season.z)*daylight(),frame.solar.w>0.0);
    let grounded=mix(sky,meadow*(0.7+0.3*smooth_noise(ground*15.0)),smoothstep(0.0,0.14,-dir.y));
    return select(sky,grounded,dir.y<0.0);
}

// Sky seen along a direction. The dome of the main camera shows the physical
// sky and its clouds at full detail; every other ray reads the environment map.
fn sky_color(dir:vec3f,uv:vec2f,detailed:bool)->vec3f{
    var c:vec3f;
    if physical_sky_enabled() {
        c=physical_sky(dir,1./max(128.,frame.viewport.y));
        if !detailed {c=media_environment(dir,c);}
        else if media.ambient.w>0.0 {
            let cloud=media_cloud_view(uv,0u);
            c=c*cloud.a+cloud.rgb;
        }
    } else {
        c=landscape_color(dir,(frame.options.w==0.0) | (frame.optics.x>0.0));
    }
    return c;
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
    let bright=min(c,vec3f(256));
    let y=dot(bright,vec3f(0.2126,0.7152,0.0722));
    let toe=mix(0.20,0.043,min(daylight(),1.0));
    let input_gain=(3.25*y+toe)/(y*(3.25*y+0.71)+0.24);
    let channel_gain=(3.25*bright+toe)/(bright*(3.25*bright+0.71)+0.24);
    let peak=max(bright.r,max(bright.g,bright.b));
    let curved=bright*mix(vec3f(input_gain),channel_gain,smoothstep(0.07,0.57,peak));
    c=select(c,curved,(frame.options.z>0.0) & (frame.options.w==0.0));
    c=min(c,vec3f(1));
    return vec4f(select(c,pow(c,vec3f(1.0/2.2)),frame.options.y==0.0),1);
}
