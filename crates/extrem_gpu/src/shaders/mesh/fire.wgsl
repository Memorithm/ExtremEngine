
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
    let outside=(abs(p.y-frame.event.x)>.025) | any(grid<vec2f(0.)) | any(grid>vec2f(31.));
    let i=vec2i(floor(grid));
    let f=fract(grid);
    let a=mix(potential_cell(i),potential_cell(i+vec2i(1,0)),f.x);
    let b=mix(potential_cell(i+vec2i(0,1)),potential_cell(i+vec2i(1)),f.x);
    let v=mix(a,b,f.y);
    let contour=1.-smoothstep(.015,.095,abs(fract(v*10.)-.5));
    let tint=mix(vec3f(.014,.24,1.4),vec3f(.02,1.2,.89),smoothstep(.035,.42,v));
    let core=mix(tint,vec3f(2.1,.64,.04),smoothstep(.41,.84,v));
    return select(core*smoothstep(.005,.098,v)*(.15+.72*v+.53*contour),vec3f(0),outside);
}
// The actual channel is rendered in a separate depth-tested ribbon pass.
// Keep the irradiance on surfaces and the channel geometry independent.
fn discharge(p:vec3f,bg:vec4f)->vec4f{
    let power=frame.strike.w;
    var c=select(bg.rgb,bg.rgb+wet_display(p),frame.event.y<8.);
    let idle=output_rgb(c);
    let d=p-frame.strike.xyz;
    let r2=dot(d,d);
    let tint=vec3f(.55,.69,1.);
    let ray=safe_unit(p-frame.camera_position_specular.xyz);
    let axis=safe_unit(frame.strike.xyz+vec3f(0,3.,0)-frame.camera_position_specular.xyz);
    let halo=pow(max(0.,dot(ray,axis)),39.);
    let leaf=burning_tree() & (p.y>frame.event.x+.18);
    let proximity=select(.3,.034,leaf);
    let local=(1.38*bg.rgb+proximity)/(.52+r2);
    let v=safe_unit(frame.camera_position_specular.xyz-frame.strike.xyz);
    let x=dot(d.xz,vec2f(-v.z,v.x));
    let z=dot(d.xz,v.xz);
    let film=smooth_noise(vec2f(18.*x,79.*z));
    let width=.026+.062*max(0.,z);
    let track=exp(-abs(x+.16*(film-.5))/width)*smoothstep(-.05,.17,z)*exp(-.49*max(z,0.));
    let traced=c+power*frame.weather.y*tint*track*smoothstep(.22,.91,film)*1.48;
    c=select(c,traced,(abs(p.y-frame.event.x)<.018) & !burning_tree());
    c+=power*tint*(bg.rgb*.63+.002+.017*max(0.,ray.y)+local+.035*halo);
    return select(output_rgb(c),idle,power<=0.);
}

fn flame_volume(point:vec3f,background:vec4f)->vec4f{
    let heat=frame.flame.w;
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
    let steps=clamp(ceil((far-near)*118./breadth),4.,144.);
    let ds=(far-near)/steps;
    let shift=.5;
    let unlit=(heat<.018) | (frame.options.z==0.) | (far<=near);
    var trans=1.;
    var light=vec3f(0);
    for(var i=0u;i<select(u32(steps),0u,unlit);i++){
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
    return select(output_rgb(background.rgb*trans+light),background,unlit);
}

// Seen from under the surface, the water itself hides everything else.
fn murky_water(point:vec3f,base:vec3f)->vec4f{
    let d=distance(point,frame.camera_position_specular.xyz);
    let murk=frame.volume.y;
    let extinction=vec3f(0.73,0.22,0.135)+murk*vec3f(0.9,0.71,0.68);
    let trans=exp(-d*extinction);
    let t=frame.weather.x;
    let q=(point.xz+point.y*vec2f(0.73,0.45))*10.0;
    let filaments=sin(q.x+t)+cos(q.y-t*1.25)+0.4*sin(dot(q,vec2f(0.51,0.87))+t*1.1);
    let bands=exp(-5.0*abs(filaments))*max(0.0,frame.light_direction_intensity.w*0.17);
    let scatter=mix(vec3f(0.016,0.23,0.27),vec3f(0.08,0.19,0.12),murk);
    return output_rgb(base*trans*(0.79+bands)+scatter*daylight()*(vec3f(1)-trans));
}

// Composite just the portion of the optical field in front of this fragment.
// The two channels are reconstructed from the same moving gas parcels.
fn smoke_layer(point:vec3f,surface:vec4f)->vec4f{
    if (frame.landscape.w==2.0) & (frame.options.w==0.0) {return murky_water(point,surface.rgb);}
    let background=flame_volume(point,surface);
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
    let clear_air=(frame.volume.x==0.0) | (end<=start);
    let steps=clamp(ceil((end-start)*16.0),2.0,104.0);
    let ds=(end-start)/steps;
    var trans=1.0;
    var light=vec3f(0);
    let sun=normalize(frame.light_direction_intensity.xyz);
    for(var i=0u;i<select(u32(steps),0u,clear_air);i++){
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
    return select(output_rgb(background.rgb*trans+light),background,trans==1.0);
}

// Single scattering. Evaluate shadow visibility along the ray in linear light.
fn through_gas(point:vec3f,background:vec4f)->vec4f{
    if (frame.event.z>0.) & (frame.event.w>0.) {return thermal_pass(point,background);}
    let bg=discharge(point,smoke_layer(point,background));
    let still=(frame.solar.w==0.0) | (frame.options.w!=0.0) | (frame.landscape.w==2.0) | ((frame.air.x==0.0) & (frame.vortex.z==0.0));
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
    for(var i=0;i<select(steps,0,still);i++){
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
    return select(output_rgb(color+trans*bg.rgb),bg,still);
}
