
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
    let weight=relief_weight(footprint,rate);
    if weight==0.0 {return vec3f(0);}
    return relief_octave(uv*rate)*weight;
}
// The same without a branch. A material sums many octaves, and each branch
// makes some drivers keep every other octave alive across it.
fn relief_flat(uv:vec2f,footprint:vec2f,rate:vec2f)->vec3f{
    return relief_octave(uv*rate)*relief_weight(footprint,rate);
}
fn relief_weight(footprint:vec2f,rate:vec2f)->f32{
    let span=footprint*rate;
    return 1.0-smoothstep(0.33,1.0,max(span.x,span.y));
}
fn relief_octave(p:vec2f)->vec3f{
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
    return vec3f(mix(lo,hi,t.y)-0.5,grad);
}

// A second sampling basis breaks up the square lattice. Project both the
// footprint and the slope back along the same axes as the rotated stone.
fn oblique(uv:vec2f,footprint:vec2f,rate:vec2f)->vec3f{
    let turn=mat2x2f(vec2f(0.8,0.6),vec2f(-0.6,0.8));
    let span=footprint*0.8+footprint.yx*0.6;
    let r=relief_flat(turn*uv,span,rate);
    return vec3f(r.x,transpose(turn)*r.yz);
}

// Coordinates and knot seeds are object-local. The same fibres and pores
// influence colour, micro-normal and roughness, including in the mirror.
fn pattern(uv:vec2f,footprint:vec2f,mode:f32,metal:f32,color:vec3f)->FinishSample{
    var out=FinishSample(vec3f(1),vec2f(0),0.0);
    if (mode==0.0) & (metal>=0.55) {
        // Brushing changes slope much more across the machining direction
        // than along it. A slower patchy oxide layer scatters the highlights.
        let polish=oblique(uv,footprint,vec2f(9,8));
        let patina=relief_flat(uv,footprint,vec2f(22,15));
        let brush=relief_flat(uv,footprint,vec2f(76,3));
        let fine=relief_flat(uv,footprint,vec2f(291,12));
        let oxide=smoothstep(0.045,0.56,polish.x+patina.x*0.67+brush.x*0.21);
        let line=brush.x*0.24+fine.x*0.23;
        let scratch=smoothstep(0.22,0.42,brush.x+fine.x*0.43);
        let sheen=1.0+line+polish.x*0.14-0.21*scratch;
        let slope=vec2f(0.048*brush.y+0.026*fine.y,0.005*brush.z)-patina.yz*0.009;
        out=FinishSample(vec3f(sheen)-vec3f(0.07,0.16,0.23)*oxide,slope,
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
        let bend=relief_flat(local,footprint,vec2f(4.4,1.3));
        let curl=delta.x*live*(1.0-smoothstep(0.05,0.29,radius));
        let warp=0.050*bend.x+0.007*sin(3.1*uv.y+seed*6.0)+0.183*curl;
        let fibre_uv=local+vec2f(warp,0);
        let fibre_span=vec2f(footprint.x+footprint.y*0.07,footprint.y);
        let cut=fract(q)*0.25-0.13+warp+0.19*(course-0.5);
        let cross_section=length(vec2f(cut,0.031+0.052*seed));
        let split=relief(fibre_uv,fibre_span,vec2f(42,3.8));
        let fibres=relief_flat(fibre_uv,fibre_span,vec2f(105,16));
        let pores=relief_flat(fibre_uv,fibre_span,vec2f(236,44));
        let phase=cross_section*256.0+1.35*split.x+seed*22.0;
        let weight=1.0-smoothstep(0.004,0.015,fibre_span.x);
        let late=smoothstep(-0.46,0.94,sin(phase));
        let rings=(late-0.44)*weight;
        let wear=relief_flat(local,footprint,vec2f(26,9.3));
        let pits=relief_flat(local,footprint,vec2f(72,116));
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
        out=FinishSample(tint*grain_color,slope*.76+(norm.xy*2.-1.)*vec2f(.86,-.86),
            rough*.65+.61*(scan.a-.57));
    }
    if mode==2.0 {
        // Each sawn slab exposes a different part of a layered mineral bed.
        let slab=noise2(floor(uv));
        let local=uv+vec2f(slab*28.7,slab*59.1);
        let clouds=relief_flat(local,footprint,vec2f(2.4,6.1));
        let stratum=oblique(local+0.042*clouds.yz,footprint,vec2f(6,21));
        let warp=local+0.008*stratum.yz;
        let sand=relief_flat(warp,footprint,vec2f(24,56));
        let grit=oblique(warp+0.004*sand.yz,footprint,vec2f(82,104));
        let dust=relief_flat(local,footprint,vec2f(183));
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
        out=FinishSample(mix(hue*max(0.07,value),vec3f(0.22+0.16*sand.x),joint),slope,
                            0.13*clouds.x+0.12*grit.x+0.12*pores+0.13*joint-0.1*vein);
    }
    if mode==3.0 {
        let bed=relief_flat(uv,footprint,vec2f(1.6));
        let grains=oblique(uv,footprint,vec2f(17,21));
        let rubble=relief_flat(uv,footprint,vec2f(49,31));
        let grit=oblique(uv+grains.yz*0.004,footprint,vec2f(64,78));
        let quartz=relief_flat(uv+vec2f(grains.x,rubble.x)*0.004,footprint,vec2f(164,147));
        // Grass and earth share the legacy Stone slot. Keep green tints
        // free of the wind-shaped sand profile.
        let mineral=1.0-smoothstep(0.01,0.10,color.g-color.r);
        let dry=select(0.42,1.0-frame.season.y,frame.solar.w>0.0)*mineral;
        let bend=relief_flat(uv,footprint,vec2f(0.75,1.3));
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
        out=FinishSample(tint*max(0.072,value),slope,0.094*grains.x+0.052*dry-0.16*chip);
    }
    if mode==4.0 {
        let wave=sin(uv.x*10.0+sin(uv.y*8.0))+cos(uv.y*12.0+cos(uv.x*6.0));
        out=FinishSample(vec3f(0.78+0.14*wave+0.3*smoothstep(1.6,2.0,wave)),vec2f(0),0.0);
    }
    // Modes 0 to 4 are procedural, every other one reads the atlas.
    let art=atlas_uv(uv,mode,surface_atlas.legacy.xy,textureDimensions(albedo_map));
    let texel=textureSampleLevel(albedo_map,albedo_sampler,art,0.0).rgb;
    let drawn=(mode==0.0) | (mode==1.0) | (mode==2.0) | (mode==3.0) | (mode==4.0);
    out.tint=select(texel,out.tint,drawn);
    return out;
}

fn safe_unit(v:vec3f)->vec3f{
    return v*inverseSqrt(max(1e-12,dot(v,v)));
}

