// Layered metal/roughness response. Mirrors `brdf.rs` line for line; the CPU file is the
// reference and the qualification example checks this source against it on a real adapter.
//
// The directional-albedo table is passed explicitly so any pass can include this file without
// reserving bindings: `lut` holds [scale, bias, sheen albedo, 0] with NdotV along x and
// perceptual roughness along y, texel centres on 0 and 1.

const PBR_PI: f32 = 3.14159265359;
const PBR_LUT_SIZE: f32 = 32.0;
const PBR_MIN_ROUGHNESS: f32 = 0.03;

struct PbrSurface {
    base_color: vec3f,
    alpha: f32,
    metallic: f32,
    roughness: f32,
    occlusion: f32,
    emissive: vec3f,
    ior: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    sheen_color: vec3f,
    sheen_roughness: f32,
    transmission: f32,
}

struct PbrFrame {
    normal: vec3f,
    clearcoat_normal: vec3f,
    view: vec3f,
}

struct PbrAmbient {
    irradiance: vec3f,
    specular: vec3f,
    clearcoat_specular: vec3f,
    transmitted: vec3f,
}

fn pbr_lookup(lut: texture_2d<f32>, lut_sampler: sampler, n_v: f32, roughness: f32) -> vec4f {
    let uv = (clamp(vec2f(n_v, roughness), vec2f(0.0), vec2f(1.0)) * (PBR_LUT_SIZE - 1.0) + 0.5)
        / PBR_LUT_SIZE;
    return textureSampleLevel(lut, lut_sampler, uv, 0.0);
}

fn pbr_d_ggx(n_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let f = n_h * n_h * (a2 - 1.0) + 1.0;
    return a2 / (PBR_PI * f * f);
}

fn pbr_v_smith(n_v: f32, n_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let gv = n_l * sqrt(n_v * n_v * (1.0 - a2) + a2);
    let gl = n_v * sqrt(n_l * n_l * (1.0 - a2) + a2);
    let sum = gv + gl;
    return select(0.0, 0.5 / sum, sum > 0.0);
}

fn pbr_f_schlick(f0: vec3f, v_h: f32) -> vec3f {
    let k = pow(clamp(1.0 - v_h, 0.0, 1.0), 5.0);
    return f0 + (vec3f(1.0) - f0) * k;
}

fn pbr_d_charlie(n_h: f32, alpha_in: f32) -> f32 {
    let alpha = max(alpha_in, 1e-3);
    let inv = 1.0 / alpha;
    let sin2 = max(1.0 - n_h * n_h, 0.0);
    return (2.0 + inv) * pow(sin2, inv * 0.5) / (2.0 * PBR_PI);
}

fn pbr_v_sheen(n_v: f32, n_l: f32) -> f32 {
    return clamp(1.0 / (4.0 * (n_l + n_v - n_l * n_v)), 0.0, 1.0);
}

fn pbr_dielectric_f0(ior: f32) -> f32 {
    if ior <= 1.0 {
        return select(0.0, 1.0, ior == 0.0);
    }
    let r = (ior - 1.0) / (ior + 1.0);
    return r * r;
}

fn pbr_max3(v: vec3f) -> f32 {
    return max(v.x, max(v.y, v.z));
}

struct PbrAlbedo {
    single: vec3f,
    multiple: vec3f,
}

fn pbr_specular_albedo(lut: texture_2d<f32>, lut_sampler: sampler, f0: vec3f, n_v: f32, roughness: f32) -> PbrAlbedo {
    let t = pbr_lookup(lut, lut_sampler, n_v, roughness);
    let ems = 1.0 - (t.x + t.y);
    let fss_ess = f0 * t.x + t.y;
    let f_avg = f0 + (vec3f(1.0) - f0) / 21.0;
    return PbrAlbedo(fss_ess, fss_ess * f_avg / (vec3f(1.0) - ems * f_avg) * ems);
}

fn pbr_diffuse_weight(lut: texture_2d<f32>, lut_sampler: sampler, f0: vec3f, n_v: f32, roughness: f32) -> vec3f {
    let a = pbr_specular_albedo(lut, lut_sampler, f0, n_v, roughness);
    return max(vec3f(1.0) - a.single - a.multiple, vec3f(0.0));
}

fn pbr_energy_compensation(lut: texture_2d<f32>, lut_sampler: sampler, f0: vec3f, n_v: f32, roughness: f32) -> vec3f {
    let t = pbr_lookup(lut, lut_sampler, n_v, roughness);
    let e = max(t.x + t.y, 1e-4);
    return vec3f(1.0) + f0 * (1.0 / e - 1.0);
}

fn pbr_sheen_scaling(lut: texture_2d<f32>, lut_sampler: sampler, s: PbrSurface, n_v: f32, n_l: f32) -> f32 {
    let strength = pbr_max3(s.sheen_color);
    if strength <= 0.0 {
        return 1.0;
    }
    let r = max(s.sheen_roughness, 0.07);
    let ev = pbr_lookup(lut, lut_sampler, n_v, r).z;
    let el = pbr_lookup(lut, lut_sampler, n_l, r).z;
    return max(min(1.0 - strength * ev, 1.0 - strength * el), 0.0);
}

