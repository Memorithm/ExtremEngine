
// Pool reflection of the current pixel, valid while viewport.z is not zero.
fn mirror_color(pixel:vec2f,distortion:vec2f)->vec3f{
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

// Shape of the water surface at a point, ahead of the shared lighting stage.
struct PoolPoint {
    n:vec3f,
    ray:vec3f,      // reflected, or refracted into the air from below
    ripple:vec2f,
    grad:vec2f,
    wave:vec2f,
    foam:f32,
    pixel:f32,      // footprint in metres
    frozen:f32,
    ice:vec4f,      // age, ribs, seam, seed
    peaks:vec4f,    // boiling domes
}
fn pool_submerged()->bool{return frame.landscape.w==2.0;}
// Below the critical angle no sky reaches the eye from under water.
fn pool_dark(s:PoolPoint)->bool{return pool_submerged() & (dot(s.ray,s.ray)<0.001);}
fn pool_mirrors_sky(s:PoolPoint)->bool{
    return (pool_submerged() | (frame.viewport.z==0.0)) & !pool_dark(s);
}

fn pool_point(input:VertexOutput,v:vec3f)->PoolPoint{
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
    let slope=vec2f(smooth_noise(p.xz*36.),smooth_noise(p.zx*31.))-.5;
    ripple=select(ripple,ripple+frozen*(slope*.021+vec2f(ice.w-.5,ice.y-.3)*.016),frozen>0.);
    var peaks=vec4f(0.);
    if phase>0. {
        // Two scales of domes.
        for(var i=0u;i<2u;i++){
            let fine=i==1u;
            let domes=boil(p.xz*select(8.,18.7,fine)+select(0.,3.,fine),t*select(1.,1.33,fine),phase);
            peaks=select(domes,peaks+domes*.72,fine);
        }
        ripple+=peaks.xy+phase*(tiny*.18+wave*.045);
    }
    let n=normalize(vec3f(-ripple.x,1.0,-ripple.y));
    // From below, approximate the sky window and the dark region at grazing angles.
    let ray=select(reflect(-v,n),refract(-v,-n,1.333),pool_submerged());
    return PoolPoint(n,ray,ripple,grad,wave,state.a,pixel,frozen,ice,peaks);
}

fn pool_color(input:VertexOutput,s:PoolPoint,v:vec3f,shade:f32,sky:vec3f)->vec3f{
    let p=input.world_position;
    let n=s.n;
    let r=s.ray;
    let frozen=s.frozen;
    if pool_submerged() {
        let window=sky*0.84+vec3f(0.02,0.12,0.13)*daylight();
        return select(window,vec3f(0.024,0.24,0.31)*daylight(),pool_dark(s));
    }
    let reflected_light=select(mirror_color(input.clip_position.xy,s.ripple),sky,frame.viewport.z==0.0);
    let l=normalize(frame.light_direction_intensity.xyz);
    let fresnel=0.072+0.89*pow(1.0-clamp(dot(v,n),0.0,1.0),3.6);
    var pool=mix(vec3f(0.008,0.091,0.133),input.color.rgb,0.32)*(0.55+0.3*shade);
    if frame.volume.w>0.0{
        let dir=refract(-v,n,0.751);
        pool=underwater(p,dir,input.color.rgb,shade);
    }
    var specular=vec3f(pow(max(0.0,dot(r,l)),320.0)*shade*frame.light_direction_intensity.w);
    if frame.solar.w>0.0 {
        specular=celestial_trail(p,n,v,shade)*(1.-frozen)+specular*frozen;
    }
    var foam=0.0;
    if frame.volume.z>0.0 {
        let bubbles=0.46*smooth_noise(p.xz*86.0+s.wave*0.64)+0.54*smooth_noise(p.xz*14.0+s.grad*1.4);
        foam=smoothstep(0.035,0.69,s.foam*(0.14+1.4*bubbles))*(0.33+0.67*smoothstep(0.24,0.67,bubbles));
    }
    let fire=fire_light(p,n)*(0.13+2.6*pow(max(0.0,dot(r,safe_unit(frame.flame.xyz+vec3f(0,0.55,0)-p))),64.0));
    let clear=mix(pool*daylight(),reflected_light,fresnel)+specular+fire;
    var result=mix(clear,vec3f(0.86,0.97,1)*(0.58+0.39*shade)*daylight(),foam*0.95);
    if frozen>0. {
        let age=smoothstep(.0,.21,s.ice.x);
        let under=p.xz-v.xz*.012;
        let cloud=smooth_noise(p.xz*15.)*.55+smooth_noise(p.xz*64.)*.3+smooth_noise(p.xz*317.)*.15;
        let air=air_pockets(under*48.,s.pixel*48.)+.56*air_pockets(under*113.,s.pixel*113.);
        let ridge=(1.-smoothstep(.0,.005,s.ice.x))*.25;
        let vein=(.31*s.ice.y+.26*s.ice.z)*(.20+cloud)*(.98-.54*age)+ridge;
        let light=daylight()*(.52+.48*shade);
        let haze=age*(.08+.64*cloud*cloud);
        let glass=mix(pool*vec3f(.49,.72,.90)*daylight(),reflected_light,.15+.72*fresnel);
        let slab=mix(glass,vec3f(.39,.65,.78)*light,haze)+specular*.36;
        let inclusion=(.03+.48*age)*air*(.08+cloud);
        result=mix(result,slab+vec3f(.77,.94,1.)*light*(vein+inclusion),frozen);
    }
    let boiling=result*(1.-.4*min(1.,s.peaks.z))+s.peaks.w*vec3f(.83,.94,1.);
    return select(result,boiling,frame.optics.z>0.);
}

// Fetch depth only for the upper receiver of each column. Never blend
// heights across a roof edge. The two remaining components are slopes of
// small travelling rings generated by impacts recorded on the CPU.
fn rain_at(world:vec3f,exposed:bool)->vec3f {
    let grid=(world.xz-frame.film_grid.xy)*frame.film_grid.z;
    let size=RAIN_FILM_SIZE;
    let cell=vec2i(floor(grid));
    let here=rain_texel(clamp(cell,vec2i(0),size-1));
    let height=dot(here.rg,vec2f(256,1))*(255.0/128.0);
    // Off the grid, or above its receiver, only the weather is known.
    let unknown=(frame.film_grid.w==0.0) | any(cell<vec2i(0)) | any(cell>=size) | (world.y>height+0.012);
    let covered=!unknown & (world.y<height-0.012);
    let rings=exposed & !unknown & !covered & (here.b>0.08) & (frame.film_grid.z>=4.0);
    var wave=vec2f(0);
    for(var i=0;i<select(0,9,rings);i++){
        let q=cell+vec2i(i%3,i/3)-1;
        let neighbour=rain_texel(clamp(q,vec2i(0),size-1));
        let delta=grid-(vec2f(q)+0.5);
        let r=max(0.001,length(delta));
        let band=(r-(1.0-neighbour.a)*1.12)*7.0;
        let ring=delta/r*(band*exp(-band*band)*neighbour.a);
        let still=any(q<vec2i(0)) | any(q>=size) | (neighbour.a==0.0) | any(here.rg!=neighbour.rg);
        wave+=select(ring,vec2f(0),still);
    }
    let film=select(vec3f(1.0-exp(-3.2*here.b),wave*0.31),vec3f(frame.viewport.w,0,0),unknown);
    return select(film,vec3f(0),covered | !exposed);
}

