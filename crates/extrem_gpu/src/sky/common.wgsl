// Physical atmosphere: shared parameterization of the lookup tables.
// Distances are kilometres, coefficients are per kilometre. Radiance is
// pre-exposed luminance; illuminance enters through `sun_light`.
struct SkyUniforms {
    shell:vec4f,       // bottom radius, top radius, camera radius, enabled
    rayleigh:vec4f,    // scattering RGB, scale height
    mie:vec4f,         // scattering, absorption, scale height, anisotropy
    ozone:vec4f,       // absorption RGB, layer centre altitude
    ground:vec4f,      // albedo RGB, layer half width
    sun:vec4f,         // unit direction to the sun, angular radius
    sun_light:vec4f,   // pre-exposed top-of-atmosphere illuminance RGB, exposure
    sun_seen:vec4f,    // transmittance from the camera to the sun, aerial range
    world:vec4f,       // kilometres per world unit, reserved, pre-exposed star radiance
};

const SKY_PI:f32=3.14159265358979;
const TRANSMITTANCE_SIZE:vec2u=vec2u(256u,64u);
const SCATTER_SIZE:vec2u=vec2u(32u,32u);
const VIEW_SIZE:vec2u=vec2u(192u,108u);
const AERIAL_SIZE:vec3u=vec3u(32u,32u,32u);

struct Medium {
    scattering:vec3f, // Rayleigh scattering
    mie:f32,
    extinction:vec3f,
};

fn sky_medium(s:SkyUniforms,r:f32)->Medium{
    let h=max(0.0,r-s.shell.x);
    let rayleigh=exp(-h/s.rayleigh.w);
    let mie=exp(-h/s.mie.z);
    let ozone=max(0.0,1.0-abs(h-s.ozone.w)/s.ground.w);
    var m:Medium;
    m.scattering=s.rayleigh.rgb*rayleigh;
    m.mie=s.mie.x*mie;
    m.extinction=m.scattering+vec3f((s.mie.x+s.mie.y)*mie)+s.ozone.rgb*ozone;
    return m;
}

// Distance along the ray (r, mu) to a sphere of radius `radius`, or -1.
fn sky_sphere_far(r:f32,mu:f32,radius:f32)->f32{
    let d=r*r*(mu*mu-1.0)+radius*radius;
    if d<0.0 {return -1.0;}
    return -r*mu+sqrt(d);
}
fn sky_sphere_near(r:f32,mu:f32,radius:f32)->f32{
    let d=r*r*(mu*mu-1.0)+radius*radius;
    if d<0.0 {return -1.0;}
    let t=-r*mu-sqrt(d);
    return select(-1.0,t,t>0.0);
}
fn sky_hits_ground(s:SkyUniforms,r:f32,mu:f32)->bool{
    return mu<0.0 && r*r*(mu*mu-1.0)+s.shell.x*s.shell.x>=0.0;
}

// Transmittance to the top boundary, indexed by altitude and zenith cosine.
fn transmittance_uv(s:SkyUniforms,r:f32,mu:f32)->vec2f{
    let h=sqrt(max(0.0,s.shell.y*s.shell.y-s.shell.x*s.shell.x));
    let rho=sqrt(max(0.0,r*r-s.shell.x*s.shell.x));
    let d=max(0.0,sky_sphere_far(r,mu,s.shell.y));
    let d_min=s.shell.y-r;
    let d_max=rho+h;
    let x_mu=(d-d_min)/max(d_max-d_min,1e-6);
    let x_r=rho/h;
    let size=vec2f(TRANSMITTANCE_SIZE);
    return (vec2f(x_mu,x_r)*(size-1.0)+0.5)/size;
}
fn transmittance_rmu(s:SkyUniforms,uv:vec2f)->vec2f{
    let size=vec2f(TRANSMITTANCE_SIZE);
    let x=clamp((uv*size-0.5)/(size-1.0),vec2f(0.0),vec2f(1.0));
    let h=sqrt(max(0.0,s.shell.y*s.shell.y-s.shell.x*s.shell.x));
    let rho=h*x.y;
    let r=sqrt(rho*rho+s.shell.x*s.shell.x);
    let d_min=s.shell.y-r;
    let d_max=rho+h;
    let d=d_min+x.x*(d_max-d_min);
    var mu=1.0;
    if d>0.0 {mu=clamp((h*h-rho*rho-d*d)/(2.0*r*d),-1.0,1.0);}
    return vec2f(r,mu);
}

