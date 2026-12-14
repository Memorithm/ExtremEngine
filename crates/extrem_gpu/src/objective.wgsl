@group(0) @binding(0) var eye:texture_2d<f32>;
@group(0) @binding(1) var depth:texture_depth_2d;
@group(0) @binding(2) var<uniform> lens:vec4f;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[i],0,1);
}
fn rgb(p:vec2i)->vec3f{
    let c=textureLoad(eye,p,0).rgb;
    return c*c;
}
fn luma(c:vec3f)->f32{return dot(c,vec3f(.2126,.7152,.0722));}
fn dioptre(p:vec2i)->f32{
    let z=textureLoad(depth,p,0);
    return (1.-z)/.045+z/900.;
}
@fragment fn fs(@builtin(position) frag:vec4f)->@location(0) vec4f{
    let p=vec2i(frag.xy);
    let extent=vec2i(textureDimensions(eye))-1;
    let uv=frag.xy/vec2f(extent+1);
    let c=rgb(p);
    let inv=dioptre(p);
    let scale=f32(extent.x)/1280.;
    let hot=smoothstep(.15,.64,c.r-c.b);
    let radius=clamp(abs(inv-1./lens.x)*lens.y*scale,.0,8.)*(1.-.86*hot);
    let noise=fract(52.982*fract(dot(frag.xy,vec2f(.06711056,.00583715))));
    let theta=noise*6.283185;
    var dir=vec2f(cos(theta),sin(theta));
    var total=1.5;
    var sum=c*total;
    var diffusion=vec3f(0.);
    for(var i=0;i<20;i++){
        let r=sqrt((f32(i)+.5)/20.);
        let xy=clamp(p+vec2i(round(dir*r*max(1.09,radius))),vec2i(0),extent);
        let tap=rgb(xy);
        let di=dioptre(xy);
        let weight=(1.-smoothstep(.043,.19,abs(di-inv))*.94)*(1.+luma(tap)*.77);
        sum+=tap*weight;total+=weight;
        let h=rgb(clamp(p+vec2i(round(dir*(1.+22.*r*r)*scale)),vec2i(0),extent));
        diffusion+=h*smoothstep(.43,.88,max(h.r,h.b))*(1.-.7*r);
        dir=mat2x2f(-.737369,.67549,-.67549,-.737369)*dir;
    }
    var col=mix(c,sum/total,smoothstep(.0,1.9,radius)*.66+.34);
    col+=.016*diffusion;
    let falloff=uv-vec2f(.5);
    col*=lens.z*(1.-.59*dot(falloff,falloff));
    let y=luma(col);
    col=mix(vec3f(y),col,.93);
    col*=mix(vec3f(.91,1.,1.105),vec3f(1.055,1.,.945),smoothstep(.045,.6,y));
    let out_c=sqrt(max(col,vec3f(0)))+vec3f((fract(noise+lens.w)-.5)*.012);
    return vec4f(out_c,1.);
}
