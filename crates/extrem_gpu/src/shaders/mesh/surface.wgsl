// A point belongs to a mark only at the receiver elevation. Scorch marks
// can extend down to the adjacent floor. Disturb both colour and microsurface.
struct Weathering{
    tint:vec3f,
    slope:vec2f,
    rough:f32,
}
fn weathering(p:vec3f,n:vec3f,roughness:f32,tint:vec3f,mode:f32)->Weathering{
    var out=Weathering(tint,vec2f(0),roughness);
    let flat_ground=n.y>=0.44;
    for(var i=0u;i<select(0u,frame.history.x,flat_ground);i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let kind=m.response.y;
        let soot=kind==3.0;
        let q=delta.xz/m.origin.w;
        let d2=dot(q,q);
        if (kind>=6.) | (abs(delta.y)>select(0.018,0.42,soot)) | (soot & (delta.y>0.105)) | (d2>=1.0) {continue;}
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
    for(var i=frame.history.x;i<frame.history.x+select(0u,frame.history.y,flat_ground);i++){
        let m=frame.marks[i];
        let delta=p-m.origin.xyz;
        let size=vec2f(m.origin.w,m.response.x);
        let tag=floor(m.response.w*0.5);
        let opacity=m.response.w-2.0*tag;
        let shadow=tag==0.0;
        let edge=max(abs(delta.xz)-size,vec2f(0));
        let dist=dot(edge,edge)+delta.y*delta.y;
        let falloff=0.1+min(0.27,size.x+size.y)*0.43;
        let dimmed=1.0-opacity*(1.0-smoothstep(0.0,falloff*falloff*2.7,dist));
        out.tint*=select(1.0,dimmed,shadow & (delta.y<=0.004) & (delta.y>=-0.75));
        if shadow | (abs(delta.y)>0.018) | (dot(delta.xz,delta.xz)>dot(size,size)) {continue;}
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
        out.rough=select(out.rough,mix(out.rough,0.12,imprint),tag==2.0);
    }
    return out;
}

// What the material stage of a surface or of a leaf hands to the lighting.
struct SurfacePoint {
    n:vec3f,
    base:vec3f,
    rough:f32,
    metal:f32,
    wet:f32,
    film:f32,
    // Leaves and trunks only.
    green:f32,
    marbling:f32,
    ember:vec3f,
}
fn surface_point(input:VertexOutput,span:vec3f)->SurfacePoint{
    var n=safe_unit(input.world_normal);
    let p=input.local*input.surface.x;
    let mode=input.surface.w;
    let w=abs(input.local_normal);
    var uv=p.xy;
    var footprint=span.xy;
    var tangent=input.basis_x;
    var bitangent=input.basis_y;
    let upward=w.y>=max(w.x,w.z);
    let plank=upward & (mode==1.0);
    let sideways=!upward & (w.x>w.z);
    uv=select(select(select(p.xy,p.zy,sideways),p.xz,upward),p.zx,plank);
    footprint=select(select(select(span.xy,span.zy,sideways),span.xz,upward),span.zx,plank);
    tangent=select(input.basis_x,input.basis_z,plank | sideways);
    bitangent=select(select(input.basis_y,input.basis_z,upward),input.basis_x,plank);
    let foliage=mode==8.0;
    var base:vec3f;
    var rough=0.8;
    var metal=0.0;
    var green=0.0;
    var marbling=0.0;
    var ember=vec3f(0);
    var pores=0.0;
    var relief_color=vec3f(1.0);
    var wet=0.0;
    var film=0.0;
    if foliage {
        // Tree colours identify thin, two-sided blades. Restrict the bark
        // response to brown wood, leaving dry litter and grass stems alone.
        green=smoothstep(0.0,0.042,input.color.g-input.color.r);
        let bark=smoothstep(0.76,0.81,input.color.g/max(0.0001,input.color.r))*(1.0-green);
        var albedo=input.color.rgb;
        if bark>0.0 {
            // Object-space fluting moves with the wood. Each of the two
            // projections fades independently as its ridges go sub-pixel.
            let warp=0.052*(smooth_noise(p.xy*3.1+p.zy*1.6)-0.5);
            let xy=relief_flat(p.xy+vec2f(warp,0),span.xy,vec2f(39,7));
            let zy=relief_flat(p.zy+vec2f(-warp,9.3),span.zy,vec2f(53,9));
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
        if frame.solar.w>0.0 {
            // Silvery olive leaves retain some of their green in dry soil.
            let season=mix(vegetation(),vec3f(1),0.38*(1.0-frame.season.w));
            albedo=mix(albedo*mix(vec3f(1),season,green),vec3f(0.85,0.9,1),frame.season.z*max(0.0,n.y));
        }
        marbling=smooth_noise(p.xz*15.+p.y*7.);
        let silver=mix(vec3f(.62,.78,.59),vec3f(1.07,1.11,1.01),marbling);
        albedo*=mix(vec3f(1.),silver,green);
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
        ember=vec3f(1.49,.082,.003)*residual*damage*(1.36-.9*pores)*(1.-smoothstep(.21,.32,fissure))*
            smoothstep(.5,.8,flake+.21*residual)*(.68+.32*sin(frame.weather.x*5.6+fissure*29.));
        base=albedo;
    } else {
        let finish=pattern(uv,footprint,mode,input.surface.z,input.color.rgb);
        var micro=clamp(input.surface.y+finish.rough_delta,0.08,1.0);
        var slope=finish.slope;
        metal=input.surface.z;
        if mode>=9.0 && mode<=16.0 {
            let art=atlas_uv(uv,mode,surface_atlas.legacy.zw,textureDimensions(detail_map));
            let detail=textureSampleLevel(detail_map,albedo_sampler,art,0.0);
            slope=clamp((detail.rg*255.0-128.0)/127.0,vec2f(-1),vec2f(1));
            micro=clamp(input.surface.y*detail.b,0.08,1.0);
            metal*=detail.a;
        } else if mode==5.0 && frame.landscape.z>0.0{
            let art=atlas_uv(uv,mode,surface_atlas.legacy.zw,textureDimensions(detail_map));
            let detail=textureSampleLevel(detail_map,albedo_sampler,art,0.0).rgb;
            slope=clamp((detail.rg*255.0-128.0)/127.0,vec2f(-1),vec2f(1));
            micro=clamp(micro*detail.b,0.08,1.0);
        }
        let u=safe_unit(tangent-n*dot(n,tangent));
        let b=safe_unit(bitangent-n*dot(n,bitangent)-u*dot(u,bitangent));
        let bent=safe_unit(n*sqrt(max(0.001,1.0-dot(slope,slope)))+u*slope.x+b*slope.y);
        n=select(n,bent,dot(slope,slope)>0.0);
        let exposed=((frame.solar.w==0.0) | (frame.viewport.w>0.0)) & (frame.options.z>0.0)
            & (frame.options.w>=0.0) & (n.y>0.1);
        let rain=rain_at(input.world_position,exposed);
        wet=rain.x*smoothstep(0.1,0.96,n.y)*(1.0-frame.season.z);
        let at=input.world_position.xz;
        let streak=0.62*smooth_noise(at*vec2f(2.2,0.87))+0.25*smooth_noise(at*5.2)+0.13*smooth_noise(at*17.0);
        film=select(0.0,wet*smoothstep(0.38,0.69,streak+wet*0.13),wet>0.0);
        n=safe_unit(n+vec3f(rain.y,0,rain.z)*film);
        base=input.color.rgb*finish.tint;
        base*=select(vec3f(1),mix(vec3f(1),vec3f(0.73,0.66,0.58),wet),(mode==1.0) | (mode==3.0));
        let cell=vec2i(floor((input.world_position.xz-frame.film_grid.xy)*frame.film_grid.z));
        let height=dot(rain_texel(clamp(cell,vec2i(0),RAIN_FILM_SIZE-1)).rg,vec2f(256,1))*(255.0/128.0);
        let snowed=(frame.season.z>0.0) & (n.y>0.23) & (frame.film_grid.w>0.0) & all(cell>=vec2i(0))
            & all(cell<RAIN_FILM_SIZE) & (input.world_position.y>=height-0.012);
        base=select(base,mix(base,vec3f(0.86,0.92,1),frame.season.z*smoothstep(0.23,0.89,n.y)),snowed);
        if frame.history.x+frame.history.y>0u {
            let worn=weathering(input.world_position,n,micro,base,mode);
            base=worn.tint;
            micro=worn.rough;
            n=safe_unit(n+vec3f(worn.slope.x,0,worn.slope.y));
        }
        rough=mix(micro,max(0.085,micro*0.24),wet);
    }
    return SurfacePoint(n,base,rough,metal,wet,film,green,marbling,ember);
}

// Reuse the pool reflection only on coplanar paving in the main view.
fn surface_mirrors_pool(input:VertexOutput)->bool{
    return (frame.options.w==0.0) & (frame.viewport.z>0.0) & (abs(input.world_position.y-frame.weather.w)<0.004);
}
// Wet, metal and glossy responses share one lookup of the reflected sky.
fn surface_mirrors_sky(input:VertexOutput,s:SurfacePoint)->bool{
    let polished=!ibl_enabled() & ((s.metal>0.54) | ((s.rough<0.25) & (input.surface.w==0.0)));
    return (frame.options.z>0.0) & (polished | ((s.wet>0.001) & !surface_mirrors_pool(input)));
}

// Everything that reaches a shaded point, before its material responds.
struct SceneLight {
    sun:f32,            // sunlight left by shadows and media
    open:f32,           // ambient visibility
    bounced:vec3f,      // sunlight re-emitted by the sun map
    local:vec3f,        // radiance reflected from the local lights
    flame:vec3f,
    grid:GiLight,
    environment:EnvironmentLight,
}

fn leaf_color(s:SurfacePoint,v:vec3f,light:SceneLight)->vec3f{
    let n=s.n;
    let green=s.green;
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let ndl=dot(n,l);
    let transmission=pow(max(0.0,dot(-l,v)),3.0)*green;
    let diffuse=mix(max(0.0,ndl),abs(ndl)*0.63+0.14,green);
    let sun=frame.light_color_ambient.rgb*frame.light_direction_intensity.w*light.sun;
    let sky_fill=frame.light_color_ambient.w*vec3f(0.7,0.84,0.99)*(0.82+0.18*n.y);
    let grid_fill=mix(sky_fill,light.grid.toward,light.grid.weight);
    let fill=select(sky_fill,grid_fill,gi_enabled())*light.open;
    let sun_map=.84*light.bounced;
    let bounce=select(sun_map,sun_map*(1.0-light.grid.weight),gi_enabled());
    let sheen=green*max(ndl,0.0)*pow(max(0.0,dot(n,safe_unit(l+v))),23.0);
    let light_leaf=bounce+fill*(.81+.45*s.marbling)+sun*(diffuse*0.36+transmission*vec3f(0.32,0.41,0.19));
    return s.base*(light_leaf+light.flame)+sun*sheen*.096+s.ember+light.local;
}

fn surface_color(input:VertexOutput,s:SurfacePoint,v:vec3f,light:SceneLight,sky_seen:vec3f)->vec3f{
    let n=s.n;
    let base=s.base;
    let rough=s.rough;
    let metal=s.metal;
    let wet=s.wet;
    let film=s.film;
    let mode=input.surface.w;
    let l=safe_unit(frame.light_direction_intensity.xyz);
    let nl=clamp(dot(n,l),0.0,1.0);
    let h = safe_unit(l+v);
    let nv = clamp(dot(n,v),0.0001,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(v,h),0.0,1.0);
    let f0 = mix(vec3f(0.04),base,metal);
    let fresnel = f0 + (vec3f(1.0)-f0)*pow(1.0-vh,5.0);
    let a2 = rough*rough*rough*rough;
    let d = nh*nh*(a2-1.0)+1.0;
    let distribution = a2 / (3.14159265*d*d);
    let k = (rough+1.0)*(rough+1.0)/8.0;
    let smith = 0.25/((nv*(1.0-k)+k)*(nl*(1.0-k)+k));
    let diffuse = (vec3f(1.0)-fresnel)*(1.0-metal)*base/3.14159265;
    let direct = (diffuse + distribution*smith*fresnel)*frame.light_color_ambient.rgb
        * (nl * frame.light_direction_intensity.w * light.sun);
    var sky = mix(vec3f(0.52,0.48,0.45),vec3f(0.88,0.95,1.0),0.5+0.5*n.y);
    // Cool skylight on tilted planes, earth bounce on their undersides.
    let upper=vec3f(0.66,0.81,1.02);
    let lower=vec3f(0.49,0.35,0.23);
    let ambient_tint=mix(lower,upper,0.5+0.5*n.y);
    let overcast=clamp(frame.weather.y,0.0,1.0);
    sky=select(sky,mix(ambient_tint,sky,0.58*overcast+0.25*frame.season.z),frame.options.z>0.0);
    let diffuse_open=diffuse_occlusion(light.open,base);
    let specular_open=specular_occlusion(light.open,nv,rough);
    var ambient = (base*(1.0-metal)*diffuse_open+f0*(1.05-0.45*rough)*specular_open)*sky*frame.light_color_ambient.w;
    let environment=ibl_enabled();
    let roughness=clamp(rough,IBL_MIN_ROUGHNESS,1.0);
    // Image-based split-sum response replaces the authored sky tint.
    let imaged=ibl_response(n,v,base,metal,roughness,light.environment.toward*diffuse_open,
        light.environment.specular*specular_open);
    ambient=select(ambient,imaged.radiance,environment);
    // The probe grid already holds the light bounced by the sun map.
    let reflected=gi_mirrored(light.grid.reflected,light.environment.reflected,
        light.environment.specular,roughness);
    let probed=ibl_response(n,v,base,metal,roughness,light.grid.toward*diffuse_open,reflected*specular_open);
    let gridded=gi_enabled();
    ambient=select(ambient,mix(ambient,probed.radiance,light.grid.weight),gridded);
    let bounced=diffuse*light.bounced;
    let indirect=select(bounced,bounced*(1.0-light.grid.weight),gridded);
    // Both responses share their specular weight.
    let mirrored_light=select(vec4f(0.0),vec4f(imaged.specular,1.0),environment);
    mirror_surface=select(vec4f(0.0),vec4f(n,rough),environment);
    mirror_weight=select(vec4f(0.0),vec4f(imaged.specular_weight,1.0),environment);
    mirror_environment=select(mirrored_light,mix(mirrored_light,vec4f(probed.specular,1.0),light.grid.weight),gridded);
    var rgb=direct+ambient+indirect+light.local;
    if frame.options.z>0.0 {
        let ray=reflect(-v,n);
        let mirrored=surface_mirrors_pool(input);
        let damp=wet>0.001;
        let sheen=select(sky_seen,mirror_color(input.clip_position.xy,n.xz*0.73),mirrored);
        let veil=film*(0.12+0.78*pow(1.0-nv,2.4));
        rgb=select(rgb,mix(rgb*(1.0-0.34*wet),sheen,veil),damp);
        mirror_weight*=vec4f(vec3f(select(1.0,(1.0-0.34*wet)*(1.0-veil),damp)),1.0);
        // Otherwise specular reflections already come from the environment.
        let polished=mix(rgb,sky_seen,(0.32+0.38*pow(1.0-nv,3.0))*(1.0-rough));
        rgb=select(rgb,polished,!environment & (metal<=0.54) & (rough<0.25) & (input.surface.w==0.0));
        if !environment & (metal>0.54) {
            let horizon=smoothstep(-0.19,0.11,ray.y);
            let broad=mix(vec3f(0.084,0.053,0.039),vec3f(0.45,0.61,0.77),horizon)*daylight();
            let shine=mix(sky_seen,broad,smoothstep(0.12,0.54,rough));
            let edge=pow(1.0-nv,3.8);
            let patina=smooth_noise(input.world_position.xy*vec2f(22.,31.)+input.world_position.zy*13.);
            let brushed=smooth_noise(input.world_position.xy*vec2f(12.,613.)+input.world_position.zy*14.);
            rgb=(rgb*.69+shine*mix(base,vec3f(1),edge)*(.98-.63*rough))*(.64+.39*patina+.27*brushed);
        }
        rgb+=light.flame*(0.105+base);
        let pit=input.world_position-frame.flame.xyz;
        if !burning_tree() && frame.optics.w>0. && abs(pit.x)<.51 && abs(pit.z)<.50 && abs(pit.y)<.36 && mode!=1. {
            let iron=input.world_position;
            let pits=smooth_noise(iron.xy*201.+iron.zy*145.);
            let oxide=smooth_noise(iron.xz*32.+iron.y*14.+pits*.48);
            let soot=smoothstep(.18,.84,oxide);
            let tarnish=mix(vec3f(.7,.74,.82),vec3f(.91,.55,.31),soot);
            rgb=rgb*(.45+.73*pits)*tarnish;
            mirror_weight*=vec4f((.45+.73*pits)*tarnish,1.0);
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
            mirror_weight*=vec4f(vec3f(1.-coal*(.96-.19*ash)),1.0);
            rgb+=vec3f(2.42,.19,.003)*coal*coal*(.022+line*grain*grain)*flicker;
        }
    }
    return rgb;
}