// Multiple scattering, indexed by sun zenith cosine and altitude.
fn scatter_uv(s:SkyUniforms,r:f32,mu_s:f32)->vec2f{
    let size=vec2f(SCATTER_SIZE);
    let x=vec2f(0.5+0.5*mu_s,(r-s.shell.x)/(s.shell.y-s.shell.x));
    return (clamp(x,vec2f(0.0),vec2f(1.0))*(size-1.0)+0.5)/size;
}

// Sky view: azimuth from the sun (symmetric) and elevation measured from the
// geometric horizon with square-root concentration around it.
fn horizon_elevation(s:SkyUniforms,r:f32)->f32{
    return -acos(clamp(s.shell.x/r,0.0,1.0));
}
fn view_uv(s:SkyUniforms,r:f32,elevation:f32,azimuth:f32,size:vec2f)->vec2f{
    let h0=horizon_elevation(s,r);
    var v=0.5;
    if elevation>=h0 {
        v=0.5+0.5*sqrt(clamp((elevation-h0)/(0.5*SKY_PI-h0),0.0,1.0));
    } else {
        v=0.5-0.5*sqrt(clamp((h0-elevation)/(h0+0.5*SKY_PI),0.0,1.0));
    }
    let x=vec2f(clamp(azimuth/SKY_PI,0.0,1.0),v);
    return (x*(size-1.0)+0.5)/size;
}
fn view_angles(s:SkyUniforms,r:f32,uv:vec2f,size:vec2f)->vec2f{
    let x=clamp((uv*size-0.5)/(size-1.0),vec2f(0.0),vec2f(1.0));
    let h0=horizon_elevation(s,r);
    var elevation=h0;
    if x.y>=0.5 {
        let k=2.0*x.y-1.0;
        elevation=h0+k*k*(0.5*SKY_PI-h0);
    } else {
        let k=1.0-2.0*x.y;
        elevation=h0-k*k*(h0+0.5*SKY_PI);
    }
    return vec2f(elevation,x.x*SKY_PI);
}

// A local frame where the sun has zero azimuth, so the sky is symmetric.
fn sky_frame_dir(s:SkyUniforms,dir:vec3f)->vec2f{
    let elevation=asin(clamp(dir.y,-1.0,1.0));
    let flat_sun=s.sun.xz;
    let flat_dir=dir.xz;
    let ls=length(flat_sun);
    let ld=length(flat_dir);
    var azimuth=0.0;
    if ls>1e-5 && ld>1e-5 {azimuth=acos(clamp(dot(flat_sun,flat_dir)/(ls*ld),-1.0,1.0));}
    return vec2f(elevation,azimuth);
}

fn aerial_slice_distance(s:SkyUniforms,slice:f32)->f32{
    let k=slice/f32(AERIAL_SIZE.z);
    return s.sun_seen.w*k*k;
}

fn rayleigh_phase(c:f32)->f32{return 3.0/(16.0*SKY_PI)*(1.0+c*c);}
// Normalized two-term ellipsoidal phase with forward anisotropy g.
fn mie_phase(g:f32,c:f32)->f32{
    let g2=g*g;
    let k=3.0/(8.0*SKY_PI)*(1.0-g2)/(2.0+g2);
    return k*(1.0+c*c)/pow(max(1.0+g2-2.0*g*c,1e-4),1.5);
}