fn pbr_direct(lut: texture_2d<f32>, lut_sampler: sampler, s: PbrSurface, f: PbrFrame, light: vec3f, radiance: vec3f) -> vec3f {
    let n = f.normal;
    let v = f.view;
    let n_v = clamp(dot(n, v), 1e-4, 1.0);
    let n_l_signed = dot(n, light);
    let roughness = clamp(s.roughness, PBR_MIN_ROUGHNESS, 1.0);
    let alpha = roughness * roughness;
    let f0 = mix(vec3f(pbr_dielectric_f0(s.ior)), s.base_color, s.metallic);
    let diffuse_color = s.base_color * (1.0 - s.metallic);
    var base = vec3f(0.0);
    if n_l_signed > 0.0 {
        let n_l = min(n_l_signed, 1.0);
        let h = normalize(v + light);
        let n_h = clamp(dot(n, h), 0.0, 1.0);
        let v_h = clamp(dot(v, h), 0.0, 1.0);
        let fresnel = pbr_f_schlick(f0, v_h);
        let compensation = pbr_energy_compensation(lut, lut_sampler, f0, n_v, roughness);
        let spec = pbr_d_ggx(n_h, alpha) * pbr_v_smith(n_v, n_l, alpha);
        let specular = fresnel * spec * compensation;
        let lambert = diffuse_color * ((1.0 - s.transmission) / PBR_PI);
        let diffuse = pbr_diffuse_weight(lut, lut_sampler, f0, n_v, roughness) * lambert;
        base = (specular + diffuse) * (n_l * pbr_sheen_scaling(lut, lut_sampler, s, n_v, n_l));
        if pbr_max3(s.sheen_color) > 0.0 {
            let sheen_alpha = pow(max(s.sheen_roughness, 0.07), 2.0);
            let lobe = pbr_d_charlie(n_h, sheen_alpha) * pbr_v_sheen(n_v, n_l);
            base += s.sheen_color * (lobe * n_l);
        }
    } else if s.transmission > 0.0 {
        let mirrored = light - n * (2.0 * n_l_signed);
        let n_l = min(-n_l_signed, 1.0);
        let h = normalize(v + mirrored);
        let n_h = clamp(dot(n, h), 0.0, 1.0);
        let v_h = clamp(dot(v, h), 0.0, 1.0);
        let fresnel = pbr_f_schlick(f0, v_h);
        let spec = pbr_d_ggx(n_h, alpha) * pbr_v_smith(n_v, n_l, alpha);
        base = s.base_color * (vec3f(1.0) - fresnel) * (spec * n_l * s.transmission * (1.0 - s.metallic));
    }
    if s.clearcoat > 0.0 {
        let nc = f.clearcoat_normal;
        let c_v = clamp(dot(nc, v), 1e-4, 1.0);
        base *= 1.0 - pbr_f_schlick(vec3f(0.04), c_v).x * s.clearcoat;
        let c_l = dot(nc, light);
        if c_l > 0.0 {
            let h = normalize(v + light);
            let r = clamp(s.clearcoat_roughness, PBR_MIN_ROUGHNESS, 1.0);
            let ca = r * r;
            let fc = pbr_f_schlick(vec3f(0.04), clamp(dot(v, h), 0.0, 1.0)).x;
            let cl = min(c_l, 1.0);
            base += vec3f(fc * pbr_d_ggx(clamp(dot(nc, h), 0.0, 1.0), ca) * pbr_v_smith(c_v, cl, ca) * cl * s.clearcoat);
        }
    }
    return base * radiance;
}

fn pbr_ambient(lut: texture_2d<f32>, lut_sampler: sampler, s: PbrSurface, f: PbrFrame, env: PbrAmbient) -> vec3f {
    let n_v = clamp(dot(f.normal, f.view), 1e-4, 1.0);
    let roughness = clamp(s.roughness, PBR_MIN_ROUGHNESS, 1.0);
    let f0 = mix(vec3f(pbr_dielectric_f0(s.ior)), s.base_color, s.metallic);
    let diffuse_color = s.base_color * (1.0 - s.metallic);
    let a = pbr_specular_albedo(lut, lut_sampler, f0, n_v, roughness);
    let specular = a.single * env.specular + a.multiple * env.irradiance;
    let k_d = max(vec3f(1.0) - a.single - a.multiple, vec3f(0.0));
    let diffuse = mix(diffuse_color * k_d * env.irradiance, diffuse_color * k_d * env.transmitted, s.transmission);
    var base = (specular + diffuse) * s.occlusion;
    if pbr_max3(s.sheen_color) > 0.0 {
        let albedo = pbr_lookup(lut, lut_sampler, n_v, max(s.sheen_roughness, 0.07)).z;
        base = base * (1.0 - pbr_max3(s.sheen_color) * albedo) + s.sheen_color * env.irradiance * (albedo * s.occlusion);
    }
    if s.clearcoat > 0.0 {
        let c_v = clamp(dot(f.clearcoat_normal, f.view), 1e-4, 1.0);
        let c = pbr_lookup(lut, lut_sampler, c_v, clamp(s.clearcoat_roughness, PBR_MIN_ROUGHNESS, 1.0));
        let fc = pbr_f_schlick(vec3f(0.04), c_v).x * s.clearcoat;
        base = base * (1.0 - fc) + env.clearcoat_specular * ((0.04 * c.x + c.y) * s.clearcoat * s.occlusion);
    }
    return base + s.emissive;
}

// Tangent-space normal from an RGB texel, with the glTF normal scale on X and Y.
fn pbr_decode_normal(texel: vec4f, scale: f32) -> vec3f {
    let n = vec3f((texel.xy * 2.0 - 1.0) * scale, texel.z * 2.0 - 1.0);
    let length2 = dot(n, n);
    return select(vec3f(0.0, 0.0, 1.0), n * inverseSqrt(length2), length2 > 1e-12);
}

// World-space shading normal from a tangent frame (`tangent.w` is the handedness).
fn pbr_perturb(normal: vec3f, tangent: vec4f, ts: vec3f) -> vec3f {
    let n = normalize(normal);
    let t = normalize(tangent.xyz - n * dot(n, tangent.xyz));
    let b = cross(n, t) * tangent.w;
    return normalize(t * ts.x + b * ts.y + n * ts.z);
}
