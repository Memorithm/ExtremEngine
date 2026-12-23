struct Mark {
    float4 origin;
    float4 response;
};

struct FrameUniforms {
    row_major float4x4 view_projection;
    float4 light_direction_intensity;
    float4 light_color_ambient;
    float4 camera_position_specular;
    float4 options;
    row_major float4x4 sun;
    float4 weather;
    float4 flame;
    float4 viewport;
    float4 volume;
    float4 pool;
    float4 landscape;
    float4 film_grid;
    float4 solar;
    float4 air;
    float4 vortex;
    float4 season;
    float4 lunar;
    float4 optics;
    uint4 history;
    Mark marks[88];
    float4 column[16];
    float4 strike;
    float4 event;
    uint4 potential[64];
    uint4 scar;
    uint4 bark_cells[2];
};

struct VertexOutput {
    float4 clip_position : SV_Position;
    float4 color : LOC0;
    float3 world_normal : LOC1;
    float3 world_position : LOC2;
    nointerpolation float4 surface : LOC3;
    float3 local : LOC4;
    float3 local_normal : LOC5;
    float3 basis_x : LOC6;
    float3 basis_y : LOC7;
    float3 basis_z : LOC8;
};

struct SunVertex {
    float4 pos : SV_Position;
    float3 diffuse : LOC0;
    float3 normal : LOC1;
    float elevation : LOC2;
    float burn : LOC3;
};

struct VolumetricFrame {
    row_major float4x4 inverse_view_projection;
    row_major float4x4 view_projection;
    float4 eye;
    float4 sun;
    float4 sun_light;
    float4 ambient;
    float4 mist;
    float4 ground;
    float4 fog;
    float4 fog_color;
    float4 fog_noise;
    float4 grid;
    float4 cloud;
    float4 cloud_shape;
    float4 cloud_march;
    float4 cloud_light;
    float4 cloud_shadow;
    float4 store;
    float4 store_view;
};

struct Cascades {
    row_major float4x4 matrices[4];
    float4 splits;
    float4 texel;
    float4 eye;
    float4 forward;
    float4 params;
    float4 contact;
    float4 screen;
};

struct SurfaceAtlas {
    uint4 legacy;
    uint4 options;
};

struct LocalFrame {
    row_major float4x4 view_projection;
    float4 metric;
    uint4 grid;
    float4 params;
    uint4 flags;
};

struct LocalLight {
    float4 position;
    float4 color;
    float4 axis;
    float4 right;
    float4 up;
};

struct ShadowSlot {
    row_major float4x4 matrix_;
    float4 rect;
    float4 clamp_;
};

struct LocalShadows {
    uint4 header;
    ShadowSlot slots[64];
};

struct FinishSample {
    float3 tint;
    int _pad1_0;
    float2 slope;
    float rough_delta;
    int _end_pad_0;
};

struct SkyUniforms {
    float4 shell;
    float4 rayleigh;
    float4 mie;
    float4 ozone;
    float4 ground;
    float4 sun;
    float4 sun_light;
    float4 sun_seen;
    float4 world;
};

struct Weathering {
    float3 tint;
    int _pad1_0;
    float2 slope;
    float rough;
    int _end_pad_0;
};

struct GiSample {
    float3 sh[9];
    int _pad1_0;
    float weight;
    int _end_pad_0;
    int _end_pad_1;
    int _end_pad_2;
};

struct GiProbe {
    float4 sh[9];
    uint seen[256];
};

struct IblProbe {
    float4 position;
    float4 box_min;
    float4 box_max;
};

struct IblUniforms {
    float4 params;
    float4 sh[45];
    IblProbe probes[4];
    float4 dfg[512];
};

struct AmbientResponse {
    float3 radiance;
    int _pad1_0;
    float3 specular;
    int _pad2_0;
    float3 specular_weight;
    int _end_pad_0;
};

struct ReflectiveTargets {
    float4 color : SV_Target0;
    float4 surface : SV_Target1;
    float4 weight : SV_Target2;
    float4 environment : SV_Target3;
};

struct Medium {
    float3 scattering;
    float mie;
    float3 extinction;
    int _end_pad_0;
};

typedef float2 ret_Constructarray12_float2_[12];
ret_Constructarray12_float2_ Constructarray12_float2_(float2 arg0, float2 arg1, float2 arg2, float2 arg3, float2 arg4, float2 arg5, float2 arg6, float2 arg7, float2 arg8, float2 arg9, float2 arg10, float2 arg11) {
    float2 ret[12] = { arg0, arg1, arg2, arg3, arg4, arg5, arg6, arg7, arg8, arg9, arg10, arg11 };
    return ret;
}

typedef float2 ret_Constructarray16_float2_[16];
ret_Constructarray16_float2_ Constructarray16_float2_(float2 arg0, float2 arg1, float2 arg2, float2 arg3, float2 arg4, float2 arg5, float2 arg6, float2 arg7, float2 arg8, float2 arg9, float2 arg10, float2 arg11, float2 arg12, float2 arg13, float2 arg14, float2 arg15) {
    float2 ret[16] = { arg0, arg1, arg2, arg3, arg4, arg5, arg6, arg7, arg8, arg9, arg10, arg11, arg12, arg13, arg14, arg15 };
    return ret;
}

static const int2 RAIN_FILM_SIZE = (int(128)).xx;
static const float2 DISK[12] = Constructarray12_float2_(float2(0.2, 0.05), float2(-0.25, 0.25), float2(0.03, -0.46), float2(0.33, 0.42), float2(-0.6, -0.1), float2(0.56, -0.36), float2(-0.19, 0.7), float2(-0.36, -0.69), float2(0.8, 0.29), float2(-0.83, 0.34), float2(0.41, -0.86), float2(0.34, 0.92));
static const uint MEDIA_SKY_SIDE = 256u;
static const uint MEDIA_SHADOW_SIDE = 512u;
static const float2 POISSON[16] = Constructarray16_float2_(float2(-0.942, -0.399), float2(0.946, -0.769), float2(-0.094, -0.929), float2(0.345, 0.294), float2(-0.916, 0.458), float2(-0.815, -0.879), float2(-0.383, 0.277), float2(0.975, 0.756), float2(0.443, -0.975), float2(0.537, -0.474), float2(-0.265, -0.419), float2(0.792, 0.191), float2(-0.242, 0.997), float2(-0.814, 0.914), float2(0.2, 0.786), float2(0.144, -0.141));
static const uint NO_CLUSTER = 4294967295u;
static const float SKY_PI = 3.1415927;
static const uint2 VIEW_SIZE = uint2(192u, 108u);
static const float VOL_PI = 3.1415927;
static const uint3 AERIAL_SIZE = uint3(32u, 32u, 32u);
static const int GI_VIS = int(16);
static const float IBL_MIN_ROUGHNESS = 0.03;
static const uint IBL_LUT = 32u;
static const float FOG_HORIZON = 60000.0;
static const uint2 TRANSMITTANCE_SIZE = uint2(256u, 64u);
static const uint2 SCATTER_SIZE = uint2(32u, 32u);

cbuffer frame : register(b0) { FrameUniforms frame; }
Texture2D<float4> mirror_map : register(t0, space2);
SamplerState nagaSamplerHeap[2048]: register(s0, space0);
SamplerComparisonState nagaComparisonSamplerHeap[2048]: register(s0, space1);
StructuredBuffer<uint> nagaGroup2SamplerIndexArray : register(t2, space255);
static const SamplerState edge_sampler = nagaSamplerHeap[nagaGroup2SamplerIndexArray[1]];
Texture3D<float4> plume : register(t2, space2);
Texture3D<float4> reactor : register(t4, space2);
ByteAddressBuffer rain_film : register(t3, space2);
Texture2D<float4> bed_color : register(t0, space3);
Texture2D<float> bed_depth : register(t1, space3);
Texture2D<float4> water_map : register(t3, space1);
StructuredBuffer<uint> nagaGroup1SamplerIndexArray : register(t1, space255);
static const SamplerState albedo_sampler = nagaSamplerHeap[nagaGroup1SamplerIndexArray[2]];
Texture2D<float> shadow_map : register(t0, space1);
Texture2D<float4> albedo_map : register(t1, space1);
Texture2D<float4> sun_flux : register(t4, space1);
Texture2D<float4> detail_map : register(t5, space1);
Texture2DArray<float4> measured : register(t6, space1);
Texture2D<float4> transport : register(t7, space1);
cbuffer media : register(b21) { VolumetricFrame media; }
ByteAddressBuffer media_store : register(t22);
cbuffer cascades : register(b12, space1) { Cascades cascades; }
ByteAddressBuffer contact_depth : register(t15, space1);
Texture2DArray<float> cascade_map : register(t13, space1);
static const SamplerComparisonState cascade_compare = nagaComparisonSamplerHeap[nagaGroup1SamplerIndexArray[14]];
cbuffer caster : register(b15) { row_major float4x4 caster; }
cbuffer surface_atlas : register(b17, space1) { SurfaceAtlas surface_atlas; }
cbuffer local_frame : register(b2) { LocalFrame local_frame; }
ByteAddressBuffer local_lights : register(t3);
ByteAddressBuffer cluster_counts : register(t4);
ByteAddressBuffer cluster_lights : register(t5);
cbuffer local_shadows : register(b16, space1) { LocalShadows local_shadows; }
ByteAddressBuffer screen_occlusion : register(t20);
static float4 mirror_surface = (0.0).xxxx;
static float4 mirror_weight = (0.0).xxxx;
static float4 mirror_environment = (0.0).xxxx;
cbuffer sky_air : register(b10, space1) { SkyUniforms sky_air; }
Texture2D<float4> sky_view : register(t8, space1);
static const SamplerState sky_clamp = nagaSamplerHeap[nagaGroup1SamplerIndexArray[11]];
Texture3D<float4> sky_aerial : register(t9, space1);
ByteAddressBuffer gi : register(t23, space1);
cbuffer ibl : register(b20, space1) { IblUniforms ibl; }
TextureCubeArray<float4> ibl_cube : register(t21, space1);
static const SamplerState ibl_linear = nagaSamplerHeap[nagaGroup1SamplerIndexArray[22]];

struct FragmentInput_fs_reflective {
    float4 color_7 : LOC0;
    float3 world_normal : LOC1;
    float3 world_position_1 : LOC2;
    nointerpolation float4 surface_3 : LOC3;
    float3 local_105 : LOC4;
    float3 local_normal : LOC5;
    float3 basis_x : LOC6;
    float3 basis_y : LOC7;
    float3 basis_z : LOC8;
    float4 clip_position : SV_Position;
};

float4 rain_texel(int2 cell)
{
    uint w_3 = asuint(rain_film.Load(uint(asint(asuint(asint(asuint(cell.y) * asuint(int(128)))) + asuint(cell.x)))*4));
    return (float4(float((w_3 & 255u)), float(((w_3 >> 8u) & 255u)), float(((w_3 >> 16u) & 255u)), float((w_3 >> 24u))) * 0.003921569);
}

uint2 NagaDimensions2D(Texture2D<float4> tex)
{
    uint4 ret;
    tex.GetDimensions(0, ret.x, ret.y, ret.z);
    return ret.xy;
}

float2 water_uv(float2 uv)
{
    float2 size_4 = float2(NagaDimensions2D(water_map));
    return (((clamp(uv, (0.0).xx, (1.0).xx) * (size_4 - (1.0).xx)) + (0.5).xx) / size_4);
}

float2 flow_with(float3 p, float strength)
{
    float _e5 = frame.vortex.z;
    if ((_e5 == 0.0)) {
        float _e11 = frame.vortex.w;
        return float2(strength, _e11);
    }
    float4 _e16 = frame.vortex;
    float2 d_10 = (p.xz - _e16.xy);
    return (float2((-(d_10.y) - (0.14 * d_10.x)), (d_10.x - (0.14 * d_10.y))) * (64.0 / max(16.0, dot(d_10, d_10))));
}

float2 flow(float3 p_1)
{
    float _e4 = frame.weather.z;
    const float2 _e5 = flow_with(p_1, _e4);
    return _e5;
}

float3 wind_sample(float3 p_2, float local_y, float height, float t, float strength_1)
{
    float _e13 = frame.landscape.y;
    float wind = (clamp((strength_1 / 4.0), -1.0, 1.0) * _e13);
    float tip = smoothstep(0.06, 1.0, (local_y + 0.5));
    float wave_1 = sin((((t * 1.9) + (p_2.z * 1.2)) + (p_2.x * 0.68)));
    float flutter = sin((dot(p_2, float3(9.2, 3.8, 11.3)) + (t * 6.8)));
    float _e43 = frame.solar.w;
    if ((_e43 > 0.0)) {
        const float2 _e46 = flow_with(p_2, strength_1);
        float _e55 = frame.landscape.y;
        float2 b_2 = ((((_e46 / (max(4.0, length(_e46))).xx) * _e55) * tip) * min(1.0, (height * 0.3)));
        return ((float3(b_2.x, 0.0, b_2.y) * 0.15) * ((0.62 + (0.26 * wave_1)) + (0.12 * flutter)));
    }
    float bend = (((0.15 * min(1.0, (height * 0.3))) * wind) * tip);
    return (float3(((0.56 + (0.31 * wave_1)) + (0.12 * flutter)), 0.0, ((0.16 * wave_1) + (0.1 * flutter))) * bend);
}

float3 wind_at(float3 p_3, float local_y_1, float height_1)
{
    float _e6 = frame.weather.x;
    float _e10 = frame.weather.z;
    const float3 _e11 = wind_sample(p_3, local_y_1, height_1, _e6, _e10);
    return _e11;
}

bool burning_tree()
{
    bool local_6 = (bool)0;

    uint _e3 = frame.history.x;
    if ((_e3 > 0u)) {
        float _e13 = frame.marks[0].response.y;
        local_6 = (_e13 == 7.0);
    } else {
        local_6 = false;
    }
    bool _e17 = local_6;
    return _e17;
}

bool local_scar()
{
    bool local_7 = (bool)0;

    const bool _e0 = burning_tree();
    if (_e0) {
        uint _e6 = frame.scar.x;
        local_7 = (_e6 != 0u);
    } else {
        local_7 = false;
    }
    bool _e10 = local_7;
    return _e10;
}

uint naga_div(uint lhs, uint rhs) {
    return lhs / (rhs == 0u ? 1u : rhs);
}

uint naga_mod(uint lhs, uint rhs) {
    return lhs % (rhs == 0u ? 1u : rhs);
}

float bark_value(uint i_1)
{
    uint packed = frame.bark_cells[naga_div(i_1, 16u)][naga_mod(naga_div(i_1, 4u), 4u)];
    return (float(((packed >> (naga_mod(i_1, 4u) * 8u)) & 255u)) / 255.0);
}

uint naga_f2u32(float value) {
    return uint(clamp(value, 0.0, 4294967000.0));
}

float char_at(float t_1)
{
    float x_2 = (clamp(t_1, 0.0, 1.0) * 31.0);
    uint i_26 = min(naga_f2u32(x_2), 30u);
    const float _e9 = bark_value(i_26);
    const float _e12 = bark_value((i_26 + 1u));
    return lerp(_e9, _e12, (x_2 - float(i_26)));
}

float3 scar_source()
{
    float _e5 = frame.marks[0].origin.w;
    uint _e9 = frame.scar.y;
    return float3(0.095, ((_e5 * float(_e9)) / 31.0), 0.274);
}

float consumed(float3 center_, float3 pos, float3 color_3)
{
    const bool _e3 = burning_tree();
    if (!(_e3)) {
        return 0.0;
    }
    Mark m_1 = frame.marks[0];
    if ((distance(center_, (m_1.origin.xyz + float3(0.0, (m_1.origin.w * 0.5), 0.0))) > 0.005)) {
        return 0.0;
    }
    const bool _e24 = local_scar();
    if (_e24) {
        return ((color_3.y > color_3.x) ? 2.0 : 0.0);
    }
    float rank = ((((pos.y + 0.5) + (0.22 * length(pos.xz))) + (0.065 * sin(((pos.x * 46.0) + (pos.y * 27.0))))) + (0.037 * sin((pos.z * 57.0))));
    float front = (((m_1.response.x * 1.52) - rank) - 0.07);
    float damage_1 = smoothstep(-0.06, 0.14, front);
    return ((color_3.y > color_3.x) ? (2.0 + damage_1) : damage_1);
}

float3 safe_unit(float3 v)
{
    return (v * rsqrt(max(1e-12, dot(v, v))));
}

VertexOutput mesh_vertex(float3 position_3, float3 color_4, float3 normal_3, float4 model_0_1, float4 model_1_1, float4 model_2_1, float4 model_3_1, float4 tint_3, float4 material_1)
{
    float4 world_position = (float4)0;
    VertexOutput output = (VertexOutput)0;

    float4x4 model = float4x4(model_0_1, model_1_1, model_2_1, model_3_1);
    float3 c0_ = model_0_1.xyz;
    float3 c1_ = model_1_1.xyz;
    float3 c2_ = model_2_1.xyz;
    float3 cof0_ = cross(c1_, c2_);
    float3 cof1_ = cross(c2_, c0_);
    float3 cof2_ = cross(c0_, c1_);
    float orientation = ((dot(c0_, cof0_) >= 0.0) ? 1.0 : -1.0);
    float3x3 normal_matrix = float3x3((cof0_ * orientation), (cof1_ * orientation), (cof2_ * orientation));
    world_position = mul(float4(position_3, 1.0), model);
    if ((material_1.w == 6.0)) {
        const float2 _e37 = water_uv((position_3.xz + (0.5).xx));
        float4 _e41 = water_map.SampleLevel(albedo_sampler, _e37, 0.0);
        float height_7 = _e41.x;
        float _e44 = world_position.y;
        world_position.y = (_e44 + (((height_7 * 255.0) - 128.0) / 1200.0));
    }
    if ((material_1.w == 8.0)) {
        float4 _e55 = world_position;
        float4 _e56 = world_position;
        const float3 _e60 = wind_at(_e56.xyz, position_3.y, length(c1_));
        world_position = (_e55 + float4(_e60, 0.0));
    }
    const float3 _e66 = safe_unit(c0_);
    output.basis_x = _e66;
    const float3 _e68 = safe_unit(c1_);
    output.basis_y = _e68;
    const float3 _e70 = safe_unit(c2_);
    output.basis_z = _e70;
    float4x4 _e74 = frame.view_projection;
    float4 _e75 = world_position;
    output.clip_position = mul(_e75, _e74);
    output.color = (float4(color_4, 1.0) * tint_3);
    if ((material_1.w == 8.0)) {
        const float _e87 = consumed(model_3_1.xyz, position_3, color_4);
        output.color.w = _e87;
    }
    output.world_normal = mul(normal_3, normal_matrix);
    float4 _e91 = world_position;
    output.world_position = _e91.xyz;
    output.surface = material_1;
    output.local = (position_3 * float3(length(c0_), length(c1_), length(c2_)));
    output.local_normal = ((material_1.w == 6.0) ? float3((position_3.xz + (0.5).xx), 0.0) : normal_3);
    VertexOutput _e111 = output;
    const VertexOutput vertexoutput = _e111;
    return vertexoutput;
}

float2 oct_sign(float2 v_1)
{
    return ((v_1 >= (0.0).xx) ? (1.0).xx : (-1.0).xx);
}

float media_half(uint bits)
{
    uint size_5 = (bits & 32767u);
    float value = ((size_5 < 1024u) ? (float(size_5) * 5.9604645e-8) : asfloat(((size_5 << 13u) + 939524096u)));
    return (((bits & 32768u) != 0u) ? -(value) : value);
}

float4 media_texel(uint index)
{
    uint2 t_4 = asuint(media_store.Load2(index*8));
    const float _e5 = media_half(t_4.x);
    const float _e9 = media_half((t_4.x >> 16u));
    const float _e11 = media_half(t_4.y);
    const float _e15 = media_half((t_4.y >> 16u));
    return float4(_e5, _e9, _e11, _e15);
}

uint2 naga_f2u32(float2 value) {
    return uint2(clamp(value, 0.0, 4294967000.0));
}

float4 media_map(uint first, uint pitch, float2 size, float2 uv_1)
{
    float2 p_37 = clamp(((uv_1 * size) - (0.5).xx), (0.0).xx, (size - (1.0).xx));
    uint2 i_27 = naga_f2u32(p_37);
    uint2 j_4 = min((i_27 + (1u).xx), (naga_f2u32(size) - (1u).xx));
    float2 f_3 = (p_37 - float2(i_27));
    uint near = (first + (i_27.y * pitch));
    uint far = (first + (j_4.y * pitch));
    const float4 _e33 = media_texel((near + i_27.x));
    const float4 _e36 = media_texel((near + j_4.x));
    const float4 _e41 = media_texel((far + i_27.x));
    const float4 _e44 = media_texel((far + j_4.x));
    return lerp(lerp(_e33, _e36, f_3.x), lerp(_e41, _e44, f_3.x), f_3.y);
}

float cloud_shadow(float3 p_4)
{
    float _e4 = media.cloud_shadow.w;
    if ((_e4 <= 0.0)) {
        return 1.0;
    }
    float _e11 = media.eye.w;
    float3 q_4 = (p_4 * _e11);
    float _e16 = media.cloud.x;
    float _e21 = media.sun.w;
    float rise = (_e16 - (q_4.y + _e21));
    float _e27 = media.cloud.y;
    if ((rise < -(_e27))) {
        return 1.0;
    }
    float4 _e34 = media.sun;
    float _e41 = media.sun.y;
    float2 at_2 = (q_4.xz + (_e34.xz * (max(rise, 0.0) / max(_e41, 0.05))));
    float4 _e49 = media.cloud_shadow;
    float _e55 = media.cloud_shadow.z;
    float2 local_106 = ((at_2 - _e49.xy) / (_e55).xx);
    const float4 _e67 = media_map(65536u, MEDIA_SHADOW_SIDE, (512.0).xx, ((local_106 * 0.5) + (0.5).xx));
    float s_16 = _e67.x;
    float edge = smoothstep(0.85, 1.0, max(abs(local_106.x), abs(local_106.y)));
    float _e80 = media.cloud_light.y;
    float lit_7 = lerp(s_16, _e80, edge);
    float _e86 = media.cloud.y;
    return lerp(lit_7, 1.0, clamp((-(rise) / _e86), 0.0, 1.0));
}

float fog_height_integral(VolumetricFrame v_2, float h)
{
    bool local_8 = (bool)0;

    if (!((h <= 0.0))) {
        local_8 = (v_2.fog.y <= 0.0);
    } else {
        local_8 = true;
    }
    bool _e12 = local_8;
    if (_e12) {
        return h;
    }
    return ((1.0 - exp((-(h) * v_2.fog.y))) / v_2.fog.y);
}

float fog_sun_depth(VolumetricFrame v_3, float height_2)
{
    bool local_9 = (bool)0;

    if (!((v_3.sun_light.w <= 0.0))) {
        local_9 = (v_3.fog.y <= 0.0);
    } else {
        local_9 = true;
    }
    bool _e14 = local_9;
    if (_e14) {
        return 0.0;
    }
    float h_2 = (height_2 - v_3.fog.z);
    const float _e25 = fog_height_integral(v_3, h_2);
    return ((v_3.fog.x * ((1.0 / v_3.fog.y) - _e25)) / max(v_3.sun.y, 0.05));
}

float media_sun(float3 p_5)
{
    float lit_1 = (float)0;

    const float _e1 = cloud_shadow(p_5);
    lit_1 = _e1;
    float _e6 = media.sun_light.w;
    if ((_e6 > 0.0)) {
        float _e9 = lit_1;
        VolumetricFrame _e11 = media;
        float _e16 = media.eye.w;
        const float _e18 = fog_sun_depth(_e11, (p_5.y * _e16));
        lit_1 = (_e9 * exp(-(_e18)));
    }
    float _e22 = lit_1;
    return _e22;
}

int2 naga_div(int2 lhs, int2 rhs) {
    return lhs / (((lhs == int(-2147483647 - 1) & rhs == -1) | (rhs == 0)) ? 1 : rhs);
}

int2 naga_f2i32(float2 value) {
    return int2(clamp(value, -2147483600.0, 2147483500.0));
}

uint2 NagaDepthDimensions2D(Texture2D<float> tex)
{
    uint4 ret;
    tex.GetDimensions(0, ret.x, ret.y, ret.z);
    return ret.xy;
}

float3 bounce_light(float3 point_, float3 n)
{
    bool local_10 = (bool)0;
    float3 sum = (0.0).xxx;
    uint i_2 = 0u;
    bool local_11 = (bool)0;
    bool local_12 = (bool)0;
    bool local_13 = (bool)0;
    float3 normal_4 = (float3)0;
    bool local_14 = (bool)0;
    bool local_15 = (bool)0;

    float _e5 = frame.landscape.x;
    if (!((_e5 == 0.0))) {
        float _e14 = frame.options.x;
        local_10 = (_e14 == 0.0);
    } else {
        local_10 = true;
    }
    bool _e18 = local_10;
    if (_e18) {
        return (0.0).xxx;
    }
    float4x4 _e23 = frame.sun;
    float4x4 rows = transpose(_e23);
    float3x3 axes = float3x3(rows[0].xyz, rows[1].xyz, rows[2].xyz);
    float3 lens = float3(length(axes[0]), length(axes[1]), length(axes[2]));
    float3x3 basis = float3x3((axes[0] / (lens.x).xxx), (axes[1] / (lens.y).xxx), (axes[2] / (lens.z).xxx));
    float4x4 _e54 = frame.sun;
    float4 pos_1 = mul(float4(point_, 1.0), _e54);
    int2 size_6 = int2(NagaDepthDimensions2D(shadow_map));
    uint2 loop_bound = uint2(4294967295u, 4294967295u);
    bool loop_init = true;
    while(true) {
        if (all(loop_bound == uint2(0u, 0u))) { break; }
        loop_bound -= uint2(loop_bound.y == 0u, 1u);
        if (!loop_init) {
            uint _e249 = i_2;
            i_2 = (_e249 + 1u);
        }
        loop_init = false;
        uint _e66 = i_2;
        if ((_e66 < 12u)) {
        } else {
            break;
        }
        {
            uint _e70 = i_2;
            float2 delta_1 = (DISK[min(uint(_e70), 11u)] * 1.18);
            float2 uv_17 = (((pos_1.xy + (delta_1 * lens.xy)) * float2(0.5, -0.5)) + (0.5).xx);
            int2 at_3 = naga_f2i32((uv_17 * float2(size_6)));
            if (!(any((at_3 < (int(0)).xx)))) {
                local_11 = any((at_3 >= size_6));
            } else {
                local_11 = true;
            }
            bool _e98 = local_11;
            if (_e98) {
                continue;
            }
            float d_11 = shadow_map.Load(int3(at_3, int(0))).x;
            float3 ray_2 = mul(float3(delta_1, ((d_11 - pos_1.z) / lens.z)), basis);
            float r2_ = dot(ray_2, ray_2);
            float receive = dot(n, ray_2);
            if (!((receive < 0.01))) {
                local_12 = (r2_ > 3.24);
            } else {
                local_12 = true;
            }
            bool _e118 = local_12;
            if (!(_e118)) {
                local_13 = (d_11 >= 1.0);
            } else {
                local_13 = true;
            }
            bool _e125 = local_13;
            if (_e125) {
                continue;
            }
            float4 sample_ = sun_flux.Load(int3(at_3, int(0)));
            uint packed_1 = naga_f2u32(round((sample_.w * 255.0)));
            float2 oct_1 = ((float2(float((packed_1 & 15u)), float((packed_1 >> 4u))) / (7.5).xx) - (1.0).xx);
            normal_4 = float3(oct_1, ((1.0 - abs(oct_1.x)) - abs(oct_1.y)));
            float _e157 = normal_4.z;
            if ((_e157 < 0.0)) {
                const float2 _e165 = oct_sign(oct_1);
                float _e168 = normal_4.z;
                normal_4 = float3((((1.0).xx - abs(oct_1.yx)) * _e165), _e168);
            }
            float3 _e170 = normal_4;
            const float3 _e171 = safe_unit(_e170);
            float emit = max(0.0, dot(_e171, -(ray_2)));
            float attenuation = ((receive * emit) / (r2_ * (r2_ + 0.13)));
            float4 path = transport.Load(int3(naga_div(at_3, (int(4)).xx), int(0)));
            float match_depth = (1.0 - smoothstep(0.06, 0.24, (abs((path.w - d_11)) / lens.z)));
            int2 mid = naga_f2i32(((((uv_17 + (pos_1.xy * float2(0.5, -0.5))) + (0.5).xx) * 0.5) * float2(size_6)));
            if (all((mid >= (int(0)).xx))) {
                local_14 = all((mid < size_6));
            } else {
                local_14 = false;
            }
            bool _e220 = local_14;
            if (_e220) {
                float _e225 = shadow_map.Load(int3(mid, int(0))).x;
                local_15 = ((_e225 + (0.07 * lens.z)) < ((d_11 + pos_1.z) * 0.5));
            } else {
                local_15 = false;
            }
            bool _e236 = local_15;
            if (_e236) {
                continue;
            }
            float3 _e237 = sum;
            sum = (_e237 + (((path.xyz * match_depth) * attenuation) * (1.0 - smoothstep(1.0, 3.24, r2_))));
        }
    }
    float3 _e251 = sum;
    const float _e257 = media_sun(point_);
    return (min((_e251 * 0.12), (0.68).xxx) * _e257);
}

int naga_f2i32(float value) {
    return int(clamp(value, -2147483600.0, 2147483500.0));
}

float contact_visibility(float3 point_1)
{
    bool local_16 = (bool)0;
    int s = int(1);
    bool local_17 = (bool)0;
    bool local_18 = (bool)0;

    float _e4 = cascades.contact.w;
    if (!((_e4 == 0.0))) {
        float _e13 = frame.options.w;
        local_16 = (_e13 != 0.0);
    } else {
        local_16 = true;
    }
    bool _e17 = local_16;
    if (_e17) {
        return 1.0;
    }
    float4 _e21 = frame.light_direction_intensity;
    float3 l_2 = normalize(_e21.xyz);
    float _e27 = cascades.contact.z;
    int steps = naga_f2i32(_e27);
    float4 _e31 = cascades.screen;
    float2 size_7 = _e31.xy;
    float _e36 = cascades.screen.z;
    uint pitch_1 = naga_f2u32(_e36);
    float length_ = cascades.contact.x;
    float thickness_1 = cascades.contact.y;
    float jitter = frac((52.982918 * frac(dot(floor((point_1.xz * 977.0)), float2(0.06711056, 0.00583715)))));
    uint2 loop_bound_1 = uint2(4294967295u, 4294967295u);
    bool loop_init_1 = true;
    while(true) {
        if (all(loop_bound_1 == uint2(0u, 0u))) { break; }
        loop_bound_1 -= uint2(loop_bound_1.y == 0u, 1u);
        if (!loop_init_1) {
            int _e171 = s;
            s = asint(asuint(_e171) + asuint(int(1)));
        }
        loop_init_1 = false;
        int _e60 = s;
        if ((_e60 <= steps)) {
        } else {
            break;
        }
        {
            int _e63 = s;
            float3 p_38 = (point_1 + (((l_2 * length_) * (float(_e63) - jitter)) / (float(steps)).xxx));
            float4x4 _e73 = frame.view_projection;
            float4 clip_1 = mul(float4(p_38, 1.0), _e73);
            if ((clip_1.w <= 0.0)) {
                break;
            }
            float3 ndc = (clip_1.xyz / (clip_1.w).xxx);
            float2 uv_18 = ((ndc.xy * float2(0.5, -0.5)) + (0.5).xx);
            if (!(any((uv_18 < (0.0).xx)))) {
                local_17 = any((uv_18 >= (1.0).xx));
            } else {
                local_17 = true;
            }
            bool _e104 = local_17;
            if (_e104) {
                break;
            }
            uint2 px_2 = naga_f2u32((uv_18 * size_7));
            float scene = asfloat(contact_depth.Load(((px_2.y * pitch_1) + px_2.x)*4));
            float4 _e116 = cascades.eye;
            float3 toward = normalize((p_38 - _e116.xyz));
            float4x4 _e122 = frame.view_projection;
            float4 q_5 = mul(float4((p_38 - (toward * thickness_1)), 1.0), _e122);
            float window = (ndc.z - (q_5.z / max(q_5.w, 1e-6)));
            float ahead = (ndc.z - scene);
            if ((ahead > (window * 0.02))) {
                local_18 = (ahead < window);
            } else {
                local_18 = false;
            }
            bool _e144 = local_18;
            if (_e144) {
                float edge_1 = min(min(uv_18.x, (1.0 - uv_18.x)), min(uv_18.y, (1.0 - uv_18.y)));
                int _e159 = s;
                return (1.0 - (smoothstep(0.0, 0.05, edge_1) * (1.0 - (float(_e159) / float(asint(asuint(steps) + asuint(int(1))))))));
            }
        }
    }
    return 1.0;
}

float fitted_visibility(float3 point_2, float nl)
{
    float penumbra = 0.0;
    uint i_3 = 0u;
    float total = 0.0;
    uint i_4 = 0u;

    float4x4 _e4 = frame.sun;
    float4 pos_2 = mul(float4(point_2, 1.0), _e4);
    float2 uv_19 = ((pos_2.xy * float2(0.5, -0.5)) + (0.5).xx);
    int2 extent = int2(NagaDepthDimensions2D(shadow_map));
    int2 texel = naga_f2i32((uv_19 * float2(extent)));
    float bias = (0.00027 + (0.00115 * (1.0 - nl)));
    uint2 loop_bound_2 = uint2(4294967295u, 4294967295u);
    bool loop_init_2 = true;
    while(true) {
        if (all(loop_bound_2 == uint2(0u, 0u))) { break; }
        loop_bound_2 -= uint2(loop_bound_2.y == 0u, 1u);
        if (!loop_init_2) {
            uint _e59 = i_3;
            i_3 = (_e59 + 1u);
        }
        loop_init_2 = false;
        uint _e32 = i_3;
        if ((_e32 < 4u)) {
        } else {
            break;
        }
        {
            uint _e36 = i_3;
            int2 at_4 = clamp(asint(asuint(texel) + asuint(naga_f2i32((DISK[min(uint(_e36), 11u)] * 9.0)))), (int(0)).xx, asint(asuint(extent) - asuint((int(1)).xx)));
            float _e48 = penumbra;
            float _e52 = shadow_map.Load(int3(at_4, int(0))).x;
            penumbra = (_e48 + max(0.0, ((pos_2.z - _e52) - bias)));
        }
    }
    float _e61 = penumbra;
    float radius_4 = (1.35 + min(3.2, (_e61 * 11.0)));
    uint2 loop_bound_3 = uint2(4294967295u, 4294967295u);
    bool loop_init_3 = true;
    while(true) {
        if (all(loop_bound_3 == uint2(0u, 0u))) { break; }
        loop_bound_3 -= uint2(loop_bound_3.y == 0u, 1u);
        if (!loop_init_3) {
            uint _e101 = i_4;
            i_4 = (_e101 + 1u);
        }
        loop_init_3 = false;
        uint _e72 = i_4;
        if ((_e72 < 12u)) {
        } else {
            break;
        }
        {
            uint _e78 = i_4;
            int2 at_5 = clamp(naga_f2i32(((uv_19 * float2(extent)) + (DISK[min(uint(_e78), 11u)] * radius_4))), (int(0)).xx, asint(asuint(extent) - asuint((int(1)).xx)));
            float _e89 = total;
            float _e93 = shadow_map.Load(int3(at_5, int(0))).x;
            total = (_e89 + ((pos_2.z <= (_e93 + bias)) ? 1.0 : 0.0));
        }
    }
    float _e103 = total;
    return (_e103 / 12.0);
}

float2x2 shadow_rotation(float3 point_3)
{
    float4x4 _e3 = frame.view_projection;
    float4 clip_2 = mul(float4(point_3, 1.0), _e3);
    float4 _e22 = cascades.screen;
    float2 pixel_3 = floor(((((clip_2.xy / (max(clip_2.w, 1e-6)).xx) * float2(0.5, -0.5)) + (0.5).xx) * _e22.xy));
    float angle = (6.2831855 * frac((52.982918 * frac(dot(pixel_3, float2(0.06711056, 0.00583715))))));
    float2 cs = float2(cos(angle), sin(angle));
    return float2x2(float2(cs.x, cs.y), float2(-(cs.y), cs.x));
}

float cascade_sample(int i_5, float3 point_4, float nl_1, float2x2 spin)
{
    float blockers = 0.0;
    float found = 0.0;
    int k = int(0);
    float lit_2 = 0.0;
    int k_1 = int(0);

    float4x4 _e7 = cascades.matrices[i_5];
    float4 pos_3 = mul(float4(point_4, 1.0), _e7);
    float2 uv_20 = ((pos_3.xy * float2(0.5, -0.5)) + (0.5).xx);
    float texel_1 = cascades.texel[i_5];
    float span_5 = cascades.params.y;
    float res = cascades.params.z;
    float slope_1 = min((sqrt(max((1.0 - (nl_1 * nl_1)), 0.0)) / max(nl_1, 0.05)), 8.0);
    float z = (pos_3.z - ((texel_1 * (1.0 + (1.5 * slope_1))) / span_5));
    float tangent_1 = cascades.params.x;
    float _e57 = cascades.params.w;
    float search = (clamp(((tangent_1 * _e57) / texel_1), 1.5, 24.0) / res);
    float2 dims_1 = (res).xx;
    uint2 loop_bound_4 = uint2(4294967295u, 4294967295u);
    bool loop_init_4 = true;
    while(true) {
        if (all(loop_bound_4 == uint2(0u, 0u))) { break; }
        loop_bound_4 -= uint2(loop_bound_4.y == 0u, 1u);
        if (!loop_init_4) {
            int _e99 = k;
            k = asint(asuint(_e99) + asuint(int(1)));
        }
        loop_init_4 = false;
        int _e71 = k;
        if ((_e71 < int(16))) {
        } else {
            break;
        }
        {
            int _e75 = k;
            int2 at_6 = clamp(naga_f2i32(((uv_20 + (mul(POISSON[min(uint(_e75), 15u)], spin) * search)) * dims_1)), (int(0)).xx, asint(asuint(naga_f2i32(dims_1)) - asuint((int(1)).xx)));
            float d_12 = cascade_map.Load(int4(at_6, i_5, int(0))).x;
            if ((d_12 < z)) {
                float _e93 = blockers;
                blockers = (_e93 + d_12);
                float _e95 = found;
                found = (_e95 + 1.0);
            }
        }
    }
    float _e101 = found;
    if ((_e101 == 0.0)) {
        return 1.0;
    }
    float _e105 = blockers;
    float _e106 = found;
    float distance_ = ((z - (_e105 / _e106)) * span_5);
    float radius_5 = (clamp((((2.0 * tangent_1) * distance_) / texel_1), 1.0, 24.0) / res);
    uint2 loop_bound_5 = uint2(4294967295u, 4294967295u);
    bool loop_init_5 = true;
    while(true) {
        if (all(loop_bound_5 == uint2(0u, 0u))) { break; }
        loop_bound_5 -= uint2(loop_bound_5.y == 0u, 1u);
        if (!loop_init_5) {
            int _e137 = k_1;
            k_1 = asint(asuint(_e137) + asuint(int(1)));
        }
        loop_init_5 = false;
        int _e122 = k_1;
        if ((_e122 < int(16))) {
        } else {
            break;
        }
        {
            float _e125 = lit_2;
            int _e129 = k_1;
            float _e134 = cascade_map.SampleCmpLevelZero(cascade_compare, float3((uv_20 + (mul(POISSON[min(uint(_e129), 15u)], spin) * radius_5)), i_5), z);
            lit_2 = (_e125 + _e134);
        }
    }
    float _e139 = lit_2;
    return (_e139 / 16.0);
}

float cascade_visibility(float3 point_5, float nl_2)
{
    int i_6 = int(0);
    float lit_3 = (float)0;
    float start = 0.0;

    float4 _e4 = cascades.eye;
    float4 _e9 = cascades.forward;
    float depth = dot((point_5 - _e4.xyz), _e9.xyz);
    float _e15 = cascades.eye.w;
    int count = naga_f2i32(_e15);
    const float _e17 = contact_visibility(point_5);
    float _e23 = cascades.splits[asint(asuint(count) - asuint(int(1)))];
    if ((depth >= _e23)) {
        const float _e25 = fitted_visibility(point_5, nl_2);
        return (_e25 * _e17);
    }
    uint2 loop_bound_6 = uint2(4294967295u, 4294967295u);
    bool loop_init_6 = true;
    while(true) {
        if (all(loop_bound_6 == uint2(0u, 0u))) { break; }
        loop_bound_6 -= uint2(loop_bound_6.y == 0u, 1u);
        if (!loop_init_6) {
            int _e40 = i_6;
            i_6 = asint(asuint(_e40) + asuint(int(1)));
        }
        loop_init_6 = false;
        int _e29 = i_6;
        if ((_e29 < asint(asuint(count) - asuint(int(1))))) {
        } else {
            break;
        }
        {
            int _e35 = i_6;
            float _e37 = cascades.splits[_e35];
            if ((depth < _e37)) {
                break;
            }
        }
    }
    const float2x2 _e42 = shadow_rotation(point_5);
    int _e43 = i_6;
    const float _e44 = cascade_sample(_e43, point_5, nl_2, _e42);
    lit_3 = _e44;
    int _e48 = i_6;
    if ((_e48 > int(0))) {
        int _e53 = i_6;
        float _e57 = cascades.splits[asint(asuint(_e53) - asuint(int(1)))];
        start = _e57;
    }
    float _e61 = cascades.forward.w;
    int _e64 = i_6;
    float _e66 = cascades.splits[_e64];
    float _e67 = start;
    float band = (_e61 * (_e66 - _e67));
    int _e72 = i_6;
    float _e74 = cascades.splits[_e72];
    int _e78 = i_6;
    float _e80 = cascades.splits[_e78];
    float fade = ((band > 0.0) ? smoothstep((_e74 - band), _e80, depth) : 0.0);
    if ((fade > 0.0)) {
        const float _e88 = fitted_visibility(point_5, nl_2);
        int _e89 = i_6;
        const float _e94 = cascade_sample(min(asint(asuint(_e89) + asuint(int(1))), int(3)), point_5, nl_2, _e42);
        int _e95 = i_6;
        float next = ((asint(asuint(_e95) + asuint(int(1))) < count) ? _e94 : _e88);
        float _e100 = lit_3;
        lit_3 = lerp(_e100, next, fade);
    }
    float _e102 = lit_3;
    return (_e102 * _e17);
}

float visibility(float3 point_6, float nl_3)
{
    bool local_19 = (bool)0;

    const float _e2 = media_sun(point_6);
    float _e6 = frame.options.x;
    if (!((_e6 == 0.0))) {
        local_19 = (nl_3 <= 0.0);
    } else {
        local_19 = true;
    }
    bool _e15 = local_19;
    if (_e15) {
        return _e2;
    }
    float _e19 = cascades.eye.w;
    if ((_e19 > 0.0)) {
        const float _e22 = cascade_visibility(point_6, nl_3);
        return (_e22 * _e2);
    }
    const float _e24 = fitted_visibility(point_6, nl_3);
    return (_e24 * _e2);
}

float2 atlas_uv(float2 uv_2, float mode, uint2 legacy, uint2 dims)
{
    bool local_20 = (bool)0;

    uint _e7 = surface_atlas.options.x;
    if ((_e7 == 0u)) {
        return uv_2;
    }
    if ((mode >= 9.0)) {
        local_20 = (mode <= 16.0);
    } else {
        local_20 = false;
    }
    bool _e17 = local_20;
    if (_e17) {
        float2 origin = float2(((mode - 9.0) * 130.0), (float(legacy.y) + 2.0));
        return (((origin + (1.0).xx) + (frac(uv_2) * 128.0)) / float2(dims));
    }
    return (((1.0).xx + (frac(uv_2) * float2(legacy))) / float2(dims));
}

float local_shadow(LocalLight light, float3 p_6, float3 n_1, float3 l, float d_2)
{
    uint slot = (uint)0;
    bool local_21 = (bool)0;
    bool local_22 = (bool)0;
    bool local_23 = (bool)0;
    float lit_4 = 0.0;
    uint i_7 = 0u;

    if ((light.up.w < 0.0)) {
        return 1.0;
    }
    uint first_1 = naga_f2u32(light.up.w);
    uint _e16 = local_shadows.header.y;
    if ((first_1 >= _e16)) {
        return 1.0;
    }
    float nl_4 = max(dot(n_1, l), 0.0);
    float _e29 = local_shadows.slots[first_1].rect.w;
    float3 q_6 = (p_6 + (n_1 * (((1.5 * d_2) * _e29) * (1.0 - (0.5 * nl_4)))));
    slot = first_1;
    float kind = light.color.w;
    if (!((kind == 0.0))) {
        local_21 = (kind == 2.0);
    } else {
        local_21 = true;
    }
    bool _e49 = local_21;
    if (_e49) {
        float3 a_2 = (q_6 - light.position.xyz);
        float3 m_2 = abs(a_2);
        if ((m_2.x >= m_2.y)) {
            local_22 = (m_2.x >= m_2.z);
        } else {
            local_22 = false;
        }
        bool _e63 = local_22;
        if (_e63) {
            uint _e64 = slot;
            slot = (_e64 + ((a_2.x > 0.0) ? 0u : 1u));
        } else {
            if ((m_2.y >= m_2.z)) {
                uint _e75 = slot;
                slot = (_e75 + ((a_2.y > 0.0) ? 2u : 3u));
            } else {
                uint _e83 = slot;
                slot = (_e83 + ((a_2.z > 0.0) ? 4u : 5u));
            }
        }
    }
    uint _e91 = slot;
    uint _e95 = local_shadows.header.y;
    if ((_e91 >= _e95)) {
        return 1.0;
    }
    uint _e100 = slot;
    ShadowSlot s_17 = local_shadows.slots[_e100];
    float4 clip_3 = mul(float4(q_6, 1.0), s_17.matrix_);
    if ((clip_3.w <= 0.0)) {
        return 1.0;
    }
    float3 ndc_1 = (clip_3.xyz / (clip_3.w).xxx);
    if (!((ndc_1.z >= 1.0))) {
        local_23 = any((abs(ndc_1.xy) > (1.0).xx));
    } else {
        local_23 = true;
    }
    bool _e128 = local_23;
    if (_e128) {
        return 1.0;
    }
    float2 uv_21 = (s_17.rect.xy + (((ndc_1.xy * float2(0.5, -0.5)) + (0.5).xx) * s_17.rect.z));
    uint _e147 = local_shadows.header.z;
    float texel_2 = (1.0 / float(_e147));
    float reference = (ndc_1.z - (5e-5 + (0.0002 * (1.0 - nl_4))));
    uint _e162 = local_shadows.header.x;
    int layer_6 = int(_e162);
    uint2 loop_bound_7 = uint2(4294967295u, 4294967295u);
    bool loop_init_7 = true;
    while(true) {
        if (all(loop_bound_7 == uint2(0u, 0u))) { break; }
        loop_bound_7 -= uint2(loop_bound_7.y == 0u, 1u);
        if (!loop_init_7) {
            uint _e197 = i_7;
            i_7 = (_e197 + 1u);
        }
        loop_init_7 = false;
        uint _e168 = i_7;
        if ((_e168 < 4u)) {
        } else {
            break;
        }
        {
            uint _e171 = i_7;
            uint _e177 = i_7;
            float2 o = (float2((float((_e171 & 1u)) - 0.5), (float((_e177 >> 1u)) - 0.5)) * texel_2);
            float2 at_7 = clamp((uv_21 + o), s_17.clamp_.xy, s_17.clamp_.zw);
            float _e191 = lit_4;
            float _e194 = cascade_map.SampleCmpLevelZero(cascade_compare, float3(at_7, layer_6), reference);
            lit_4 = (_e191 + _e194);
        }
    }
    float _e199 = lit_4;
    return (_e199 * 0.25);
}

uint local_cluster(float3 p_7)
{
    float s_1 = (float)0;
    bool local_24 = (bool)0;

    uint _e4 = local_frame.flags.x;
    if ((_e4 == 0u)) {
        return NO_CLUSTER;
    }
    float4x4 _e10 = local_frame.view_projection;
    float4 clip_4 = mul(float4(p_7, 1.0), _e10);
    if ((clip_4.w <= 0.0)) {
        return NO_CLUSTER;
    }
    float2 ndc_2 = (clip_4.xy / (clip_4.w).xx);
    if (any((abs(ndc_2) >= (1.0).xx))) {
        return NO_CLUSTER;
    }
    float4 _e30 = local_frame.metric;
    float _e36 = local_frame.metric.w;
    float m_3 = (dot(_e30.xyz, p_7) + _e36);
    float near_1 = local_frame.params.x;
    float far_1 = local_frame.params.y;
    s_1 = ((m_3 - near_1) / (far_1 - near_1));
    float _e53 = local_frame.params.w;
    if ((_e53 == 0.0)) {
        if ((m_3 <= 0.0)) {
            return NO_CLUSTER;
        }
        s_1 = (log((m_3 / near_1)) / log((far_1 / near_1)));
    }
    float _e64 = s_1;
    if (!((_e64 < 0.0))) {
        float _e70 = s_1;
        local_24 = (_e70 >= 1.0);
    } else {
        local_24 = true;
    }
    bool _e74 = local_24;
    if (_e74) {
        return NO_CLUSTER;
    }
    uint4 g_2 = local_frame.grid;
    uint i_28 = min(naga_f2u32((((ndc_2.x + 1.0) * 0.5) * float(g_2.x))), (g_2.x - 1u));
    uint j_5 = min(naga_f2u32((((1.0 - ndc_2.y) * 0.5) * float(g_2.y))), (g_2.y - 1u));
    float _e105 = s_1;
    uint k_10 = min(naga_f2u32((_e105 * float(g_2.z))), (g_2.z - 1u));
    return ((((k_10 * g_2.y) + j_5) * g_2.x) + i_28);
}

float local_window(float d_3, float range)
{
    float r_11 = (d_3 / range);
    float w_4 = clamp((1.0 - (((r_11 * r_11) * r_11) * r_11)), 0.0, 1.0);
    return (w_4 * w_4);
}

typedef float3 ret_Constructarray4_float3_[4];
ret_Constructarray4_float3_ Constructarray4_float3_(float3 arg0, float3 arg1, float3 arg2, float3 arg3) {
    float3 ret[4] = { arg0, arg1, arg2, arg3 };
    return ret;
}

float local_rect_factor(LocalLight light_1, float3 p_8, float3 n_2)
{
    float3 q[4] = (float3[4])0;
    float3 f_2 = (0.0).xxx;
    uint i_8 = 0u;

    float3 c_18 = light_1.position.xyz;
    float3 r_12 = (light_1.right.xyz * light_1.axis.w);
    float3 u_1 = (light_1.up.xyz * light_1.right.w);
    q = Constructarray4_float3_(normalize((((c_18 - r_12) - u_1) - p_8)), normalize((((c_18 + r_12) - u_1) - p_8)), normalize((((c_18 + r_12) + u_1) - p_8)), normalize((((c_18 - r_12) + u_1) - p_8)));
    uint2 loop_bound_8 = uint2(4294967295u, 4294967295u);
    bool loop_init_8 = true;
    while(true) {
        if (all(loop_bound_8 == uint2(0u, 0u))) { break; }
        loop_bound_8 -= uint2(loop_bound_8.y == 0u, 1u);
        if (!loop_init_8) {
            uint _e62 = i_8;
            i_8 = (_e62 + 1u);
        }
        loop_init_8 = false;
        uint _e38 = i_8;
        if ((_e38 < 4u)) {
        } else {
            break;
        }
        {
            uint _e41 = i_8;
            float3 a_3 = q[min(uint(_e41), 3u)];
            uint _e44 = i_8;
            float3 b_3 = q[min(uint(naga_mod((_e44 + 1u), 4u)), 3u)];
            float theta = acos(clamp(dot(a_3, b_3), -1.0, 1.0));
            float3 _e56 = f_2;
            f_2 = (_e56 + (normalize(cross(a_3, b_3)) * theta));
        }
    }
    float3 _e64 = f_2;
    f_2 = (_e64 * 0.5);
    float3 _e67 = f_2;
    float3 _e69 = f_2;
    return max((dot(_e67, n_2) * sign(dot(_e69, (c_18 - p_8)))), 0.0);
}

float3 local_one(LocalLight light_2, float3 p_9, float3 n_3, float3 v_4, float3 base, float rough, float metal, bool glossy)
{
    float e = 0.0;
    float3 spec_dir = (float3)0;
    float spec_e = 0.0;
    float size_1 = 0.0;
    float3 q_1 = (float3)0;
    float radius = 0.0;
    float angular = 1.0;
    float3 specular = (float3)0;

    float3 to = (light_2.position.xyz - p_9);
    float d_13 = length(to);
    const float _e14 = local_window(d_13, light_2.position.w);
    if ((_e14 <= 0.0)) {
        return (0.0).xxx;
    }
    const float _e23 = local_shadow(light_2, p_9, n_3, (to / (max(d_13, 1e-9)).xxx), d_13);
    float w_5 = (_e14 * _e23);
    if ((w_5 <= 0.0)) {
        return (0.0).xxx;
    }
    float kind_1 = light_2.color.w;
    float3 r_13 = reflect(-(v_4), n_3);
    spec_dir = (to / (max(d_13, 1e-9)).xxx);
    if ((kind_1 == 3.0)) {
        if ((dot(light_2.axis.xyz, -(to)) <= 0.0)) {
            return (0.0).xxx;
        }
        const float _e54 = local_rect_factor(light_2, p_9, n_3);
        e = (_e54 * w_5);
        q_1 = light_2.position.xyz;
        float facing_1 = dot(r_13, light_2.axis.xyz);
        if ((facing_1 < -0.0001)) {
            float3 hit_1 = ((p_9 + (r_13 * (dot(to, light_2.axis.xyz) / facing_1))) - light_2.position.xyz);
            float3 _e73 = q_1;
            q_1 = (_e73 + ((light_2.right.xyz * clamp(dot(hit_1, light_2.right.xyz), -(light_2.axis.w), light_2.axis.w)) + (light_2.up.xyz * clamp(dot(hit_1, light_2.up.xyz), -(light_2.right.w), light_2.right.w))));
        }
        float3 _e100 = q_1;
        float dq = max(length((_e100 - p_9)), 0.0001);
        float3 _e105 = q_1;
        spec_dir = ((_e105 - p_9) / (dq).xxx);
        float area = ((4.0 * light_2.axis.w) * light_2.right.w);
        float3 _e116 = spec_dir;
        float3 _e124 = spec_dir;
        spec_e = ((((area * max(dot(-(_e116), light_2.axis.xyz), 0.0)) * max(dot(n_3, _e124), 0.0)) * w_5) / (dq * dq));
        size_1 = max(light_2.axis.w, light_2.right.w);
    } else {
        if ((kind_1 == 2.0)) {
            radius = light_2.axis.w;
        }
        float _e143 = radius;
        float dist = max(max(d_13, _e143), 0.0001);
        float3 l_3 = (to / (max(d_13, 1e-9)).xxx);
        if ((kind_1 == 1.0)) {
            float t_5 = clamp(((dot(-(l_3), light_2.axis.xyz) - light_2.axis.w) / (light_2.right.w - light_2.axis.w)), 0.0, 1.0);
            angular = (t_5 * t_5);
        }
        float _e175 = angular;
        e = (((max(dot(n_3, l_3), 0.0) * _e175) * w_5) / (dist * dist));
        float _e180 = e;
        spec_e = _e180;
        if ((kind_1 == 2.0)) {
            float3 toward_1 = ((dot(to, r_13) * r_13) - to);
            float _e186 = radius;
            spec_dir = normalize((to + (toward_1 * clamp((_e186 / max(length(toward_1), 1e-6)), 0.0, 1.0))));
            float _e197 = radius;
            size_1 = _e197;
        }
    }
    if (!(glossy)) {
        float _e202 = e;
        return ((light_2.color.xyz * base) * (_e202 / 3.1415927));
    }
    float3 _e206 = spec_dir;
    const float3 _e208 = safe_unit((_e206 + v_4));
    float nv = clamp(dot(n_3, v_4), 0.0001, 1.0);
    float3 _e213 = spec_dir;
    float nl_5 = clamp(dot(n_3, _e213), 0.0, 1.0);
    float nh = clamp(dot(n_3, _e208), 0.0, 1.0);
    float vh = clamp(dot(v_4, _e208), 0.0, 1.0);
    float3 f0_ = lerp((0.04).xxx, base, metal);
    float3 fresnel = (f0_ + (((1.0).xxx - f0_) * pow((1.0 - vh), 5.0)));
    float alpha = (rough * rough);
    float _e239 = size_1;
    float wide = clamp((alpha + (_e239 / (2.0 * max(d_13, 0.0001)))), alpha, 1.0);
    float a2_ = (wide * wide);
    float dd = (((nh * nh) * (a2_ - 1.0)) + 1.0);
    float distribution = (((a2_ / ((3.1415927 * dd) * dd)) * (alpha * alpha)) / a2_);
    float k_11 = (((rough + 1.0) * (rough + 1.0)) / 8.0);
    float smith = (0.25 / (((nv * (1.0 - k_11)) + k_11) * ((nl_5 * (1.0 - k_11)) + k_11)));
    float3 diffuse = (((((1.0).xxx - fresnel) * (1.0 - metal)) * base) / (3.1415927).xxx);
    float _e292 = spec_e;
    specular = (((distribution * smith) * fresnel) * _e292);
    if ((nl_5 <= 0.0)) {
        specular = (0.0).xxx;
    }
    float _e301 = e;
    float3 _e303 = specular;
    return (light_2.color.xyz * ((diffuse * _e301) + _e303));
}

LocalLight ConstructLocalLight(float4 arg0, float4 arg1, float4 arg2, float4 arg3, float4 arg4) {
    LocalLight ret = (LocalLight)0;
    ret.position = arg0;
    ret.color = arg1;
    ret.axis = arg2;
    ret.right = arg3;
    ret.up = arg4;
    return ret;
}

float3 local_radiance(float3 p_10, float3 n_4, float3 v_5, float3 base_1, float rough_1, float metal_1, bool glossy_1)
{
    float3 sum_1 = (0.0).xxx;
    bool local_25 = (bool)0;
    uint reached = (uint)0;
    uint i_9 = 0u;
    uint index_1 = (uint)0;

    uint count_1 = local_frame.grid.w;
    if ((count_1 == 0u)) {
        return (0.0).xxx;
    }
    const uint _e18 = local_cluster(p_10);
    uint cap = local_frame.flags.y;
    if ((_e18 != NO_CLUSTER)) {
        uint _e29 = asuint(cluster_counts.Load(_e18*4));
        local_25 = (_e29 <= cap);
    } else {
        local_25 = false;
    }
    bool listed = local_25;
    reached = count_1;
    if (listed) {
        uint _e36 = asuint(cluster_counts.Load(_e18*4));
        reached = _e36;
    }
    uint2 loop_bound_9 = uint2(4294967295u, 4294967295u);
    bool loop_init_9 = true;
    while(true) {
        if (all(loop_bound_9 == uint2(0u, 0u))) { break; }
        loop_bound_9 -= uint2(loop_bound_9.y == 0u, 1u);
        if (!loop_init_9) {
            uint _e58 = i_9;
            i_9 = (_e58 + 1u);
        }
        loop_init_9 = false;
        uint _e39 = i_9;
        uint _e40 = reached;
        if ((_e39 < _e40)) {
        } else {
            break;
        }
        {
            uint _e42 = i_9;
            index_1 = _e42;
            if (listed) {
                uint _e46 = i_9;
                uint _e49 = asuint(cluster_lights.Load(((_e18 * cap) + _e46)*4));
                index_1 = _e49;
            }
            float3 _e50 = sum_1;
            uint _e52 = index_1;
            LocalLight _e54 = ConstructLocalLight(asfloat(local_lights.Load4(_e52*80+0)), asfloat(local_lights.Load4(_e52*80+16)), asfloat(local_lights.Load4(_e52*80+32)), asfloat(local_lights.Load4(_e52*80+48)), asfloat(local_lights.Load4(_e52*80+64)));
            const float3 _e55 = local_one(_e54, p_10, n_4, v_5, base_1, rough_1, metal_1, glossy_1);
            sum_1 = (_e50 + _e55);
        }
    }
    float3 _e60 = sum_1;
    float _e64 = local_frame.params.z;
    return (_e60 * _e64);
}

float ambient_visibility(float4 clip_)
{
    float _e4 = asfloat(screen_occlusion.Load(8+0));
    if ((_e4 == 0.0)) {
        return 1.0;
    }
    float4 _e10 = asfloat(screen_occlusion.Load4(0));
    uint2 size_8 = naga_f2u32(_e10.xy);
    uint2 px_3 = min(naga_f2u32(clip_.xy), (size_8 - (1u).xx));
    float _e27 = asfloat(screen_occlusion.Load(((px_3.y * size_8.x) + px_3.x)*4+16));
    return _e27;
}

float3 diffuse_occlusion(float visible, float3 albedo)
{
    if ((visible >= 1.0)) {
        return (1.0).xxx;
    }
    float3 a_4 = ((2.0404 * albedo) - (0.3324).xxx);
    float3 b_4 = ((-4.7951 * albedo) + (0.6417).xxx);
    float3 c_19 = ((2.7552 * albedo) + (0.6903).xxx);
    return clamp(max((visible).xxx, (((((visible * a_4) + b_4) * visible) + c_19) * visible)), (0.0).xxx, (1.0).xxx);
}

float specular_occlusion(float visible_1, float n_v, float roughness)
{
    if ((visible_1 >= 1.0)) {
        return 1.0;
    }
    return clamp(((pow((clamp(n_v, 0.0, 1.0) + visible_1), exp2((((-16.0 * roughness) * roughness) - 1.0))) - 1.0) + visible_1), 0.0, 1.0);
}

float noise2_(float2 p_11)
{
    float3 a_5 = frac((float3(p_11.xyx) * float3(0.1031, 0.103, 0.0973)));
    float3 b_5 = (a_5 + (dot(a_5, (a_5.yzx + (33.33).xxx))).xxx);
    return frac(((b_5.x + b_5.y) * b_5.z));
}

float3 relief(float2 uv_3, float2 footprint, float2 rate)
{
    float2 span_6 = (footprint * rate);
    float weight_1 = (1.0 - smoothstep(0.33, 1.0, max(span_6.x, span_6.y)));
    if ((weight_1 == 0.0)) {
        return (0.0).xxx;
    }
    float2 p_39 = (uv_3 * rate);
    float2 a_6 = floor(p_39);
    float2 f_4 = frac(p_39);
    float2 t_6 = ((f_4 * f_4) * ((3.0).xx - (2.0 * f_4)));
    float2 dt = ((6.0 * f_4) * ((1.0).xx - f_4));
    const float _e32 = noise2_(a_6);
    const float _e37 = noise2_((a_6 + float2(1.0, 0.0)));
    const float _e42 = noise2_((a_6 + float2(0.0, 1.0)));
    const float _e46 = noise2_((a_6 + (1.0).xx));
    float lo = lerp(_e32, _e37, t_6.x);
    float hi = lerp(_e42, _e46, t_6.x);
    float2 grad = (float2(lerp((_e37 - _e32), (_e46 - _e42), t_6.y), (hi - lo)) * dt);
    return (float3((lerp(lo, hi, t_6.y) - 0.5), grad) * weight_1);
}

float3 oblique(float2 uv_4, float2 footprint_1, float2 rate_1)
{
    float2x2 turn = float2x2(float2(0.8, 0.6), float2(-0.6, 0.8));
    float2 span_7 = ((footprint_1 * 0.8) + (footprint_1.yx * 0.6));
    const float3 _e17 = relief(mul(uv_4, turn), span_7, rate_1);
    return float3(_e17.x, mul(_e17.yz, transpose(turn)));
}

FinishSample ConstructFinishSample(float3 arg0, float2 arg1, float arg2) {
    FinishSample ret = (FinishSample)0;
    ret.tint = arg0;
    ret.slope = arg1;
    ret.rough_delta = arg2;
    return ret;
}

FinishSample pattern(float2 uv_5, float2 footprint_2, float mode_1, float metal_2, float3 color_5)
{
    if ((mode_1 == 0.0)) {
        if ((metal_2 < 0.55)) {
            const FinishSample finishsample = ConstructFinishSample((1.0).xxx, (0.0).xx, 0.0);
            return finishsample;
        }
        const float3 _e18 = oblique(uv_5, footprint_2, float2(9.0, 8.0));
        const float3 _e22 = relief(uv_5, footprint_2, float2(22.0, 15.0));
        const float3 _e26 = relief(uv_5, footprint_2, float2(76.0, 3.0));
        const float3 _e30 = relief(uv_5, footprint_2, float2(291.0, 12.0));
        float oxide = smoothstep(0.045, 0.56, ((_e18.x + (_e22.x * 0.67)) + (_e26.x * 0.21)));
        float line_ = ((_e26.x * 0.24) + (_e30.x * 0.23));
        float scratch = smoothstep(0.22, 0.42, (_e26.x + (_e30.x * 0.43)));
        float sheen_1 = (((1.0 + line_) + (_e18.x * 0.14)) - (0.21 * scratch));
        float2 slope_2 = (float2(((0.048 * _e26.y) + (0.026 * _e30.y)), (0.005 * _e26.z)) - (_e22.yz * 0.009));
        const FinishSample finishsample_1 = ConstructFinishSample(((sheen_1).xxx - (float3(0.07, 0.16, 0.23) * oxide)), slope_2, ((((0.086 * oxide) + (0.09 * scratch)) - (0.4 * line_)) - 0.034));
        return finishsample_1;
    }
    if ((mode_1 == 1.0)) {
        float q_7 = ((uv_5.x * 4.0) + 0.5);
        float plank = floor(q_7);
        const float _e110 = noise2_(float2(plank, 5.3));
        float board = ((uv_5.y * 0.43) + (0.74 * _e110));
        const float _e119 = noise2_(float2(plank, floor(board)));
        float fade_1 = (1.0 - smoothstep(0.025, 0.077, footprint_2.x));
        float2 local_107 = (uv_5 + float2((27.5 * _e119), (9.3 * _e110)));
        float along = ((uv_5.y * 0.57) + _e110);
        float2 knot_id = float2(plank, floor(along));
        const float _e141 = noise2_(knot_id);
        const float _e152 = noise2_((knot_id + float2(3.0, 19.0)));
        float2 delta_2 = float2(((frac(q_7) - 0.3) - (0.4 * _e141)), (((frac(along) - 0.25) - (0.5 * _e152)) * 3.6));
        float radius_6 = length(delta_2);
        const float _e163 = noise2_((knot_id + (0.9).xx));
        float live = smoothstep(0.52, 0.94, _e163);
        float knot = ((1.0 - smoothstep(0.02, 0.18, radius_6)) * live);
        const float3 _e176 = relief(local_107, footprint_2, float2(4.4, 1.3));
        float curl = ((delta_2.x * live) * (1.0 - smoothstep(0.05, 0.29, radius_6)));
        float warp = (((0.05 * _e176.x) + (0.007 * sin(((3.1 * uv_5.y) + (_e110 * 6.0))))) + (0.183 * curl));
        float2 fibre_uv = (local_107 + float2(warp, 0.0));
        float2 fibre_span = float2((footprint_2.x + (footprint_2.y * 0.07)), footprint_2.y);
        float cut = ((((frac(q_7) * 0.25) - 0.13) + warp) + (0.19 * (_e119 - 0.5)));
        float cross_section = length(float2(cut, (0.031 + (0.052 * _e110))));
        const float3 _e231 = relief(fibre_uv, fibre_span, float2(42.0, 3.8));
        const float3 _e235 = relief(fibre_uv, fibre_span, float2(105.0, 16.0));
        const float3 _e239 = relief(fibre_uv, fibre_span, float2(236.0, 44.0));
        float phase = (((cross_section * 256.0) + (1.35 * _e231.x)) + (_e110 * 22.0));
        float weight_2 = (1.0 - smoothstep(0.004, 0.015, fibre_span.x));
        float late = smoothstep(-0.46, 0.94, sin(phase));
        float rings = ((late - 0.44) * weight_2);
        const float3 _e265 = relief(local_107, footprint_2, float2(26.0, 9.3));
        const float3 _e269 = relief(local_107, footprint_2, float2(72.0, 116.0));
        float flake = smoothstep(0.13, 0.49, ((_e231.x + (0.42 * _e235.x)) + (0.3 * _e265.x)));
        float furrow = smoothstep(0.16, 0.47, ((_e235.x + (0.31 * _e231.x)) + (0.28 * _e239.x)));
        float2 pos_4 = (frac(float2(q_7, board)) - (0.5).xx);
        float2 edge_2 = ((0.5).xx - abs(pos_4));
        float2 dist_1 = (edge_2 / float2(4.0, 0.43));
        float2 width_1 = clamp((footprint_2 * 0.5), (0.0007).xx, (0.017).xx);
        float2 seam = ((1.0).xx - smoothstep(((0.0029).xx - width_1), ((0.0051).xx + width_1), dist_1));
        float joint = (max(seam.x, seam.y) * fade_1);
        float2 rim = (((1.0).xx - smoothstep((0.003).xx, ((0.012).xx + width_1), dist_1)) * ((1.0).xx - seam));
        float2 nd = ((dist_1 - float2(0.042, 0.061)) * ((pos_4 > (0.0).xx) ? (1.0).xx : (-1.0).xx));
        float nail = length(nd);
        float pix = min(0.01, (max(footprint_2.x, footprint_2.y) * 0.42));
        float pin = ((1.0 - smoothstep((0.005 - pix), (0.009 + pix), nail)) * fade_1);
        float head = ((1.0 - smoothstep((0.002 - pix), (0.006 + pix), nail)) * weight_2);
        float age = smoothstep(0.25, 0.94, (((0.24 + (0.52 * _e119)) + (0.58 * _e265.x)) + (0.35 * _e231.x)));
        float3 hue_1 = lerp(float3(0.98, 0.91, 0.76), float3(0.86, 1.3, 1.96), age);
        float value_1 = (((((((((0.77 + (0.42 * (_e110 - 0.5))) + (0.34 * _e119)) + (0.28 * _e176.x)) + (0.31 * _e265.x)) - (0.21 * rings)) - (0.27 * _e231.x)) - (0.44 * _e235.x)) - (0.52 * _e239.x)) - (0.29 * _e269.x));
        float depth_1 = (((1.0 - ((0.76 * knot) * fade_1)) * (1.0 - (0.84 * joint))) * (1.0 - (0.84 * pin)));
        float grain = max(0.055, (value_1 * ((1.0 - (0.34 * furrow)) - (0.19 * flake))));
        float3 tint_6 = (((hue_1 * grain) * depth_1) + (float3(0.13, 0.29, 0.54) * head));
        float2 facets = float2((((0.091 * _e235.y) + (0.051 * _e231.y)) + (0.04 * _e239.y)), ((0.015 * _e235.z) + (0.018 * _e239.z)));
        float2 slope_3 = (((((facets * (1.0 + (0.51 * flake))) + (_e269.yz * 0.047)) + (((sign(pos_4) * rim) * 0.41) * fade_1)) + ((nd * pin) * 37.0)) + float2(((((0.048 * cos(phase)) * weight_2) * cut) / cross_section), 0.0));
        float rough_3 = ((((((-0.038 + (0.192 * age)) + (0.11 * _e269.x)) + (0.17 * joint)) + (0.12 * knot)) + (0.11 * flake)) - (0.31 * head));
        float2 tex = ((uv_5 * 1.25) + float2((0.75 * _e110), (0.33 * _e119)));
        float lod = clamp(log2(max(1.0, (1280.0 * max(footprint_2.x, footprint_2.y)))), 0.0, 10.0);
        float4 scan = measured.SampleLevel(albedo_sampler, float3(tex, int(2)), lod);
        float4 norm = measured.SampleLevel(albedo_sampler, float3(tex, int(3)), lod);
        float3 wood = clamp(((scan.xyz * scan.xyz) / float3(0.45, 0.192, 0.075)), (0.15).xxx, (2.4).xxx);
        float3 grain_color = (lerp((1.0).xxx, wood, 0.79) * (0.87 + (0.26 * norm.w)));
        const FinishSample finishsample_2 = ConstructFinishSample((tint_6 * grain_color), ((slope_3 * 0.76) + (((norm.xy * 2.0) - (1.0).xx) * float2(0.86, -0.86))), ((rough_3 * 0.65) + (0.61 * (scan.w - 0.57))));
        return finishsample_2;
    }
    if ((mode_1 == 2.0)) {
        const float _e614 = noise2_(floor(uv_5));
        float2 local_108 = (uv_5 + float2((_e614 * 28.7), (_e614 * 59.1)));
        const float3 _e624 = relief(local_108, footprint_2, float2(2.4, 6.1));
        const float3 _e632 = oblique((local_108 + (0.042 * _e624.yz)), footprint_2, float2(6.0, 21.0));
        float2 warp_1 = (local_108 + (0.008 * _e632.yz));
        const float3 _e640 = relief(warp_1, footprint_2, float2(24.0, 56.0));
        const float3 _e648 = oblique((warp_1 + (0.004 * _e640.yz)), footprint_2, float2(82.0, 104.0));
        const float3 _e651 = relief(local_108, footprint_2, (183.0).xx);
        float cavities = ((_e648.x + (0.44 * _e640.x)) + (0.35 * _e651.x));
        float pores_1 = smoothstep(0.21, 0.47, cavities);
        float band_1 = (((_e624.x + (0.34 * _e632.x)) + (0.22 * _e640.x)) + (0.09 * _e648.x));
        float vein = (1.0 - smoothstep(0.006, (0.048 + min(0.14, (length(footprint_2) * 2.1))), abs((0.2 + band_1))));
        float layer_7 = smoothstep(-0.28, 0.36, band_1);
        float2 edge_3 = (frac(uv_5) - (0.5).xx);
        float2 width_2 = clamp((0.5 * footprint_2), (0.002).xx, (0.025).xx);
        float2 fade_2 = ((1.0).xx - smoothstep((0.014).xx, (0.09).xx, footprint_2));
        float2 cut_1 = (abs(edge_3) + (((0.003 * _e640.x) + (0.007 * pores_1))).xx);
        float2 mortar = (smoothstep(((0.489).xx - width_2), ((0.495).xx + width_2), cut_1) * fade_2);
        float joint_1 = max(mortar.x, mortar.y);
        float2 bevel = ((smoothstep(((0.476).xx - width_2), (0.492).xx, cut_1) * fade_2) * ((1.0).xx - mortar));
        float2 slope_4 = ((((((sign(edge_3) * bevel) * 0.32) - (_e632.yz * 0.017)) - (_e640.yz * 0.042)) + (_e648.yz * (0.059 + (0.138 * pores_1)))) + (_e651.yz * 0.041));
        float value_2 = ((((((((0.72 + (0.29 * _e614)) + (0.17 * _e624.x)) + (0.22 * _e632.x)) + (0.21 * _e640.x)) + (0.29 * _e648.x)) + (0.41 * _e651.x)) - (0.41 * pores_1)) - (0.095 * vein));
        float3 hue_2 = lerp(float3(0.95, 0.99, 1.09), float3(1.05, 0.98, 0.86), layer_7);
        const FinishSample finishsample_3 = ConstructFinishSample(lerp((hue_2 * max(0.07, value_2)), ((0.22 + (0.16 * _e640.x))).xxx, joint_1), slope_4, (((((0.13 * _e624.x) + (0.12 * _e648.x)) + (0.12 * pores_1)) + (0.13 * joint_1)) - (0.1 * vein)));
        return finishsample_3;
    }
    if ((mode_1 == 3.0)) {
        const float3 _e837 = relief(uv_5, footprint_2, (1.6).xx);
        const float3 _e841 = oblique(uv_5, footprint_2, float2(17.0, 21.0));
        const float3 _e845 = relief(uv_5, footprint_2, float2(49.0, 31.0));
        const float3 _e853 = oblique((uv_5 + (_e841.yz * 0.004)), footprint_2, float2(64.0, 78.0));
        const float3 _e863 = relief((uv_5 + (float2(_e841.x, _e845.x) * 0.004)), footprint_2, float2(164.0, 147.0));
        float mineral = (1.0 - smoothstep(0.01, 0.1, (color_5.y - color_5.x)));
        float _e875 = frame.season.y;
        float _e881 = frame.solar.w;
        float dry = (((_e881 > 0.0) ? (1.0 - _e875) : 0.42) * mineral);
        const float3 _e890 = relief(uv_5, footprint_2, float2(0.75, 1.3));
        float phase_1 = (((dot(uv_5, float2(8.0, 31.0)) + (4.0 * _e837.x)) + (0.52 * _e841.x)) + (6.1 * _e890.x));
        float ripple_1 = ((dry * (1.0 - smoothstep(0.026, 0.1, footprint_2.y))) * (0.67 + (0.59 * _e890.x)));
        float ridge = ((sin(phase_1) + (0.28 * sin((2.0 * phase_1)))) * ripple_1);
        float2 cell_1 = ((uv_5 * 17.0) + (_e837.yz * 0.81));
        const float _e939 = noise2_((floor(cell_1) + float2(29.0, 57.0)));
        const float _e944 = noise2_((floor(cell_1) + (7.1).xx));
        const float _e949 = noise2_((floor(cell_1) - (2.3).xx));
        float2 drift = (float2(_e944, _e949) - (0.5).xx);
        float2 stone = ((frac(cell_1) - (0.5).xx) + (drift * 0.52));
        float radius_7 = length((stone * float2(1.0, (1.24 + (0.33 * _e841.x)))));
        float close = (1.0 - smoothstep(0.005, 0.02, max(footprint_2.x, footprint_2.y)));
        float chip = ((((1.0 - smoothstep(0.055, 0.22, radius_7)) * smoothstep(0.73, 0.975, _e939)) * mineral) * close);
        float dark_1 = smoothstep(0.18, 0.54, (_e853.x + (0.4 * _e841.x)));
        float value_3 = ((((((((0.86 + (0.3 * _e837.x)) + (0.28 * _e841.x)) + (0.34 * _e845.x)) + (0.45 * _e853.x)) + (0.75 * _e863.x)) + (0.18 * ridge)) - (0.48 * chip)) - (0.31 * dark_1));
        float3 tint_7 = lerp((1.0).xxx, float3(1.34, 1.08, 0.77), dry);
        float2 slope_5 = (((((-0.081 * _e841.yz) - (0.093 * _e853.yz)) - (0.11 * _e863.yz)) + ((stone * chip) * 2.7)) - ((float2(0.055, 0.203) * (cos(phase_1) + (0.5 * cos((2.0 * phase_1))))) * ripple_1));
        const FinishSample finishsample_4 = ConstructFinishSample((tint_7 * max(0.072, value_3)), slope_5, (((0.094 * _e841.x) + (0.052 * dry)) - (0.16 * chip)));
        return finishsample_4;
    }
    if ((mode_1 == 4.0)) {
        float wave_2 = (sin(((uv_5.x * 10.0) + sin((uv_5.y * 8.0)))) + cos(((uv_5.y * 12.0) + cos((uv_5.x * 6.0)))));
        const FinishSample finishsample_5 = ConstructFinishSample((((0.78 + (0.14 * wave_2)) + (0.3 * smoothstep(1.6, 2.0, wave_2)))).xxx, (0.0).xx, 0.0);
        return finishsample_5;
    }
    uint4 _e1113 = surface_atlas.legacy;
    const float2 _e1117 = atlas_uv(uv_5, mode_1, _e1113.xy, NagaDimensions2D(albedo_map));
    float4 _e1121 = albedo_map.SampleLevel(albedo_sampler, _e1117, 0.0);
    const FinishSample finishsample_6 = ConstructFinishSample(_e1121.xyz, (0.0).xx, 0.0);
    return finishsample_6;
}

float smooth_noise(float2 p_12)
{
    float2 a_7 = floor(p_12);
    float2 b_6 = smoothstep((0.0).xx, (1.0).xx, frac(p_12));
    const float _e8 = noise2_(a_7);
    const float _e13 = noise2_((a_7 + float2(1.0, 0.0)));
    const float _e20 = noise2_((a_7 + float2(0.0, 1.0)));
    const float _e24 = noise2_((a_7 + (1.0).xx));
    return lerp(lerp(_e8, _e13, b_6.x), lerp(_e20, _e24, b_6.x), b_6.y);
}

float daylight()
{
    float _e3 = frame.solar.y;
    float _e14 = frame.air.w;
    float _e21 = frame.solar.w;
    return ((_e21 > 0.0) ? ((0.065 + (0.935 * smoothstep(-0.19, 0.26, _e3))) + (0.52 * _e14)) : 1.0);
}

float3 vegetation()
{
    float3 hue = (1.0).xxx;

    float _e6 = frame.season.x;
    if ((_e6 == 0.0)) {
        hue = float3(0.91, 1.17, 0.87);
    }
    float _e16 = frame.season.x;
    if ((_e16 == 2.0)) {
        hue = float3(2.9, 0.58, 0.28);
    }
    float _e26 = frame.season.x;
    if ((_e26 == 3.0)) {
        hue = float3(0.74, 0.59, 0.95);
    }
    float3 _e37 = hue;
    float _e41 = frame.season.y;
    return lerp(float3(2.3, 0.79, 0.34), _e37, smoothstep(0.0, 0.4, _e41));
}

float3 starlight(float3 dir)
{
    float2 uv_22 = (dir.xz / ((1.0 + abs(dir.y))).xx);
    float2 cell_2 = (uv_22 * 108.0);
    float2 id = floor(cell_2);
    const float _e11 = noise2_(id);
    const float _e15 = noise2_((id + (9.7).xx));
    const float _e19 = noise2_((id - (7.1).xx));
    float2 offset_1 = ((float2(_e15, _e19) * 0.72) + (0.14).xx);
    float2 delta_3 = (frac(cell_2) - offset_1);
    float d2_ = dot(delta_3, delta_3);
    float point_10 = (exp((-(d2_) * 410.0)) + (0.085 * exp((-(d2_) * 49.0))));
    float _e43 = frame.weather.x;
    float flicker = (0.86 + (0.14 * sin(((_e43 * 1.6) + (_e11 * 300.0)))));
    const float _e65 = noise2_((id + (2.0).xx));
    float3 color_8 = lerp(float3(0.55, 0.75, 1.0), float3(1.0, 0.86, 0.56), _e65);
    const float _e69 = smooth_noise((uv_22 * 16.0));
    const float _e74 = smooth_noise((uv_22 * 68.0));
    float dust = ((_e69 * 0.7) + (_e74 * 0.3));
    float band_2 = (((dir.x + (0.58 * dir.y)) + (0.13 * dir.z)) + (0.16 * (dust - 0.5)));
    return ((((color_8 * point_10) * pow(_e11, 7.0)) * flicker) + (((float3(0.055, 0.067, 0.12) * exp(((-(band_2) * band_2) * 40.0))) * dust) * dust));
}

float phase_fraction()
{
    float _e3 = frame.lunar.w;
    return (0.5 - (0.5 * cos((_e3 * 0.7853982))));
}

float3 moon_disc(float3 dir_1)
{
    float3 rgb = (float3)0;

    float4 _e3 = frame.lunar;
    float3 moon = _e3.xyz;
    float cosine = clamp(dot(dir_1, moon), 0.0, 1.0);
    const float _e9 = phase_fraction();
    float glow_1 = (_e9 * ((0.15 * pow(cosine, 75.0)) + (0.34 * pow(cosine, 420.0))));
    rgb = (float3(0.44, 0.68, 1.0) * glow_1);
    if ((cosine > 0.996)) {
        const float3 _e33 = safe_unit(cross(moon, float3(0.0, 1.0, 0.0)));
        float2 uv_23 = (float2(dot(dir_1, _e33), dot(dir_1, cross(_e33, moon))) / (0.052).xx);
        float r2_1 = dot(uv_23, uv_23);
        float z_1 = sqrt(max(0.0, (1.0 - r2_1)));
        float _e50 = frame.lunar.w;
        float phase_2 = (_e50 * 0.7853982);
        float incidence = ((uv_23.x * sin(phase_2)) - (z_1 * cos(phase_2)));
        const float _e61 = smooth_noise((uv_23 * 3.4));
        const float _e66 = smooth_noise((uv_23 * 11.0));
        const float _e72 = smooth_noise((uv_23 * 36.0));
        float detail = (((0.53 * _e61) + (0.28 * _e66)) + (0.19 * _e72));
        float maria = lerp(0.48, 1.0, smoothstep(0.31, 0.6, detail));
        float lit_8 = (smoothstep(-0.02, 0.02, incidence) * (0.71 + (0.36 * max(0.0, incidence))));
        float3 _e92 = rgb;
        rgb = lerp(_e92, ((float3(0.84, 0.92, 1.0) * maria) * (0.018 + lit_8)), (1.0 - smoothstep(0.95, 1.05, r2_1)));
    }
    float3 _e107 = rgb;
    return (_e107 * smoothstep(-0.05, 0.09, moon.y));
}

float3 atmosphere(float3 dir_2, bool discs, float3 sun, float px)
{
    float3 sky = (float3)0;
    bool local_26 = (bool)0;
    float2 q_2 = (float2)0;
    float span = (float)0;
    float2 offset = (float2)0;
    float thickness = 0.5;
    float glare = 0.0;
    float gain = 0.46;
    int i_10 = int(0);

    float t_7 = frame.weather.x;
    float h_3 = max(0.0, dir_2.y);
    float dot_s = clamp(dot(dir_2, sun), 0.0, 1.0);
    float _e22 = frame.solar.w;
    float day = ((_e22 > 0.0) ? smoothstep(-0.19, 0.27, sun.y) : 1.0);
    float low = (1.0 - smoothstep(0.0, 0.48, abs(sun.y)));
    float dusk = (low * smoothstep(-0.34, 0.02, sun.y));
    float horizon = exp((-(h_3) * 5.7));
    float warm = (pow(dot_s, 5.0) * dusk);
    float _e57 = frame.season.w;
    float3 haze = lerp(float3(0.72, 0.84, 0.94), float3(1.0, 0.5, 0.18), max(low, (_e57 * 0.52)));
    float3 blue = lerp(float3(0.039, 0.17, 0.47), float3(0.092, 0.124, 0.184), low);
    float3 night = (float3(0.002, 0.005, 0.021) + (float3(0.018, 0.054, 0.11) * horizon));
    sky = lerp(night, lerp(blue, haze, horizon), day);
    float3 _e84 = sky;
    sky = (_e84 + (((float3(1.0, 0.38, 0.056) * warm) * exp((-(h_3) * 2.7))) + ((float3(0.14, 0.06, 0.035) * horizon) * dusk)));
    float _e106 = frame.optics.y;
    if ((_e106 > 0.0)) {
        local_26 = (day < 1.0);
    } else {
        local_26 = false;
    }
    bool _e114 = local_26;
    if (_e114) {
        float3 _e115 = sky;
        const float3 _e116 = starlight(dir_2);
        float _e120 = frame.weather.y;
        sky = (_e115 + (((_e116 * (1.0 - _e120)) * (1.0 - day)) * smoothstep(0.07, 0.29, h_3)));
    }
    float3 gold = lerp(float3(1.0, 0.96, 0.88), float3(1.0, 0.48, 0.09), low);
    float halo = pow(dot_s, 34.0);
    float3 _e143 = sky;
    sky = (_e143 + ((gold * day) * ((halo * 0.36) + (pow(dot_s, 196.0) * 0.315))));
    if (discs) {
        float disc = ((0.37 * pow(dot_s, 970.0)) + (5.0 * (1.0 - smoothstep((0.015 - px), (0.015 + px), length((dir_2 - sun))))));
        float3 _e170 = sky;
        sky = (_e170 + ((gold * disc) * smoothstep(-0.05, 0.05, sun.y)));
        float3 _e178 = sky;
        const float3 _e179 = moon_disc(dir_2);
        sky = (_e178 + (_e179 * (1.0 - day)));
    }
    float height_8 = sqrt(((h_3 * h_3) + 0.032));
    float2 uv_24 = (dir_2.xz / (height_8).xx);
    float wet_1 = frame.weather.y;
    float _e202 = frame.weather.z;
    float _e206 = frame.vortex.w;
    q_2 = ((uv_24 * float2(1.62, 1.52)) - ((float2(_e202, _e206) * t_7) * 0.0065));
    span = ((px * 1.23) / (height_8 * height_8));
    float2x2 roll = float2x2(float2(0.8, 0.6), float2(-0.6, 0.8));
    offset = (sun.xz * 0.26);
    uint2 loop_bound_10 = uint2(4294967295u, 4294967295u);
    bool loop_init_10 = true;
    while(true) {
        if (all(loop_bound_10 == uint2(0u, 0u))) { break; }
        loop_bound_10 -= uint2(loop_bound_10.y == 0u, 1u);
        if (!loop_init_10) {
            int _e275 = i_10;
            i_10 = asint(asuint(_e275) + asuint(int(1)));
        }
        loop_init_10 = false;
        int _e237 = i_10;
        if ((_e237 < int(6))) {
        } else {
            break;
        }
        {
            float2 _e240 = q_2;
            float _e241 = span;
            const float3 _e245 = relief(_e240, (_e241).xx, (1.0).xx);
            float _e246 = thickness;
            float _e247 = gain;
            thickness = (_e246 + (_e247 * _e245.x));
            float _e251 = glare;
            float _e252 = gain;
            float2 _e254 = offset;
            glare = (_e251 - (_e252 * dot(_e245.yz, _e254)));
            float2 _e258 = offset;
            offset = mul(_e258, roll);
            float2 _e260 = q_2;
            q_2 = ((mul(_e260, roll) * 2.19) + float2(27.4, 11.3));
            float _e268 = gain;
            gain = (_e268 * 0.623);
            float _e271 = span;
            span = (_e271 * 2.19);
        }
    }
    float _e280 = frame.vortex.z;
    if ((_e280 > 0.0)) {
        float4 _e285 = frame.camera_position_specular;
        float4 _e292 = frame.vortex;
        float2 d_14 = ((_e285.xz + (5.0 * uv_24)) - _e292.xy);
        float r_14 = length(d_14);
        float _e309 = thickness;
        float band_3 = cos(((((4.0 * atan2(d_14.y, (d_14.x + 1e-5))) - (r_14 * 0.87)) - (t_7 * 2.7)) + (_e309 * 3.0)));
        float _e321 = thickness;
        thickness = (smoothstep(1.2, 4.0, r_14) * ((0.48 + (0.27 * band_3)) + (_e321 * 0.35)));
    }
    float _e330 = thickness;
    float _e336 = frame.season.w;
    float cover = (smoothstep((0.49 - (0.4 * wet_1)), 0.645, _e330) * (1.0 - (0.83 * _e336)));
    float _e342 = thickness;
    float _e343 = glare;
    float rim_1 = ((1.0 - smoothstep(0.44, 0.78, (_e342 - (0.85 * _e343)))) * (1.0 - wet_1));
    float3 shade_2 = lerp(float3(0.42, 0.55, 0.7), float3(0.27, 0.215, 0.25), low);
    float3 lit_9 = (lerp(shade_2, (gold * 1.4), rim_1) + (((gold * (warm + halo)) * rim_1) * 0.77));
    const float _e382 = daylight();
    float _e385 = thickness;
    float3 grey = (lerp(lerp(float3(0.021, 0.039, 0.079), lit_9, day), (float3(0.13, 0.17, 0.24) * _e382), wet_1) * (1.24 - (_e385 * 0.58)));
    float3 _e391 = sky;
    float _e395 = frame.air.z;
    sky = lerp((_e391 * (1.0 - (0.61 * _e395))), grey, (cover * (0.62 + (0.34 * max(wet_1, day)))));
    float3 _e408 = sky;
    float _e416 = frame.air.w;
    float _e422 = frame.strike.w;
    sky = (_e408 + ((float3(0.48, 0.59, 1.0) * ((0.048 * _e416) + (0.21 * _e422))) * cover));
    float3 _e429 = sky;
    return _e429;
}

float2 ridge_uv(float2 axis, float layer)
{
    return ((axis * (8.1 - (layer * 1.55))) + float2(((layer * 7.9) + 3.1), (layer * 1.8)));
}

float ridge_height(float3 dir_3, float layer_1)
{
    const float2 _e9 = ridge_uv((dir_3.xz / (max(length(dir_3.xz), 0.001)).xx), layer_1);
    const float _e14 = smooth_noise(_e9);
    const float _e20 = smooth_noise((_e9 * 3.1));
    const float _e26 = smooth_noise((_e9 * 11.3));
    const float _e32 = smooth_noise((_e9 * 35.7));
    return (((((0.005 + (0.042 * layer_1)) + (0.074 * _e14)) + (0.034 * _e20)) + (0.013 * _e26)) + (0.005 * _e32));
}

float3 landscape_color(float3 dir_4, bool discs_1)
{
    float3 sky_1 = (0.0).xxx;
    float remaining = 1.0;
    int i_11 = int(0);
    bool local_27 = (bool)0;
    float3 meadow = (float3)0;

    float4 _e4 = frame.light_direction_intensity;
    const float3 _e6 = safe_unit(_e4.xyz);
    float4 _e9 = frame.solar;
    float _e14 = frame.solar.w;
    float3 sun_1 = ((_e14 > 0.0) ? _e9.xyz : _e6);
    float _e21 = frame.viewport.y;
    float px_4 = (1.0 / max(128.0, _e21));
    float2 axis_2 = (dir_4.xz / (max(length(dir_4.xz), 0.001)).xx);
    float2 east = float2(-(axis_2.y), axis_2.x);
    if ((dir_4.y < 0.32)) {
        uint2 loop_bound_11 = uint2(4294967295u, 4294967295u);
        bool loop_init_11 = true;
        while(true) {
            if (all(loop_bound_11 == uint2(0u, 0u))) { break; }
            loop_bound_11 -= uint2(loop_bound_11.y == 0u, 1u);
            if (!loop_init_11) {
                int _e336 = i_11;
                i_11 = asint(asuint(_e336) + asuint(int(1)));
            }
            loop_init_11 = false;
            int _e47 = i_11;
            if ((_e47 < int(3))) {
            } else {
                break;
            }
            {
                int _e50 = i_11;
                float layer_8 = float(_e50);
                const float _e52 = ridge_height(dir_4, layer_8);
                float depth_2 = (_e52 - dir_4.y);
                float alpha_1 = smoothstep((-(px_4) * 1.2), (px_4 * 1.2), depth_2);
                if ((alpha_1 == 0.0)) {
                    continue;
                }
                const float2 _e63 = ridge_uv(axis_2, layer_8);
                const float _e72 = smooth_noise((_e63 * 1.4));
                float2 relief_uv = (((axis_2 * (1.0 + (0.68 * dir_4.y))) + (east * ((_e72 - 0.5) * (0.018 + (dir_4.y * 1.1))))) + ((layer_8 * 17.0)).xx);
                float2 span_8 = ((px_4 * 1.07)).xx;
                const float3 _e92 = relief(relief_uv, span_8, (21.3).xx);
                const float3 _e100 = relief((relief_uv + ((0.019 * _e92.x)).xx), span_8, (71.0).xx);
                const float3 _e108 = relief((relief_uv + ((0.005 * _e100.x)).xx), span_8, (241.0).xx);
                const float3 _e111 = relief(relief_uv, span_8, (432.0).xx);
                float2 slope_6 = ((((_e92.yz * 1.4) + (_e100.yz * 0.81)) + (_e108.yz * 0.49)) + (_e111.yz * 0.58));
                const float3 _e141 = safe_unit(float3((-(axis_2.x) - slope_6.x), (0.8 + (0.8 * dot(axis_2, slope_6))), (-(axis_2.y) - slope_6.y)));
                float4 _e144 = frame.light_direction_intensity;
                float light_5 = max(0.0, dot(_e141, _e144.xyz));
                float exposure = smoothstep(0.079, 0.186, ((dir_4.y + (_e100.x * 0.075)) + (_e92.x * 0.1)));
                float3 stone_1 = lerp(float3(0.048, 0.072, 0.07), float3(0.39, 0.31, 0.23), exposure);
                float _e173 = frame.season.z;
                float snow = (_e173 * smoothstep(0.07, 0.21, ((dir_4.y + (_e100.x * 0.12)) + (0.04 * _e108.x))));
                float3 rock = (lerp(stone_1, float3(0.85, 0.9, 1.0), snow) * ((((0.78 + (0.32 * _e92.x)) + (0.31 * _e100.x)) + (0.47 * _e108.x)) + (0.69 * _e111.x)));
                const float _e210 = phase_fraction();
                if ((sun_1.y < 0.0)) {
                    float _e219 = frame.solar.w;
                    local_27 = (_e219 > 0.0);
                } else {
                    local_27 = false;
                }
                bool _e223 = local_27;
                float moonlit = (_e223 ? _e210 : 1.0);
                float4 _e228 = frame.light_color_ambient;
                float _e234 = frame.air.z;
                float3 beam = (((_e228.xyz * light_5) * (1.0 - (0.8 * _e234))) * moonlit);
                float3 wall = (rock * (float3(0.27, 0.34, 0.47) + (beam * 1.43)));
                float dawn = ((1.0 - smoothstep(0.0, 0.45, abs(sun_1.y))) * smoothstep(-0.34, 0.02, sun_1.y));
                float scatter = pow(max(0.0, dot(dir_4, sun_1)), 12.0);
                float3 air = lerp(float3(0.28, 0.45, 0.64), float3(0.39, 0.32, 0.35), dawn);
                float3 fog = ((air * (0.69 + (0.31 * scatter))) + ((float3(0.95, 0.46, 0.16) * scatter) * dawn));
                float valley = max(0.0, ((((0.125 - dir_4.y) + (0.038 * layer_8)) + (0.039 * _e92.x)) + (0.014 * _e100.x)));
                float _e313 = frame.weather.y;
                float opacity = clamp((((0.015 + (layer_8 * 0.154)) + (valley * 1.6)) + (0.26 * _e313)), 0.0, 0.88);
                float3 _e320 = sky_1;
                float _e321 = remaining;
                const float _e325 = daylight();
                sky_1 = (_e320 + (((_e321 * alpha_1) * lerp(wall, fog, opacity)) * _e325));
                float _e328 = remaining;
                remaining = (_e328 * (1.0 - alpha_1));
                float _e332 = remaining;
                if ((_e332 <= 0.0)) {
                    break;
                }
            }
        }
    }
    float _e338 = remaining;
    if ((_e338 > 0.0)) {
        float3 _e341 = sky_1;
        float _e342 = remaining;
        const float3 _e343 = atmosphere(dir_4, discs_1, sun_1, px_4);
        sky_1 = (_e341 + (_e342 * _e343));
    }
    if ((dir_4.y < 0.0)) {
        float4 _e351 = frame.camera_position_specular;
        float3 at_8 = _e351.xyz;
        float2 ground = (at_8.xz - (dir_4.xz * (at_8.y / min(-0.001, dir_4.y))));
        const float _e372 = smooth_noise((ground * 0.53));
        meadow = lerp(float3(0.079, 0.138, 0.087), float3(0.29, 0.36, 0.18), _e372);
        float _e378 = frame.solar.w;
        if ((_e378 > 0.0)) {
            float3 _e381 = meadow;
            const float3 _e382 = vegetation();
            float _e391 = frame.season.z;
            const float _e393 = daylight();
            meadow = (lerp((_e381 * _e382), float3(0.86, 0.9, 1.0), _e391) * _e393);
        }
        float3 _e395 = sky_1;
        float3 _e396 = meadow;
        const float _e399 = smooth_noise((ground * 15.0));
        sky_1 = lerp(_e395, (_e396 * (0.7 + (0.3 * _e399))), smoothstep(0.0, 0.14, -(dir_4.y)));
    }
    float3 _e411 = sky_1;
    return _e411;
}

bool physical_sky_enabled()
{
    float _e3 = sky_air.shell.w;
    return (_e3 > 0.0);
}

float2 octa_uv(float3 d_4)
{
    float2 p_13 = (float2)0;

    float3 n_17 = (d_4 / (((abs(d_4.x) + abs(d_4.y)) + abs(d_4.z))).xxx);
    p_13 = n_17.xz;
    if ((n_17.y < 0.0)) {
        p_13 = (((1.0).xx - abs(n_17.zx)) * ((n_17.xz >= (0.0).xx) ? (1.0).xx : (-1.0).xx));
    }
    float2 _e31 = p_13;
    return ((_e31 * 0.5) + (0.5).xx);
}

float3 media_environment(float3 dir_5, float3 c_2)
{
    float _e5 = media.ground.w;
    if ((_e5 <= 0.0)) {
        return c_2;
    }
    const float2 _e12 = octa_uv(dir_5);
    const float4 _e13 = media_map(0u, MEDIA_SKY_SIDE, (256.0).xx, _e12);
    return ((c_2 * _e13.w) + _e13.xyz);
}

float2 sky_frame_dir(SkyUniforms s_2, float3 dir_6)
{
    float azimuth = 0.0;
    bool local_28 = (bool)0;

    float elevation_2 = asin(clamp(dir_6.y, -1.0, 1.0));
    float2 flat_sun = s_2.sun.xz;
    float2 flat_dir = dir_6.xz;
    float ls = length(flat_sun);
    float ld = length(flat_dir);
    if ((ls > 1e-5)) {
        local_28 = (ld > 1e-5);
    } else {
        local_28 = false;
    }
    bool _e21 = local_28;
    if (_e21) {
        azimuth = acos(clamp((dot(flat_sun, flat_dir) / (ls * ld)), -1.0, 1.0));
    }
    float _e29 = azimuth;
    return float2(elevation_2, _e29);
}

float horizon_elevation(SkyUniforms s_3, float r)
{
    return -(acos(clamp((s_3.shell.x / r), 0.0, 1.0)));
}

float2 view_uv(SkyUniforms s_4, float r_1, float elevation, float azimuth_1, float2 size_2)
{
    float v_6 = 0.5;

    const float _e5 = horizon_elevation(s_4, r_1);
    if ((elevation >= _e5)) {
        v_6 = (0.5 + (0.5 * sqrt(clamp(((elevation - _e5) / (1.5707964 - _e5)), 0.0, 1.0))));
    } else {
        v_6 = (0.5 - (0.5 * sqrt(clamp(((_e5 - elevation) / (_e5 + 1.5707964)), 0.0, 1.0))));
    }
    float _e38 = v_6;
    float2 x_3 = float2(clamp((azimuth_1 / SKY_PI), 0.0, 1.0), _e38);
    return (((x_3 * (size_2 - (1.0).xx)) + (0.5).xx) / size_2);
}

float3 physical_sky(float3 dir_7, float px_1)
{
    float3 l_1 = (float3)0;
    bool local_29 = (bool)0;

    SkyUniforms _e3 = sky_air;
    const float2 _e4 = sky_frame_dir(_e3, dir_7);
    SkyUniforms _e6 = sky_air;
    float _e10 = sky_air.shell.z;
    const float2 _e16 = view_uv(_e6, _e10, _e4.x, _e4.y, float2(192.0, 108.0));
    float4 _e20 = sky_view.SampleLevel(sky_clamp, _e16, 0.0);
    l_1 = _e20.xyz;
    float _e26 = sky_air.world.z;
    if ((_e26 > 0.0)) {
        local_29 = (dir_7.y > 0.0);
    } else {
        local_29 = false;
    }
    bool _e35 = local_29;
    if (_e35) {
        float3 _e36 = l_1;
        const float3 _e37 = starlight(dir_7);
        float _e41 = sky_air.world.z;
        l_1 = (_e36 + (_e37 * (_e41 * smoothstep(0.0, 0.25, dir_7.y))));
    }
    float alpha_2 = sky_air.sun.w;
    float4 _e55 = sky_air.sun;
    float theta_1 = length((dir_7 - _e55.xyz));
    if ((theta_1 < (alpha_2 + (2.0 * px_1)))) {
        float x_4 = clamp((theta_1 / alpha_2), 0.0, 1.0);
        float mu_5 = sqrt((1.0 - (x_4 * x_4)));
        float limb = ((1.0 - (0.6 * (1.0 - mu_5))) / 0.8);
        float edge_4 = (1.0 - smoothstep((alpha_2 - px_1), (alpha_2 + px_1), theta_1));
        float3 _e84 = l_1;
        float4 _e87 = sky_air.sun_light;
        float4 _e91 = sky_air.sun_seen;
        l_1 = (_e84 + ((((_e87.xyz * _e91.xyz) * limb) * edge_4) / (((SKY_PI * alpha_2) * alpha_2)).xxx));
    }
    float3 _e102 = l_1;
    return _e102;
}

float3 sky_color(float3 dir_8)
{
    bool local_30 = (bool)0;

    const bool _e1 = physical_sky_enabled();
    if (_e1) {
        float _e5 = frame.viewport.y;
        const float3 _e10 = physical_sky(dir_8, (1.0 / max(128.0, _e5)));
        const float3 _e11 = media_environment(dir_8, _e10);
        return _e11;
    }
    float _e15 = frame.options.w;
    if (!((_e15 == 0.0))) {
        float _e24 = frame.optics.x;
        local_30 = (_e24 > 0.0);
    } else {
        local_30 = true;
    }
    bool _e28 = local_30;
    const float3 _e29 = landscape_color(dir_8, _e28);
    return _e29;
}

float2 media_uv(float3 p_14)
{
    float4x4 _e3 = media.view_projection;
    float4 clip_5 = mul(float4(p_14, 1.0), _e3);
    return clamp((((clip_5.xy / (max(clip_5.w, 1e-6)).xx) * float2(0.5, -0.5)) + (0.5).xx), (0.0).xx, (1.0).xx);
}

bool media_main_camera()
{
    bool local_31 = (bool)0;

    float _e3 = frame.options.w;
    if ((_e3 == 0.0)) {
        float _e11 = media.grid.z;
        local_31 = (_e11 > 0.0);
    } else {
        local_31 = false;
    }
    bool _e15 = local_31;
    return _e15;
}

float4 media_cloud_view(float2 uv_6, uint layer_2)
{
    float _e5 = media.store.y;
    uint pitch_2 = naga_f2u32(_e5);
    float _e10 = media.store.x;
    float _e16 = media.store_view.y;
    uint first_2 = (naga_f2u32(_e10) + ((layer_2 * pitch_2) * naga_f2u32(_e16)));
    float4 _e22 = media.store_view;
    const float4 _e24 = media_map(first_2, pitch_2, _e22.xy, uv_6);
    return _e24;
}

float fog_extinction(VolumetricFrame v_7, float height_3)
{
    return (v_7.fog.x * exp((-(max((height_3 - v_7.fog.z), 0.0)) * v_7.fog.y)));
}

float fog_depth(VolumetricFrame v_8, float height_4, float dy, float span_1)
{
    float rise_1 = (dy * span_1);
    if ((abs(rise_1) < 0.05)) {
        const float _e11 = fog_extinction(v_8, (height_4 + (0.5 * rise_1)));
        return (_e11 * span_1);
    }
    float h_4 = (height_4 - v_8.fog.z);
    const float _e19 = fog_height_integral(v_8, (h_4 + rise_1));
    const float _e20 = fog_height_integral(v_8, h_4);
    return (v_8.fog.x * max(((_e19 - _e20) / dy), 0.0));
}

float henyey_greenstein(float g, float c_3)
{
    float g2_ = (g * g);
    return ((1.0 - g2_) / (12.566371 * pow(max(((1.0 + g2_) - ((2.0 * g) * c_3)), 1e-5), 1.5)));
}

float3 fog_source(VolumetricFrame v_9, float height_5, float c_4, float lit_5)
{
    const float _e4 = fog_sun_depth(v_9, height_5);
    float beam_1 = exp(-(_e4));
    float g_3 = v_9.fog_color.w;
    float diffuse_1 = (((1.0 - beam_1) / (1.0 + ((0.75 * (1.0 - g_3)) * _e4))) / 12.566371);
    const float _e23 = henyey_greenstein(g_3, c_4);
    float3 sun_2 = ((v_9.sun_light.xyz * ((_e23 * beam_1) + diffuse_1)) * lit_5);
    return (v_9.fog_color.xyz * (sun_2 + v_9.mist.xyz));
}

float4 fog_analytic(VolumetricFrame v_10, float height_6, float3 dir_9, float span_2, float lit_6)
{
    const float _e6 = fog_depth(v_10, height_6, dir_9.y, span_2);
    float t_8 = exp(-(_e6));
    const float3 _e12 = fog_source(v_10, height_6, dot(dir_9, v_10.sun.xyz), lit_6);
    return float4((_e12 * (1.0 - t_8)), t_8);
}

float4 media_fog_at(float2 uv_7, float w)
{
    float4 sum_2 = (0.0).xxxx;
    int y = int(0);
    int x = (int)0;

    float4 _e4 = media.grid;
    float3 size_9 = _e4.xyz;
    float2 p_40 = (uv_7 * size_9.xy);
    float2 cell_3 = min(floor(p_40), (size_9.xy - (1.0).xx));
    float2 f_5 = (p_40 - cell_3);
    float2 low_1 = ((0.5 * ((1.0).xx - f_5)) * ((1.0).xx - f_5));
    float2 high = ((0.5 * f_5) * f_5);
    float3 wx = float3(low_1.x, ((1.0 - low_1.x) - high.x), high.x);
    float3 wy = float3(low_1.y, ((1.0 - low_1.y) - high.y), high.y);
    float depth_3 = clamp(((w * size_9.z) - 0.5), 0.0, (size_9.z - 1.0));
    uint slice_1 = naga_f2u32(depth_3);
    uint next_1 = min((slice_1 + 1u), (naga_f2u32(size_9.z) - 1u));
    float _e63 = media.store.w;
    uint pitch_3 = naga_f2u32(_e63);
    uint layer_9 = (pitch_3 * naga_f2u32(size_9.y));
    float _e71 = media.store.z;
    uint first_3 = naga_f2u32(_e71);
    uint2 loop_bound_12 = uint2(4294967295u, 4294967295u);
    bool loop_init_12 = true;
    while(true) {
        if (all(loop_bound_12 == uint2(0u, 0u))) { break; }
        loop_bound_12 -= uint2(loop_bound_12.y == 0u, 1u);
        if (!loop_init_12) {
            int _e132 = y;
            y = asint(asuint(_e132) + asuint(int(1)));
        }
        loop_init_12 = false;
        int _e78 = y;
        if ((_e78 < int(3))) {
        } else {
            break;
        }
        {
            int _e82 = y;
            uint row = (naga_f2u32(clamp(((cell_3.y + float(_e82)) - 1.0), 0.0, (size_9.y - 1.0))) * pitch_3);
            x = int(0);
            uint2 loop_bound_13 = uint2(4294967295u, 4294967295u);
            bool loop_init_13 = true;
            while(true) {
                if (all(loop_bound_13 == uint2(0u, 0u))) { break; }
                loop_bound_13 -= uint2(loop_bound_13.y == 0u, 1u);
                if (!loop_init_13) {
                    int _e129 = x;
                    x = asint(asuint(_e129) + asuint(int(1)));
                }
                loop_init_13 = false;
                int _e96 = x;
                if ((_e96 < int(3))) {
                } else {
                    break;
                }
                {
                    int _e101 = x;
                    uint at_9 = ((first_3 + row) + naga_f2u32(clamp(((cell_3.x + float(_e101)) - 1.0), 0.0, (size_9.x - 1.0))));
                    float4 _e113 = sum_2;
                    int _e114 = x;
                    int _e116 = y;
                    const float4 _e121 = media_texel((at_9 + (slice_1 * layer_9)));
                    const float4 _e124 = media_texel((at_9 + (next_1 * layer_9)));
                    sum_2 = (_e113 + ((wx[min(uint(_e114), 2u)] * wy[min(uint(_e116), 2u)]) * lerp(_e121, _e124, frac(depth_3))));
                }
            }
        }
    }
    float4 _e135 = sum_2;
    return _e135;
}

float3 media_fog_layer(float2 uv_8, float3 ray, float span_3, float3 c_5)
{
    float3 out_ = (float3)0;

    float _e7 = media.sun_light.w;
    if ((_e7 <= 0.0)) {
        return c_5;
    }
    float _e13 = frame.camera_position_specular.y;
    float _e17 = media.eye.w;
    float height_9 = (_e13 * _e17);
    const bool _e19 = media_main_camera();
    if (!(_e19)) {
        VolumetricFrame _e22 = media;
        float _e26 = media.cloud_light.y;
        const float4 _e27 = fog_analytic(_e22, height_9, ray, span_3, _e26);
        return ((c_5 * _e27.w) + _e27.xyz);
    }
    float range_1 = media.fog.w;
    out_ = c_5;
    if ((span_3 > range_1)) {
        VolumetricFrame _e39 = media;
        float _e47 = media.cloud_light.y;
        const float4 _e48 = fog_analytic(_e39, (height_9 + (ray.y * range_1)), ray, (span_3 - range_1), _e47);
        float3 _e49 = out_;
        out_ = ((_e49 * _e48.w) + _e48.xyz);
    }
    float n_18 = media.grid.z;
    float k_12 = (n_18 * sqrt(clamp((span_3 / range_1), 0.0, 1.0)));
    const float4 _e69 = media_fog_at(uv_8, ((max(k_12, 1.0) - 0.5) / n_18));
    float start_1 = clamp(k_12, 0.0, 1.0);
    float3 _e73 = out_;
    return ((_e73 * lerp(1.0, _e69.w, start_1)) + (_e69.xyz * start_1));
}

float3 media_surface(float3 p_15, float3 c_6)
{
    bool local_32 = (bool)0;
    float3 out_1 = (float3)0;
    bool local_33 = (bool)0;

    float _e5 = media.sun_light.w;
    if ((_e5 <= 0.0)) {
        float _e13 = media.ambient.w;
        local_32 = (_e13 <= 0.0);
    } else {
        local_32 = false;
    }
    bool _e17 = local_32;
    if (_e17) {
        return c_6;
    }
    float4 _e20 = frame.camera_position_specular;
    float3 delta_4 = (p_15 - _e20.xyz);
    float units = length(delta_4);
    if ((units <= 0.0)) {
        return c_6;
    }
    float _e29 = media.eye.w;
    float span_9 = (units * _e29);
    const float2 _e31 = media_uv(p_15);
    out_1 = c_6;
    float _e36 = media.ambient.w;
    if ((_e36 > 0.0)) {
        const bool _e41 = media_main_camera();
        local_33 = _e41;
    } else {
        local_33 = false;
    }
    bool _e43 = local_33;
    if (_e43) {
        const float4 _e45 = media_cloud_view(_e31, 1u);
        float far_2 = (_e45.x * 1000.0);
        float behind = smoothstep(0.85, 1.15, (span_9 / max(far_2, 1.0)));
        if ((behind > 0.0)) {
            const float4 _e58 = media_cloud_view(_e31, 0u);
            float3 _e59 = out_1;
            float3 _e60 = out_1;
            out_1 = lerp(_e59, ((_e60 * _e58.w) + _e58.xyz), behind);
        }
    }
    float3 _e68 = out_1;
    const float3 _e69 = media_fog_layer(_e31, (delta_4 / (units).xxx), span_9, _e68);
    return _e69;
}

float3 physical_aerial(float3 p_16, float3 c_7)
{
    const bool _e2 = physical_sky_enabled();
    if (!(_e2)) {
        return c_7;
    }
    float4 _e6 = frame.camera_position_specular;
    float3 delta_5 = (p_16 - _e6.xyz);
    float units_1 = length(delta_5);
    if ((units_1 <= 0.0)) {
        return c_7;
    }
    SkyUniforms _e13 = sky_air;
    const float2 _e16 = sky_frame_dir(_e13, (delta_5 / (units_1).xxx));
    SkyUniforms _e18 = sky_air;
    float _e22 = sky_air.shell.z;
    const float2 _e28 = view_uv(_e18, _e22, _e16.x, _e16.y, float2(32.0, 32.0));
    float _e33 = sky_air.world.x;
    float _e38 = sky_air.sun_seen.w;
    float k_13 = (32.0 * sqrt(clamp(((units_1 * _e33) / _e38), 0.0, 1.0)));
    float4 s_18 = sky_aerial.SampleLevel(sky_clamp, float3(_e28, ((max(k_13, 1.0) - 0.5) / 32.0)), 0.0);
    float near_2 = clamp(k_13, 0.0, 1.0);
    return ((c_7 * lerp(1.0, s_18.w, near_2)) + (s_18.xyz * near_2));
}

float4 aerial_layer(float3 p_17, float4 layer_3)
{
    const float3 _e3 = physical_aerial(p_17, layer_3.xyz);
    const float3 _e4 = media_surface(p_17, _e3);
    return float4(_e4, layer_3.w);
}

float4 output_rgb(float3 rgb_1)
{
    return float4(max(rgb_1, (0.0).xxx), 1.0);
}

float4 encode_target(float4 layer_4)
{
    float3 c_8 = (float3)0;
    bool local_34 = (bool)0;

    c_8 = layer_4.xyz;
    float _e6 = frame.options.y;
    if ((_e6 == 2.0)) {
        float3 _e11 = c_8;
        float3 _e15 = c_8;
        float3 _e16 = c_8;
        return float4(min(((_e15 == _e16) ? max(_e11, (0.0).xxx) : (0.0).xxx), (65504.0).xxx), 1.0);
    }
    float _e27 = frame.options.z;
    if ((_e27 > 0.0)) {
        float _e35 = frame.options.w;
        local_34 = (_e35 == 0.0);
    } else {
        local_34 = false;
    }
    bool _e39 = local_34;
    if (_e39) {
        float3 _e40 = c_8;
        c_8 = min(_e40, (256.0).xxx);
        float3 _e44 = c_8;
        float y_2 = dot(_e44, float3(0.2126, 0.7152, 0.0722));
        const float _e50 = daylight();
        float toe = lerp(0.2, 0.043, min(_e50, 1.0));
        float input_gain = (((3.25 * y_2) + toe) / ((y_2 * ((3.25 * y_2) + 0.71)) + 0.24));
        float3 _e67 = c_8;
        float3 _e72 = c_8;
        float3 _e73 = c_8;
        float3 channel_gain = (((3.25 * _e67) + (toe).xxx) / ((_e72 * ((3.25 * _e73) + (0.71).xxx)) + (0.24).xxx));
        float _e85 = c_8.x;
        float _e87 = c_8.y;
        float _e89 = c_8.z;
        float peak = max(_e85, max(_e87, _e89));
        float3 _e92 = c_8;
        c_8 = (_e92 * lerp((input_gain).xxx, channel_gain, smoothstep(0.07, 0.57, peak)));
    }
    float3 _e99 = c_8;
    c_8 = min(_e99, (1.0).xxx);
    float _e106 = frame.options.y;
    if ((_e106 == 0.0)) {
        float3 _e109 = c_8;
        c_8 = pow(_e109, (0.45454547).xxx);
    }
    float3 _e113 = c_8;
    return float4(_e113, 1.0);
}

float3 fire_light(float3 p_18, float3 n_5)
{
    float3 delta = (float3)0;

    float4 _e4 = frame.flame;
    delta = ((_e4.xyz + float3(0.0, 0.38, 0.0)) - p_18);
    const bool _e13 = burning_tree();
    if (_e13) {
        Mark m_4 = frame.marks[0];
        float _e19 = delta.y;
        delta.y = (_e19 + ((m_4.origin.w * m_4.response.x) * 0.71));
        const bool _e28 = local_scar();
        if (_e28) {
            float3 _e29 = delta;
            const float3 _e30 = scar_source();
            delta = (_e29 + (_e30 - float3(0.0, 0.23, 0.0)));
        }
    }
    float3 _e37 = delta;
    float3 _e38 = delta;
    float d_15 = dot(_e37, _e38);
    float _e47 = frame.flame.w;
    float3 _e49 = delta;
    const float3 _e50 = safe_unit(_e49);
    return (((float3(1.0, 0.285, 0.041) * _e47) * (0.16 + max(0.0, dot(n_5, _e50)))) / ((0.18 + d_15)).xxx);
}

float flame_noise(float3 p_19)
{
    const float _e8 = smooth_noise((p_19.xy + (float2(0.71, -0.25) * p_19.z)));
    const float _e21 = smooth_noise(((p_19.zy + (float2(-0.51, 0.19) * p_19.x)) + (19.0).xx));
    return ((0.53 * _e8) + (0.47 * _e21));
}

float4 flame_band(float h_1)
{
    float f_6 = clamp((h_1 * 15.0), 0.0, 15.0);
    uint i_29 = min(14u, naga_f2u32(f_6));
    float4 _e12 = frame.column[i_29];
    float4 _e18 = frame.column[(i_29 + 1u)];
    return lerp(_e12, _e18, (f_6 - float(i_29)));
}

float3 incandescent(float u)
{
    float3 red = lerp(float3(0.46, 0.018, 0.002), float3(2.84, 0.235, 0.005), smoothstep(0.0, 0.48, u));
    float3 gold_1 = lerp(red, float3(5.6, 1.19, 0.041), smoothstep(0.4, 0.81, u));
    return lerp(gold_1, float3(8.7, 3.8, 0.74), smoothstep(0.77, 1.0, u));
}

float3 gas_uv(float3 q_3)
{
    const bool _e9 = burning_tree();
    float3 span_10 = (_e9 ? float3(4.5, 6.1, 4.5) : float3(2.1, 1.96, 2.1));
    return ((q_3 / span_10) + float3(0.5, 0.0, 0.5));
}

float4 thermal_pass(float3 p_20, float4 bg)
{
    float3 glow = (0.0).xxx;
    float tau = 1.0;
    int i_12 = int(0);

    float4 _e4 = frame.camera_position_specular;
    float3 eye = _e4.xyz;
    float3 ray_3 = (p_20 - eye);
    const float3 _e7 = safe_unit(ray_3);
    float4 _e10 = frame.flame;
    float3 at_10 = (eye - _e10.xyz);
    float near_3 = max(0.0, (-(dot(at_10, _e7)) - 1.48));
    float far_3 = min(length(ray_3), (near_3 + 3.4));
    if ((far_3 <= near_3)) {
        return bg;
    }
    float ds = ((far_3 - near_3) / 84.0);
    uint2 loop_bound_14 = uint2(4294967295u, 4294967295u);
    bool loop_init_14 = true;
    while(true) {
        if (all(loop_bound_14 == uint2(0u, 0u))) { break; }
        loop_bound_14 -= uint2(loop_bound_14.y == 0u, 1u);
        if (!loop_init_14) {
            int _e136 = i_12;
            i_12 = asint(asuint(_e136) + asuint(int(1)));
        }
        loop_init_14 = false;
        int _e34 = i_12;
        if ((_e34 < int(84))) {
        } else {
            break;
        }
        {
            int _e37 = i_12;
            const float3 _e45 = gas_uv((at_10 + (_e7 * (near_3 + (ds * (float(_e37) + 0.5))))));
            float4 f_7 = reactor.SampleLevel(edge_sampler, _e45, 0.0);
            float slice_2 = (1.0 - smoothstep(0.012, 0.065, abs((_e45.z - 0.5))));
            float heat_1 = max(f_7.x, (f_7.z * 0.54));
            if ((heat_1 < 0.006)) {
                continue;
            }
            float3 tint_8 = lerp(float3(0.018, 0.1, 0.86), float3(0.77, 0.028, 0.37), smoothstep(0.0, 0.13, heat_1));
            float3 color_9 = lerp(tint_8, float3(2.8, 0.34, 0.018), smoothstep(0.13, 0.41, heat_1));
            float3 hot = lerp(color_9, float3(2.6, 1.6, 0.64), smoothstep(0.48, 1.0, (heat_1 + (0.17 * f_7.y))));
            float edge_5 = (1.0 - smoothstep(0.012, 0.064, abs((frac((heat_1 * 8.0)) - 0.5))));
            float weight_3 = (1.0 - exp(((-(ds) * (0.63 + (slice_2 * 26.0))) * pow(heat_1, 0.7))));
            float3 _e121 = glow;
            float _e122 = tau;
            glow = (_e121 + ((_e122 * weight_3) * (hot + (((edge_5 * slice_2) * 0.77)).xxx)));
            float _e131 = tau;
            tau = (_e131 * (1.0 - weight_3));
        }
    }
    float3 _e138 = glow;
    float _e140 = tau;
    const float4 _e145 = output_rgb((_e138 + ((bg.xyz * _e140) * 0.46)));
    return _e145;
}

float potential_cell(int2 v_11)
{
    int2 q_8 = clamp(v_11, (int(0)).xx, (int(31)).xx);
    uint i_30 = uint(asint(asuint(asint(asuint(q_8.y) * asuint(int(32)))) + asuint(q_8.x)));
    uint word = frame.potential[naga_div(i_30, 16u)][naga_mod(naga_div(i_30, 4u), 4u)];
    return (float(((word >> (8u * naga_mod(i_30, 4u))) & 255u)) / 255.0);
}

float3 wet_display(float3 p_21)
{
    bool local_35 = (bool)0;
    bool local_36 = (bool)0;

    float4 _e4 = frame.strike;
    float2 grid_1 = (((p_21.xz - _e4.xz) / (0.16).xx) + (16.0).xx);
    float _e17 = frame.event.x;
    if (!((abs((p_21.y - _e17)) > 0.025))) {
        local_35 = any((grid_1 < (0.0).xx));
    } else {
        local_35 = true;
    }
    bool _e30 = local_35;
    if (!(_e30)) {
        local_36 = any((grid_1 > (31.0).xx));
    } else {
        local_36 = true;
    }
    bool _e39 = local_36;
    if (_e39) {
        return (0.0).xxx;
    }
    int2 i_31 = naga_f2i32(floor(grid_1));
    float2 f_8 = frac(grid_1);
    const float _e45 = potential_cell(i_31);
    const float _e50 = potential_cell(asint(asuint(i_31) + asuint(int2(int(1), int(0)))));
    float a_8 = lerp(_e45, _e50, f_8.x);
    const float _e57 = potential_cell(asint(asuint(i_31) + asuint(int2(int(0), int(1)))));
    const float _e61 = potential_cell(asint(asuint(i_31) + asuint((int(1)).xx)));
    float b_7 = lerp(_e57, _e61, f_8.x);
    float v_17 = lerp(a_8, b_7, f_8.y);
    float contour = (1.0 - smoothstep(0.015, 0.095, abs((frac((v_17 * 10.0)) - 0.5))));
    float3 tint_9 = lerp(float3(0.014, 0.24, 1.4), float3(0.02, 1.2, 0.89), smoothstep(0.035, 0.42, v_17));
    float3 core = lerp(tint_9, float3(2.1, 0.64, 0.04), smoothstep(0.41, 0.84, v_17));
    return ((core * smoothstep(0.005, 0.098, v_17)) * ((0.15 + (0.72 * v_17)) + (0.53 * contour)));
}

float4 discharge(float3 p_22, float4 bg_1)
{
    float3 c_9 = (float3)0;
    bool local_37 = (bool)0;
    bool local_38 = (bool)0;

    float power = frame.strike.w;
    c_9 = bg_1.xyz;
    float _e11 = frame.event.y;
    if ((_e11 < 8.0)) {
        float3 _e14 = c_9;
        const float3 _e15 = wet_display(p_22);
        c_9 = (_e14 + _e15);
    }
    if ((power <= 0.0)) {
        float3 _e19 = c_9;
        const float4 _e20 = output_rgb(_e19);
        return _e20;
    }
    float4 _e23 = frame.strike;
    float3 d_16 = (p_22 - _e23.xyz);
    float r2_2 = dot(d_16, d_16);
    float3 tint_10 = float3(0.55, 0.69, 1.0);
    float4 _e33 = frame.camera_position_specular;
    const float3 _e36 = safe_unit((p_22 - _e33.xyz));
    float4 _e39 = frame.strike;
    float4 _e48 = frame.camera_position_specular;
    const float3 _e51 = safe_unit(((_e39.xyz + float3(0.0, 3.0, 0.0)) - _e48.xyz));
    float halo_1 = pow(max(0.0, dot(_e36, _e51)), 39.0);
    const bool _e57 = burning_tree();
    if (_e57) {
        float _e64 = frame.event.x;
        local_37 = (p_22.y > (_e64 + 0.18));
    } else {
        local_37 = false;
    }
    bool leaf = local_37;
    float proximity = (leaf ? 0.034 : 0.3);
    float3 local_109 = (((1.38 * bg_1.xyz) + (proximity).xxx) / ((0.52 + r2_2)).xxx);
    float _e86 = frame.event.x;
    if ((abs((p_22.y - _e86)) < 0.018)) {
        const bool _e93 = burning_tree();
        local_38 = !(_e93);
    } else {
        local_38 = false;
    }
    bool _e96 = local_38;
    if (_e96) {
        float4 _e99 = frame.camera_position_specular;
        float4 _e103 = frame.strike;
        const float3 _e106 = safe_unit((_e99.xyz - _e103.xyz));
        float x_5 = dot(d_16.xz, float2(-(_e106.z), _e106.x));
        float z_2 = dot(d_16.xz, _e106.xz);
        const float _e121 = smooth_noise(float2((18.0 * x_5), (79.0 * z_2)));
        float width_3 = (0.026 + (0.062 * max(0.0, z_2)));
        float track = ((exp((-(abs((x_5 + (0.16 * (_e121 - 0.5))))) / width_3)) * smoothstep(-0.05, 0.17, z_2)) * exp((-0.49 * max(z_2, 0.0))));
        float3 _e147 = c_9;
        float _e151 = frame.weather.y;
        c_9 = (_e147 + (((((power * _e151) * tint_10) * track) * smoothstep(0.22, 0.91, _e121)) * 1.48));
    }
    float3 _e162 = c_9;
    c_9 = (_e162 + ((power * tint_10) * (((((bg_1.xyz * 0.63) + (0.002).xxx) + ((0.017 * max(0.0, _e36.y))).xxx) + local_109) + ((0.035 * halo_1)).xxx)));
    float3 _e184 = c_9;
    const float4 _e185 = output_rgb(_e184);
    return _e185;
}

float4 flame_volume(float3 point_7, float4 background)
{
    bool local_39 = (bool)0;
    bool local_40 = (bool)0;
    float trans = 1.0;
    float3 light_3 = (0.0).xxx;
    uint i_13 = 0u;
    float width = (float)0;
    float radius_1 = (float)0;
    bool local_41 = (bool)0;

    float heat_2 = frame.flame.w;
    if (!((heat_2 < 0.018))) {
        float _e14 = frame.options.z;
        local_39 = (_e14 == 0.0);
    } else {
        local_39 = true;
    }
    bool _e18 = local_39;
    if (_e18) {
        return background;
    }
    float4 _e21 = frame.camera_position_specular;
    float3 eye_1 = _e21.xyz;
    float3 ray_4 = (point_7 - eye_1);
    const float3 _e24 = safe_unit(ray_4);
    const bool _e25 = local_scar();
    const bool _e26 = burning_tree();
    if (_e26) {
        local_40 = !(_e25);
    } else {
        local_40 = false;
    }
    bool tree = local_40;
    float burn = frame.marks[0].response.x;
    float height_10 = frame.marks[0].origin.w;
    float spread = (tree ? smoothstep(0.14, 0.58, burn) : 0.0);
    float _e52 = frame.event.y;
    float contact = (0.63 * (1.0 - smoothstep(0.0, 2.2, _e52)));
    float lift = (tree ? (height_10 * max(contact, (max(0.0, (burn - 0.49)) * 1.21))) : 0.0);
    float4 _e72 = frame.flame;
    const float2 _e74 = flow(_e72.xyz);
    float size_10 = sqrt(heat_2);
    float breadth = ((0.61 + (0.44 * size_10)) + ((spread * 3.1) * size_10));
    float reach = (tree ? (max(0.0, ((height_10 * min(1.02, (burn * 1.52))) - lift)) * size_10) : 0.0);
    float3 scale = (_e25 ? float3(0.36, (0.09 + (0.56 * size_10)), 0.36) : float3(breadth, ((0.15 + (1.12 * size_10)) + reach), breadth));
    float t_9 = frame.weather.x;
    float2 tilt = ((_e74 * (0.129 / (1.0 + (0.11 * length(_e74))))) * (tree ? 0.28 : 1.0));
    float3 lean = float3(tilt.x, 0.0, tilt.y);
    float4 _e131 = frame.flame;
    const float3 _e137 = scar_source();
    float3 local_110 = ((eye_1 - _e131.xyz) - (_e25 ? _e137 : float3(0.0, lift, 0.0)));
    float3 start_2 = ((local_110 - (lean * local_110.y)) / scale);
    float3 dir_12 = ((_e24 - (lean * _e24.y)) / scale);
    float3 inv = ((1.0).xxx / ((abs(dir_12) < (1e-6).xxx) ? (1e-6).xxx : dir_12));
    float3 a_9 = ((float3(-0.62, 0.0, -0.62) - start_2) * inv);
    float3 b_8 = ((float3(0.62, 1.08, 0.62) - start_2) * inv);
    float3 lo_1 = min(a_9, b_8);
    float3 hi_1 = max(a_9, b_8);
    float near_4 = max(0.0, max(lo_1.x, max(lo_1.y, lo_1.z)));
    float far_4 = min(length(ray_4), min(hi_1.x, min(hi_1.y, hi_1.z)));
    if ((far_4 <= near_4)) {
        return background;
    }
    float steps_1 = clamp(ceil((((far_4 - near_4) * 118.0) / breadth)), 4.0, 144.0);
    float ds_1 = ((far_4 - near_4) / steps_1);
    uint2 loop_bound_15 = uint2(4294967295u, 4294967295u);
    bool loop_init_15 = true;
    while(true) {
        if (all(loop_bound_15 == uint2(0u, 0u))) { break; }
        loop_bound_15 -= uint2(loop_bound_15.y == 0u, 1u);
        if (!loop_init_15) {
            uint _e719 = i_13;
            i_13 = (_e719 + 1u);
        }
        loop_init_15 = false;
        uint _e205 = i_13;
        if ((_e205 < naga_f2u32(steps_1))) {
        } else {
            break;
        }
        {
            uint _e208 = i_13;
            float3 at_11 = (start_2 + (dir_12 * (near_4 + ((float(_e208) + 0.5) * ds_1))));
            float h_5 = at_11.y;
            const float4 _e216 = flame_band(h_5);
            float lag = ((h_5 * (1.9 + (1.55 * spread))) - t_9);
            float2 twist = float2(sin((((lag * 8.6) + (at_11.z * 15.0)) + _e216.w)), cos(((lag * 9.3) - (at_11.x * 13.0))));
            float2 curl_1 = ((twist * (0.011 + (0.028 * h_5))) + (0.02 * float2(cos(((17.0 * lag) + (at_11.x * 24.0))), sin(((lag * 14.0) + (at_11.z * 23.0))))));
            float2 xz_1 = ((at_11.xz + curl_1) - (_e216.xy * (0.44 - (0.31 * spread))));
            float r_15 = length(xz_1);
            if ((r_15 > 0.53)) {
                continue;
            }
            float travel_1 = ((h_5 * (3.25 + (4.1 * spread))) - (t_9 * 3.17));
            float3 g_4 = float3((xz_1.x * 4.8), (travel_1 + (curl_1.x * 5.0)), (xz_1.y * 4.8));
            const float _e294 = flame_noise(g_4);
            const float _e302 = flame_noise((g_4.zyx + float3(4.0, (0.23 * t_9), 17.0)));
            float2 drift_1 = (float2(_e294, _e302) - (0.5).xx);
            float pulse = sin(((5.2 * travel_1) + (3.0 * drift_1.x)));
            float2 p_41 = ((xz_1 + (drift_1 * (0.109 + (0.45 * h_5)))) + float2(((_e216.w * 0.082) * h_5), ((0.041 * h_5) * pulse)));
            float3 q_9 = float3((p_41.x * 11.0), (((travel_1 * 1.43) + (p_41.x * 2.0)) + (curl_1.y * 6.0)), (p_41.y * 11.0));
            const float _e346 = flame_noise(q_9);
            const float _e353 = flame_noise(((q_9 * 2.39) + ((_e346 * 1.91)).xxx));
            const float _e360 = flame_noise(((q_9 * 5.31) + ((_e353 * 2.47)).xxx));
            float foot = (abs((abs(p_41.x) - 0.128)) + (0.29 * abs(p_41.y)));
            float tongue = min(length((p_41 - float2((0.087 + (0.04 * pulse)), 0.032))), length((p_41 + float2(0.068, 0.027))));
            float finger = ((length((p_41 + float2(0.218, -0.035))) + 0.041) - (0.025 * twist.x));
            width = min(finger, lerp(foot, tongue, smoothstep(0.04, 0.36, h_5)));
            radius_1 = (((0.112 - (0.169 * h_5)) + (0.021 * pulse)) + (0.035 * _e216.w));
            if (tree) {
                float fork = (spread * smoothstep(0.12, 0.58, (h_5 + (0.25 * burn))));
                float arm = (0.052 + (0.187 * fork));
                float lobes = min(length((p_41 - float2(0.06, -0.02))), min(length((p_41 - float2(-(arm), 0.045))), length((p_41 - float2(arm, 0.096)))));
                width = lerp(abs((length(p_41) - 0.125)), lobes, fork);
                radius_1 = (((0.095 - (0.112 * h_5)) + (0.011 * fork)) + (0.028 * pulse));
            }
            float _e461 = frame.weather.y;
            float cooling = (!(tree) ? ((1.0 - heat_2) * smoothstep(0.0, 0.62, _e461)) : 0.0);
            float breakup = (cooling * (0.018 + (0.12 * smoothstep(0.27, 0.75, (_e346 + (0.19 * twist.x))))));
            float _e481 = radius_1;
            float _e482 = width;
            float edge_6 = ((((((_e481 - _e482) - breakup) + ((_e346 - 0.5) * (0.24 + (0.2 * h_5)))) + (0.133 * (_e353 - 0.5))) + (0.058 * (_e360 - 0.5))) + (_e216.w * 0.036));
            float bottom = lerp(1.0, smoothstep(0.0, 0.26, ((h_5 + (0.19 * (_e346 - 0.5))) - (0.18 * r_15))), smoothstep(0.0, 0.36, lift));
            float grate = (tree ? 1.0 : (1.0 - smoothstep(0.25, 0.36, abs(at_11.z))));
            float holes = smoothstep(0.19, 0.62, ((_e346 + (0.19 * _e216.w)) + (0.28 * (_e353 - 0.5))));
            float mask = ((((grate * bottom) * (1.0 - smoothstep(0.8, 1.05, h_5))) * (1.0 - smoothstep(0.4, 0.53, r_15))) * lerp(1.0, holes, smoothstep(0.08, 0.56, h_5)));
            if (!((edge_6 < -0.044))) {
                local_41 = (mask < 0.001);
            } else {
                local_41 = true;
            }
            bool _e571 = local_41;
            if (_e571) {
                continue;
            }
            const float _e578 = flame_noise(((q_9 * 8.74) + (float3(_e353, _e360, _e346) * 2.1)));
            float sheet = exp((-(abs(((edge_6 - 0.008) + (0.018 * (_e578 - 0.5))))) * 83.0));
            float inside = smoothstep(-0.012, 0.025, edge_6);
            float density = ((((sheet + (0.105 * inside)) * mask) * (0.21 + (1.24 * _e353))) * (tree ? 0.8 : 1.0));
            float hot_1 = clamp((((((((0.54 + (0.23 * (_e578 - 0.5))) + (0.53 * (_e353 - 0.5))) + (0.33 * (_e360 - 0.5))) + (0.17 * sheet)) - (0.59 * h_5)) + (0.12 * _e216.w)) + (0.08 * pulse)), 0.0, 1.0);
            float absorb = (1.0 - exp((((-(density) * ds_1) * 8.8) / breadth)));
            uint _e649 = i_13;
            float4 _e658 = frame.flame;
            const float3 _e661 = gas_uv(((eye_1 + (_e24 * (near_4 + ((float(_e649) + 0.5) * ds_1)))) - _e658.xyz));
            float4 local_gas = reactor.SampleLevel(edge_sampler, _e661, 0.0);
            float reaction = clamp((((0.65 * local_gas.x) + (0.61 * local_gas.y)) + (0.12 * local_gas.w)), 0.0, 1.0);
            float _e685 = frame.event.w;
            float factor = lerp(1.0, (0.57 + (0.76 * reaction)), _e685);
            float _e691 = frame.event.w;
            const float3 _e698 = incandescent((hot_1 + ((_e691 * (reaction - 0.31)) * 0.28)));
            float3 source = ((_e698 * ((0.08 + (0.52 * heat_2)) + (0.4 * _e216.z))) * factor);
            float3 _e709 = light_3;
            float _e710 = trans;
            light_3 = (_e709 + ((_e710 * absorb) * source));
            float _e714 = trans;
            trans = (_e714 * (1.0 - absorb));
        }
    }
    float _e722 = trans;
    float3 _e724 = light_3;
    const float4 _e726 = output_rgb(((background.xyz * _e722) + _e724));
    return _e726;
}

float4 smoke_layer(float3 point_8, float4 surface_2)
{
    bool local_42 = (bool)0;
    float trans_1 = 1.0;
    float3 light_4 = (0.0).xxx;
    uint i_14 = 0u;
    float sun_depth = (float)0;
    int j = (int)0;
    bool local_43 = (bool)0;

    float _e5 = frame.landscape.w;
    if ((_e5 == 2.0)) {
        float _e13 = frame.options.w;
        local_42 = (_e13 == 0.0);
    } else {
        local_42 = false;
    }
    bool _e17 = local_42;
    if (_e17) {
        float4 _e20 = frame.camera_position_specular;
        float d_17 = distance(point_8, _e20.xyz);
        float murk = frame.volume.y;
        float3 extinction_1 = (float3(0.73, 0.22, 0.135) + (murk * float3(0.9, 0.71, 0.68)));
        float3 trans_3 = exp((-(d_17) * extinction_1));
        float3 base_6 = surface_2.xyz;
        float t_10 = frame.weather.x;
        float2 q_10 = ((point_8.xz + (point_8.y * float2(0.73, 0.45))) * 10.0);
        float filaments = ((sin((q_10.x + t_10)) + cos((q_10.y - (t_10 * 1.25)))) + (0.4 * sin((dot(q_10, float2(0.51, 0.87)) + (t_10 * 1.1)))));
        float _e81 = frame.light_direction_intensity.w;
        float bands = (exp((-5.0 * abs(filaments))) * max(0.0, (_e81 * 0.17)));
        float3 scatter_1 = lerp(float3(0.016, 0.23, 0.27), float3(0.08, 0.19, 0.12), murk);
        const float _e100 = daylight();
        const float4 _e107 = output_rgb((((base_6 * trans_3) * (0.79 + bands)) + ((scatter_1 * _e100) * ((1.0).xxx - trans_3))));
        return _e107;
    }
    const float4 _e108 = flame_volume(point_8, surface_2);
    float _e112 = frame.volume.x;
    if ((_e112 == 0.0)) {
        return _e108;
    }
    const bool _e115 = burning_tree();
    float3 extent_1 = float3(6.0, (_e115 ? 9.0 : 5.0), 4.0);
    float4 _e124 = frame.camera_position_specular;
    float3 eye_2 = _e124.xyz;
    float4 _e128 = frame.flame;
    float3 offset_2 = ((eye_2 - _e128.xyz) + float3(3.0, 0.0, 2.0));
    float3 ray_5 = (point_8 - eye_2);
    const float3 _e137 = safe_unit(ray_5);
    float3 inv_1 = ((1.0).xxx / ((abs(_e137) < (1e-6).xxx) ? (1e-6).xxx : _e137));
    float3 a_10 = (-(offset_2) * inv_1);
    float3 b_9 = ((extent_1 - offset_2) * inv_1);
    float3 lo_2 = min(a_10, b_9);
    float3 hi_2 = max(a_10, b_9);
    float start_3 = max(0.0, max(lo_2.x, max(lo_2.y, lo_2.z)));
    float end = min(length(ray_5), min(hi_2.x, min(hi_2.y, hi_2.z)));
    if ((end <= start_3)) {
        return _e108;
    }
    float steps_2 = clamp(ceil(((end - start_3) * 16.0)), 2.0, 104.0);
    float ds_2 = ((end - start_3) / steps_2);
    float4 _e185 = frame.light_direction_intensity;
    float3 sun_3 = normalize(_e185.xyz);
    uint2 loop_bound_16 = uint2(4294967295u, 4294967295u);
    bool loop_init_16 = true;
    while(true) {
        if (all(loop_bound_16 == uint2(0u, 0u))) { break; }
        loop_bound_16 -= uint2(loop_bound_16.y == 0u, 1u);
        if (!loop_init_16) {
            uint _e407 = i_14;
            i_14 = (_e407 + 1u);
        }
        loop_init_16 = false;
        uint _e190 = i_14;
        if ((_e190 < naga_f2u32(steps_2))) {
        } else {
            break;
        }
        {
            uint _e193 = i_14;
            float3 at_12 = (offset_2 + (_e137 * (start_3 + ((float(_e193) + 0.5) * ds_2))));
            float3 sample_pos = (at_12 / extent_1);
            float4 _e205 = plume.SampleLevel(edge_sampler, sample_pos, 0.0);
            float2 f_9 = _e205.xy;
            if ((f_9.x < 0.003)) {
                continue;
            }
            float3 edge_7 = min(sample_pos, ((1.0).xxx - sample_pos));
            float fade_3 = smoothstep(0.0, 0.1, min(edge_7.x, min(edge_7.z, (1.0 - sample_pos.y))));
            float _e233 = frame.weather.x;
            float2 uv_25 = float2((at_12.x + (0.7 * at_12.z)), (at_12.y - (1.3 * _e233)));
            const float _e242 = smooth_noise((uv_25 * 2.1));
            const float _e247 = smooth_noise(((uv_25 * 5.2) + ((_e242 * 2.8)).xx));
            const bool _e255 = burning_tree();
            float density_1 = (((f_9.x * fade_3) * (0.22 + (_e247 * 1.25))) * (_e255 ? 1.62 : 1.0));
            float absorb_1 = (1.0 - exp(((-(density_1) * ds_2) * 3.2)));
            sun_depth = 0.0;
            j = int(0);
            uint2 loop_bound_17 = uint2(4294967295u, 4294967295u);
            bool loop_init_17 = true;
            while(true) {
                if (all(loop_bound_17 == uint2(0u, 0u))) { break; }
                loop_bound_17 -= uint2(loop_bound_17.y == 0u, 1u);
                if (!loop_init_17) {
                    int _e306 = j;
                    j = asint(asuint(_e306) + asuint(int(1)));
                }
                loop_init_17 = false;
                int _e271 = j;
                if ((_e271 < int(5))) {
                } else {
                    break;
                }
                {
                    int _e274 = j;
                    float3 probe = (sample_pos + ((sun_3 * (0.085 + (0.15 * float(_e274)))) / extent_1));
                    if (!(any((probe < (0.0).xxx)))) {
                        local_43 = any((probe >= (1.0).xxx));
                    } else {
                        local_43 = true;
                    }
                    bool _e295 = local_43;
                    if (_e295) {
                        break;
                    }
                    float _e296 = sun_depth;
                    float4 _e300 = plume.SampleLevel(edge_sampler, probe, 0.0);
                    sun_depth = (_e296 + (0.15 * _e300.x));
                }
            }
            float _e308 = sun_depth;
            float lit_10 = exp((-3.2 * _e308));
            float tracer = clamp((f_9.y / f_9.x), 0.0, 1.0);
            float mist = smoothstep(0.37, 0.95, tracer);
            float hot_2 = (min(1.0, (tracer / 0.36)) * (1.0 - mist));
            float3 local_111 = float3((at_12.x - 3.0), at_12.y, (at_12.z - 2.0));
            const float3 _e338 = gas_uv(local_111);
            float4 gas = reactor.SampleLevel(edge_sampler, _e338, 0.0);
            float _e344 = frame.event.w;
            float radiant = (_e344 * min(1.0, ((0.51 * gas.x) + (0.86 * gas.y))));
            float _e362 = frame.flame.w;
            float3 glow_2 = (((float3(0.61, 0.147, 0.024) * _e362) * (pow(hot_2, 3.0) + (0.66 * radiant))) / ((0.54 + dot(local_111, local_111))).xxx);
            const float _e391 = daylight();
            float3 smoke = ((lerp(float3(0.029, 0.036, 0.042), lerp(float3(0.079, 0.081, 0.088), float3(0.51, 0.57, 0.6), mist), (lit_10 * 0.81)) * _e391) + glow_2);
            float3 _e394 = light_4;
            float _e395 = trans_1;
            light_4 = (_e394 + ((smoke * _e395) * absorb_1));
            float _e399 = trans_1;
            trans_1 = (_e399 * (1.0 - absorb_1));
            float _e403 = trans_1;
            if ((_e403 < 0.018)) {
                break;
            }
        }
    }
    float _e409 = trans_1;
    if ((_e409 == 1.0)) {
        return _e108;
    }
    float3 base_7 = _e108.xyz;
    float _e413 = trans_1;
    float3 _e415 = light_4;
    const float4 _e417 = output_rgb(((base_7 * _e413) + _e415));
    return _e417;
}

float4 through_gas(float3 point_9, float4 background_1)
{
    bool local_44 = (bool)0;
    bool local_45 = (bool)0;
    bool local_46 = (bool)0;
    bool local_47 = (bool)0;
    bool local_48 = (bool)0;
    float trans_2 = 1.0;
    float3 color_6 = (0.0).xxx;
    int i_15 = int(0);
    float extinction = (float)0;
    float visible_2 = (float)0;
    bool local_49 = (bool)0;
    bool local_50 = (bool)0;
    bool local_51 = (bool)0;
    bool local_52 = (bool)0;

    float _e5 = frame.event.z;
    if ((_e5 > 0.0)) {
        float _e13 = frame.event.w;
        local_44 = (_e13 > 0.0);
    } else {
        local_44 = false;
    }
    bool _e17 = local_44;
    if (_e17) {
        const float4 _e18 = thermal_pass(point_9, background_1);
        return _e18;
    }
    const float4 _e19 = smoke_layer(point_9, background_1);
    const float4 _e20 = discharge(point_9, _e19);
    float _e24 = frame.solar.w;
    if (!((_e24 == 0.0))) {
        float _e33 = frame.options.w;
        local_45 = (_e33 != 0.0);
    } else {
        local_45 = true;
    }
    bool _e37 = local_45;
    if (!(_e37)) {
        float _e44 = frame.landscape.w;
        local_46 = (_e44 == 2.0);
    } else {
        local_46 = true;
    }
    bool _e48 = local_46;
    if (!(_e48)) {
        float _e55 = frame.air.x;
        if ((_e55 == 0.0)) {
            float _e63 = frame.vortex.z;
            local_48 = (_e63 == 0.0);
        } else {
            local_48 = false;
        }
        bool _e67 = local_48;
        local_47 = _e67;
    } else {
        local_47 = true;
    }
    bool _e69 = local_47;
    if (_e69) {
        return _e20;
    }
    float4 _e72 = frame.camera_position_specular;
    float3 eye_3 = _e72.xyz;
    const float3 _e75 = safe_unit((point_9 - eye_3));
    float _e79 = frame.vortex.z;
    int steps_3 = ((_e79 > 0.0) ? int(24) : int(12));
    float _e88 = frame.vortex.z;
    float ds_3 = (min(((_e88 > 0.0) ? 18.0 : 34.0), length((point_9 - eye_3))) / float(steps_3));
    float4 _e101 = frame.light_direction_intensity;
    float forward = pow(max(0.0, dot(_e75, _e101.xyz)), 9.0);
    float4 _e110 = frame.light_color_ambient;
    float _e115 = frame.light_direction_intensity.w;
    float _e120 = frame.air.y;
    float3 beam_2 = (((_e110.xyz * _e115) * _e120) * (0.053 + (forward * 0.34)));
    float _e138 = frame.season.w;
    const float _e140 = daylight();
    float _e145 = frame.air.z;
    float3 fog_1 = ((lerp(float3(0.48, 0.6, 0.74), float3(0.96, 0.61, 0.29), _e138) * _e140) * (1.0 - (0.57 * _e145)));
    float _e154 = frame.weather.z;
    float _e158 = frame.vortex.w;
    float _e163 = frame.weather.x;
    float2 drift_2 = ((float2(_e154, _e158) * _e163) * 0.036);
    uint2 loop_bound_18 = uint2(4294967295u, 4294967295u);
    bool loop_init_18 = true;
    while(true) {
        if (all(loop_bound_18 == uint2(0u, 0u))) { break; }
        loop_bound_18 -= uint2(loop_bound_18.y == 0u, 1u);
        if (!loop_init_18) {
            int _e413 = i_15;
            i_15 = asint(asuint(_e413) + asuint(int(1)));
        }
        loop_init_18 = false;
        int _e174 = i_15;
        if ((_e174 < steps_3)) {
        } else {
            break;
        }
        {
            int _e176 = i_15;
            float3 p_42 = (eye_3 + (_e75 * ((float(_e176) + 0.5) * ds_3)));
            const float _e187 = smooth_noise(((p_42.xz * 0.23) - drift_2));
            float density_2 = ((0.45 + _e187) * exp((-0.38 * max(0.0, p_42.y))));
            float _e200 = frame.air.x;
            float _e205 = frame.air.x;
            extinction = (((density_2 * _e200) * _e205) * 0.21);
            float _e213 = frame.vortex.z;
            if ((_e213 > 0.0)) {
                float4 _e219 = frame.vortex;
                float2 delta_6 = (p_42.xz - _e219.xy);
                float radius_8 = length(delta_6);
                float omega = (64.0 / max(16.0, dot(delta_6, delta_6)));
                float _e241 = frame.weather.x;
                float angle_1 = (atan2(delta_6.y, (delta_6.x + 1e-5)) - (lerp(4.0, omega, smoothstep(4.0, 6.0, radius_8)) * _e241));
                float phase_3 = (((angle_1 * 2.0) + (radius_8 * 2.6)) - (p_42.y * 3.1));
                const float _e267 = smooth_noise(float2(((radius_8 * 4.0) + (sin(angle_1) * 2.0)), ((p_42.y * 6.0) + (cos(angle_1) * 2.0))));
                float spray = smoothstep(-0.2, 1.3, (sin(phase_3) + (_e267 * 0.85)));
                float wall_1 = ((radius_8 - 1.08) - (0.32 * max(0.0, p_42.y)));
                float _e283 = extinction;
                extinction = (_e283 + ((exp(((-(wall_1) * wall_1) * 2.5)) * (0.06 + (0.93 * spray))) * smoothstep(0.52, 1.18, radius_8)));
            }
            float _e300 = extinction;
            float opacity_1 = (1.0 - exp((-(ds_3) * _e300)));
            visible_2 = 1.0;
            float _e310 = frame.air.y;
            if ((_e310 > 0.0)) {
                float _e318 = frame.options.x;
                local_49 = (_e318 > 0.0);
            } else {
                local_49 = false;
            }
            bool _e322 = local_49;
            if (_e322) {
                float4x4 _e325 = frame.sun;
                float4 sun_4 = mul(float4(p_42, 1.0), _e325);
                float2 uv_26 = ((sun_4.xy * float2(0.5, -0.5)) + (0.5).xx);
                uint2 size_11 = NagaDepthDimensions2D(shadow_map);
                if (all((uv_26 >= (0.0).xx))) {
                    local_50 = all((uv_26 < (1.0).xx));
                } else {
                    local_50 = false;
                }
                bool _e350 = local_50;
                if (_e350) {
                    local_51 = (sun_4.z > 0.0);
                } else {
                    local_51 = false;
                }
                bool _e357 = local_51;
                if (_e357) {
                    local_52 = (sun_4.z < 1.0);
                } else {
                    local_52 = false;
                }
                bool _e364 = local_52;
                if (_e364) {
                    float _e373 = shadow_map.Load(int3(naga_f2i32((uv_26 * float2(size_11))), int(0))).x;
                    visible_2 = step((sun_4.z - 0.0005), _e373);
                }
            }
            float4 _e377 = frame.flame;
            float3 d_18 = ((p_42 - _e377.xyz) - float3(0.0, 0.6, 0.0));
            float3 _e385 = color_6;
            float _e386 = trans_2;
            float _e388 = visible_2;
            float _e398 = frame.flame.w;
            color_6 = (_e385 + ((_e386 * opacity_1) * ((fog_1 + (beam_2 * _e388)) + ((float3(1.0, 0.31, 0.047) * _e398) / ((0.6 + dot(d_18, d_18))).xxx))));
            float _e408 = trans_2;
            trans_2 = (_e408 * (1.0 - opacity_1));
        }
    }
    float3 base_8 = _e20.xyz;
    float3 _e416 = color_6;
    float _e417 = trans_2;
    const float4 _e420 = output_rgb((_e416 + (_e417 * base_8)));
    return _e420;
}

float3 mirror_color(float2 pixel, float2 distortion)
{
    float3 c_10 = (float3)0;

    float4 _e4 = frame.viewport;
    float2 uv_27 = (pixel / _e4.xy);
    float2 edge_8 = min(uv_27, ((1.0).xx - uv_27));
    float factor_1 = smoothstep(0.0, 0.08, min(edge_8.x, edge_8.y));
    float2 uv2_ = (uv_27 + ((distortion * float2(0.065, -0.1)) * factor_1));
    float4 _e26 = mirror_map.SampleLevel(edge_sampler, uv2_, 0.0);
    c_10 = _e26.xyz;
    float _e32 = frame.options.y;
    if ((_e32 == 0.0)) {
        float3 _e35 = c_10;
        c_10 = pow(_e35, (2.2).xxx);
    }
    float3 _e39 = c_10;
    return _e39;
}

float2 pool_uv(float2 xz)
{
    float4 _e3 = frame.pool;
    float4 _e8 = frame.pool;
    return (((xz - _e3.xy) * _e8.zw) + (0.5).xx);
}

float bottom_depth(float2 uv_9)
{
    int2 dims_2 = int2(NagaDepthDimensions2D(bed_depth));
    int2 texel_3 = clamp(naga_f2i32((uv_9 * float2(dims_2))), (int(0)).xx, asint(asuint(dims_2) - asuint((int(1)).xx)));
    float _e15 = bed_depth.Load(int3(texel_3, int(0))).x;
    return ((_e15 * 16.0) - 0.1);
}

float3 underwater(float3 p_23, float3 dir_10, float3 tint_4, float shade)
{
    float travel = 0.0;
    float2 at = (float2)0;
    bool hit = false;
    uint i_16 = 0u;
    bool local_53 = (bool)0;
    bool local_54 = (bool)0;
    float3 bed = (float3)0;

    const float2 _e5 = pool_uv(p_23.xz);
    float _e10 = frame.weather.w;
    float offset_3 = (p_23.y - _e10);
    float down = max(0.12, -(dir_10.y));
    float4 _e19 = frame.pool;
    float2 drift_3 = (dir_10.xz * _e19.zw);
    float2 remaining_2 = ((drift_3 > (0.0).xx) ? ((1.0).xx - _e5) : _e5);
    float2 wall_2 = (remaining_2 / max(abs(drift_3), (1e-6).xx));
    float limit = max(0.0, min(6.0, min(wall_2.x, wall_2.y)));
    float3 deep = lerp(float3(0.006, 0.12, 0.17), (tint_4 * float3(0.1, 0.22, 0.28)), 0.52);
    at = _e5;
    uint2 loop_bound_19 = uint2(4294967295u, 4294967295u);
    bool loop_init_19 = true;
    while(true) {
        if (all(loop_bound_19 == uint2(0u, 0u))) { break; }
        loop_bound_19 -= uint2(loop_bound_19.y == 0u, 1u);
        if (!loop_init_19) {
            uint _e91 = i_16;
            i_16 = (_e91 + 1u);
        }
        loop_init_19 = false;
        uint _e59 = i_16;
        if ((_e59 < 20u)) {
        } else {
            break;
        }
        {
            float2 _e62 = at;
            const float _e63 = bottom_depth(_e62);
            float _e66 = travel;
            float gap = (((_e63 + offset_3) / down) - _e66);
            if (!((gap <= 0.001))) {
                float _e73 = travel;
                local_53 = (_e73 >= limit);
            } else {
                local_53 = true;
            }
            bool _e76 = local_53;
            if (_e76) {
                hit = true;
                break;
            }
            float _e78 = travel;
            float _e79 = travel;
            travel = min(limit, (_e78 + min(gap, (0.031 + (0.28 * _e79)))));
            float _e87 = travel;
            at = (_e5 + (drift_3 * _e87));
        }
    }
    bool _e93 = hit;
    if (!(!(_e93))) {
        float2 _e98 = at;
        const float _e99 = bottom_depth(_e98);
        local_54 = (_e99 > 15.8);
    } else {
        local_54 = true;
    }
    bool _e103 = local_54;
    if (_e103) {
        return deep;
    }
    float2 _e106 = at;
    float4 _e108 = bed_color.SampleLevel(edge_sampler, _e106, 0.0);
    bed = _e108.xyz;
    float _e114 = frame.options.y;
    if ((_e114 == 0.0)) {
        float3 _e117 = bed;
        bed = pow(_e117, (2.2).xxx);
    }
    float t_11 = frame.weather.x;
    float _e127 = travel;
    float2 floor_pos = (p_23.xz + (dir_10.xz * _e127));
    float2 phase_4 = ((floor_pos * 13.0) + float2(sin(((6.0 * floor_pos.y) + t_11)), cos(((8.0 * floor_pos.x) - t_11))));
    float bands_1 = ((sin((phase_4.x + (t_11 * 1.1))) + sin((phase_4.y - (t_11 * 1.3)))) + (0.6 * cos((dot(phase_4, float2(0.8, 0.66)) + t_11))));
    float _e172 = frame.light_direction_intensity.w;
    float caustic = ((exp((-6.0 * abs(bands_1))) * shade) * min((_e172 * 0.42), 1.0));
    float3 _e178 = bed;
    bed = (_e178 * (0.86 + (0.58 * caustic)));
    float murk_1 = frame.volume.y;
    float3 extinction_2 = (float3(4.4, 1.05, 0.63) + ((float3(7.5, 6.0, 5.1) * murk_1) * murk_1));
    float _e200 = travel;
    float3 trans_4 = exp((-(extinction_2) * _e200));
    float3 scatter_2 = lerp(deep, float3(0.075, 0.19, 0.155), murk_1);
    float3 _e208 = bed;
    return ((_e208 * trans_4) + (scatter_2 * ((1.0).xxx - trans_4)));
}

float3 celestial_trail(float3 p_24, float3 n_6, float3 v_12, float shade_1)
{
    float _e7 = frame.optics.x;
    if ((_e7 == 0.0)) {
        return (0.0).xxx;
    }
    float t_12 = frame.weather.x;
    float4 _e18 = frame.light_direction_intensity;
    float3 l_4 = _e18.xyz;
    float2 capillary = float2(sin((dot(p_24.xz, float2(31.0, 83.0)) + (t_12 * 4.9))), cos((dot(p_24.xz, float2(19.0, -103.0)) + (t_12 * 6.8))));
    float3 micro_1 = normalize((n_6 + (float3(capillary.x, 0.0, capillary.y) * 0.024)));
    float3 ray_6 = reflect(-(v_12), micro_1);
    float3 delta_7 = (ray_6 - l_4);
    float lateral = dot(delta_7.xz, float2(-(l_4.z), l_4.x));
    float streak = exp((((-(lateral) * lateral) * 570.0) - ((delta_7.y * delta_7.y) * 58.0)));
    float glint = exp((-(dot(delta_7, delta_7)) * 468.0));
    const float _e73 = ridge_height(l_4, 0.0);
    const float _e75 = ridge_height(l_4, 1.0);
    const float _e77 = ridge_height(l_4, 2.0);
    float ridge_1 = max(_e73, max(_e75, _e77));
    float exposure_1 = smoothstep((ridge_1 - 0.04), (ridge_1 + 0.04), l_4.y);
    float _e89 = frame.light_direction_intensity.w;
    float energy = ((min(1.0, (_e89 * 2.7)) * shade_1) * exposure_1);
    float _e116 = frame.solar.y;
    float3 tint_11 = ((_e116 >= 0.0) ? lerp(float3(1.0, 0.42, 0.11), float3(1.0, 0.97, 0.9), smoothstep(0.2, 0.7, l_4.y)) : float3(0.54, 0.78, 1.0));
    float _e130 = frame.weather.y;
    return (((tint_11 * ((0.43 * streak) + (1.24 * glint))) * energy) * (1.0 - (0.78 * _e130)));
}

float4 crystal(float2 p_25, float clock, float pixel_1)
{
    float best = 4.0;
    float second = 4.0;
    float ribs = 0.0;
    float axis_1 = 0.0;
    int i_17 = int(-1);
    int j_1 = (int)0;

    const float _e5 = smooth_noise((p_25 * 655.0));
    const float _e8 = smooth_noise((p_25 * 35.0));
    const float _e14 = smooth_noise(((p_25 * 29.0) + (13.0).xx));
    float2 w_6 = (float2(_e8, _e14) - (0.5).xx);
    float2 q_11 = (((p_25 + (0.006 * w_6)) + ((0.00038 * _e5)).xx) * 6.8);
    uint2 loop_bound_20 = uint2(4294967295u, 4294967295u);
    bool loop_init_20 = true;
    while(true) {
        if (all(loop_bound_20 == uint2(0u, 0u))) { break; }
        loop_bound_20 -= uint2(loop_bound_20.y == 0u, 1u);
        if (!loop_init_20) {
            int _e247 = i_17;
            i_17 = asint(asuint(_e247) + asuint(int(1)));
        }
        loop_init_20 = false;
        int _e38 = i_17;
        if ((_e38 <= int(1))) {
        } else {
            break;
        }
        {
            j_1 = int(-1);
            uint2 loop_bound_21 = uint2(4294967295u, 4294967295u);
            bool loop_init_21 = true;
            while(true) {
                if (all(loop_bound_21 == uint2(0u, 0u))) { break; }
                loop_bound_21 -= uint2(loop_bound_21.y == 0u, 1u);
                if (!loop_init_21) {
                    int _e244 = j_1;
                    j_1 = asint(asuint(_e244) + asuint(int(1)));
                }
                loop_init_21 = false;
                int _e43 = j_1;
                if ((_e43 <= int(1))) {
                } else {
                    break;
                }
                {
                    int _e47 = i_17;
                    int _e49 = j_1;
                    float2 id_1 = (floor(q_11) + float2(float(_e47), float(_e49)));
                    const float _e56 = noise2_((id_1 + (7.86).xx));
                    const float _e60 = noise2_(id_1);
                    const float _e64 = noise2_((id_1 - (3.61).xx));
                    float2 origin_1 = ((id_1 + (0.15).xx) + (0.7 * float2(_e60, _e64)));
                    float2 delta_8 = (q_11 - origin_1);
                    float radius_9 = length(delta_8);
                    if ((radius_9 > 1.3)) {
                        continue;
                    }
                    float polar = (atan2(delta_8.y, delta_8.x) + (_e56 * 4.0));
                    float sector = floor(((polar * 0.95492965) + 0.5));
                    float a_11 = (polar - (sector * 1.0471976));
                    float2 local_112 = (radius_9 * float2(cos(a_11), abs(sin(a_11))));
                    const float _e96 = noise2_((id_1 + ((sector * 1.72)).xx));
                    float pitch_4 = (0.033 + (0.064 * _e96));
                    float branch = (local_112.x - (0.57735 * local_112.y));
                    float line_1 = (((branch / pitch_4) + (0.37 * sin(((branch * 32.0) + (_e96 * 14.0))))) + (0.17 * sin((branch * 66.0))));
                    const float _e127 = noise2_(float2(floor((line_1 + 0.5)), (_e56 + sector)));
                    float tip_1 = (0.014 + ((0.035 + ((0.38 * _e127) * _e127)) * smoothstep(0.0, 0.38, local_112.x)));
                    float side_1 = (abs((frac((line_1 + 0.5)) - 0.5)) * pitch_4);
                    float angle_2 = (local_112.y - (0.58 * side_1));
                    float twig = (abs((frac((angle_2 * (44.0 + (20.0 * _e96)))) - 0.5)) * 0.018);
                    float spur = min(side_1, ((0.45 * side_1) + twig));
                    float gap_1 = min(local_112.y, (spur + min(0.075, (0.52 * max(0.0, (local_112.y - tip_1))))));
                    float d_19 = (((((radius_9 * (0.066 + (0.026 * _e96))) + (gap_1 * 0.67)) + (twig * 0.25)) + (_e56 * 0.04)) + (0.15 * smoothstep(0.86, 1.3, radius_9)));
                    float _e197 = best;
                    if ((d_19 < _e197)) {
                        float _e199 = best;
                        second = _e199;
                        best = d_19;
                        float width_4 = max(0.003, (pixel_1 * 6.8));
                        ribs = (((0.29 + (0.59 * _e127)) * (1.0 - smoothstep(0.0008, (0.005 + width_4), gap_1))) + ((0.45 * (1.0 - smoothstep(0.0, (0.003 + width_4), twig))) * (1.0 - smoothstep(0.005, 0.024, gap_1))));
                        float _e230 = ribs;
                        ribs = (_e230 + (0.47 * (1.0 - smoothstep(0.001, (0.006 + width_4), local_112.y))));
                        axis_1 = _e56;
                    } else {
                        float _e241 = second;
                        second = min(_e241, d_19);
                    }
                }
            }
        }
    }
    const float _e253 = smooth_noise((p_25 * float2(18.0, 12.0)));
    float bands_2 = (_e253 - 0.5);
    float _e258 = best;
    float age_1 = ((((clock + 0.077) - _e258) + (0.03 * bands_2)) + (0.003 * (_e5 - 0.5)));
    float _e270 = second;
    float _e271 = best;
    float seam_1 = (1.0 - smoothstep(0.0001, (0.00085 + pixel_1), (_e270 - _e271)));
    float _e277 = ribs;
    float _e278 = axis_1;
    return float4(age_1, _e277, seam_1, _e278);
}

float air_pockets(float2 uv_10, float pixel_2)
{
    float2 id_2 = floor(uv_10);
    const float _e6 = noise2_((id_2 + (9.0).xx));
    const float _e11 = noise2_(id_2);
    const float _e15 = noise2_((id_2 + (1.0).xx));
    float2 q_12 = ((frac(uv_10) - (0.22).xx) - (0.56 * float2(_e11, _e15)));
    float r_16 = (0.024 + (((0.155 * _e6) * _e6) * _e6));
    float d_20 = length(q_12);
    float aa = max(0.009, pixel_2);
    float ring = (1.0 - smoothstep(0.005, (0.013 + aa), abs((d_20 - r_16))));
    float cap_1 = (1.0 - smoothstep((r_16 - aa), (r_16 + aa), d_20));
    float shine = (1.0 - smoothstep(0.0, ((0.48 * r_16) + aa), length((q_12 + (float2(0.36, 0.43) * r_16)))));
    return (smoothstep(0.44, 0.81, _e6) * (((0.64 * ring) + (1.55 * shine)) - (0.34 * cap_1)));
}

float4 boil(float2 uv_11, float t_2, float heat)
{
    float4 domes = (0.0).xxxx;
    int i_18 = int(-1);
    int j_2 = (int)0;

    uint2 loop_bound_22 = uint2(4294967295u, 4294967295u);
    bool loop_init_22 = true;
    while(true) {
        if (all(loop_bound_22 == uint2(0u, 0u))) { break; }
        loop_bound_22 -= uint2(loop_bound_22.y == 0u, 1u);
        if (!loop_init_22) {
            int _e156 = i_18;
            i_18 = asint(asuint(_e156) + asuint(int(1)));
        }
        loop_init_22 = false;
        int _e8 = i_18;
        if ((_e8 <= int(1))) {
        } else {
            break;
        }
        {
            j_2 = int(-1);
            uint2 loop_bound_23 = uint2(4294967295u, 4294967295u);
            bool loop_init_23 = true;
            while(true) {
                if (all(loop_bound_23 == uint2(0u, 0u))) { break; }
                loop_bound_23 -= uint2(loop_bound_23.y == 0u, 1u);
                if (!loop_init_23) {
                    int _e153 = j_2;
                    j_2 = asint(asuint(_e153) + asuint(int(1)));
                }
                loop_init_23 = false;
                int _e13 = j_2;
                if ((_e13 <= int(1))) {
                } else {
                    break;
                }
                {
                    int _e17 = i_18;
                    int _e19 = j_2;
                    float2 id_3 = (floor(uv_11) + float2(float(_e17), float(_e19)));
                    const float _e23 = noise2_(id_3);
                    const float _e27 = noise2_((id_3 + (2.72).xx));
                    float age_2 = frac(((t_2 * (0.67 + (_e27 * 1.41))) + _e23));
                    float2 q_13 = ((((uv_11 - id_3) - (0.16).xx) - (0.68 * float2(_e23, _e27))) - (0.064 * float2(sin(((t_2 * 7.0) + (_e23 * 21.0))), cos(((t_2 * 6.0) + (_e27 * 35.0))))));
                    float r_17 = length(q_13);
                    const float _e63 = noise2_((id_3 + (3.1).xx));
                    float power_1 = smoothstep(0.0, 0.22, (heat - (0.78 * _e63)));
                    float size_12 = (0.028 + ((0.22 + (_e23 * 0.235)) * smoothstep(0.0, 0.75, age_2)));
                    float d_21 = (r_17 / size_12);
                    float cap_2 = (((1.0 - smoothstep(0.9, 1.04, d_21)) * (1.0 - smoothstep(0.71, 0.79, age_2))) * power_1);
                    float ring_1 = (((((1.0 - smoothstep(0.002, 0.047, abs(((r_17 - size_12) - ((age_2 - 0.74) * 1.7))))) * smoothstep(0.72, 0.79, age_2)) * (1.0 - age_2)) * 3.8) * power_1);
                    float shine_1 = pow(max(0.0, (1.0 - length(((q_13 / (size_12).xx) - float2(-0.29, -0.47))))), 12.0);
                    float rim_2 = smoothstep(0.68, 0.98, d_21);
                    float4 _e131 = domes;
                    domes = (_e131 + float4(((((q_13 / (size_12).xx) * 0.41) * cap_2) + ((ring_1 * q_13) * 0.25)), cap_2, ((((shine_1 * 3.2) + (rim_2 * 0.59)) * cap_2) + (0.34 * ring_1))));
                }
            }
        }
    }
    float4 _e158 = domes;
    return _e158;
}

float4 shade_pool(VertexOutput input_2)
{
    float4 ice = float4(-1.0, 0.0, 0.0, 0.0);
    float2 ripple = (float2)0;
    float4 peaks = (0.0).xxxx;
    float3 r_2 = (float3)0;
    float3 reflected_light = (float3)0;
    bool local_55 = (bool)0;
    float3 pool = (float3)0;
    float3 specular_1 = (float3)0;
    float foam = 0.0;
    float3 result = (float3)0;

    float3 p_43 = input_2.world_position;
    float t_13 = frame.weather.x;
    float2 uv_28 = input_2.local_normal.xy;
    const float2 _e10 = water_uv(uv_28);
    float4 state = water_map.SampleLevel(albedo_sampler, _e10, 0.0);
    float2 grad_1 = (((state.yz * 255.0) - (128.0).xx) / (150.0).xx);
    float2 wave_3 = float2((sin((((11.0 * p_43.x) + (6.0 * p_43.z)) + (t_13 * 2.5))) + cos(((16.0 * p_43.z) - (t_13 * 3.7)))), (sin((((18.0 * p_43.z) - (5.0 * p_43.x)) + (t_13 * 2.0))) + cos(((7.0 * p_43.x) + (t_13 * 2.2)))));
    const float2 _e61 = flow(p_43);
    const float _e69 = smooth_noise(((p_43.xz * 12.0) - ((_e61 * t_13) * 0.27)));
    const float _e78 = smooth_noise(((p_43.zx * 17.0) - ((_e61.yx * t_13) * 0.22)));
    float2 tiny = (float2(_e69, _e78) - (0.5).xx);
    float phase_5 = frame.optics.z;
    float speed = length(_e61);
    float2 _e89 = fwidth(p_43.xz);
    float pixel_4 = max(1e-5, (length(_e89) * 0.58));
    if ((phase_5 < 0.0)) {
        float wall_3 = (2.0 * max(abs((uv_28.x - 0.5)), abs((uv_28.y - 0.5))));
        const float4 _e120 = crystal(p_43.xz, ((wall_3 - 1.15) - (phase_5 * 1.32)), pixel_4);
        ice = _e120;
    }
    float _e126 = ice.x;
    float frozen = smoothstep((-0.002 - pixel_4), (0.002 + pixel_4), _e126);
    float2 along_1 = (_e61 / (max(speed, 0.001)).xx);
    float x_6 = dot(p_43.xz, along_1);
    float z_3 = dot(p_43.xz, float2(-(along_1.y), along_1.x));
    float fetch = smoothstep(0.1, 8.0, speed);
    float chop = ((sin((((14.0 * x_6) + (1.6 * sin((z_3 * 3.0)))) - (10.0 * t_13))) + (0.67 * sin((((28.0 * x_6) - (7.0 * z_3)) - (14.0 * t_13))))) + (0.29 * sin((((53.0 * x_6) + (14.0 * z_3)) - (18.0 * t_13)))));
    ripple = ((((grad_1 * 1.35) + (wave_3 * 0.004)) + (fetch * ((tiny * 0.16) + ((along_1 * 0.063) * chop)))) * (1.0 - frozen));
    if ((frozen > 0.0)) {
        const float _e201 = smooth_noise((p_43.xz * 36.0));
        const float _e205 = smooth_noise((p_43.zx * 31.0));
        float2 slope_7 = (float2(_e201, _e205) - (0.5).xx);
        float2 _e210 = ripple;
        float _e214 = ice.w;
        float _e218 = ice.y;
        ripple = (_e210 + (frozen * ((slope_7 * 0.021) + (float2((_e214 - 0.5), (_e218 - 0.3)) * 0.016))));
    }
    if ((phase_5 > 0.0)) {
        const float4 _e235 = boil((p_43.xz * 8.0), t_13, phase_5);
        const float4 _e244 = boil(((p_43.xz * 18.7) + (3.0).xx), (t_13 * 1.33), phase_5);
        peaks = (_e235 + (_e244 * 0.72));
        float2 _e248 = ripple;
        float4 _e249 = peaks;
        ripple = (_e248 + (_e249.xy + (phase_5 * ((tiny * 0.18) + (wave_3 * 0.045)))));
    }
    float _e260 = ripple.x;
    float _e263 = ripple.y;
    float3 n_19 = normalize(float3(-(_e260), 1.0, -(_e263)));
    float4 _e270 = frame.camera_position_specular;
    const float3 _e273 = safe_unit((_e270.xyz - p_43));
    float _e277 = frame.landscape.w;
    bool submerged = (_e277 == 2.0);
    r_2 = reflect(-(_e273), n_19);
    if (submerged) {
        r_2 = refract(-(_e273), -(n_19), 1.333);
        float3 _e287 = r_2;
        float3 _e288 = r_2;
        if ((dot(_e287, _e288) < 0.001)) {
            const float _e296 = daylight();
            const float4 _e298 = output_rgb((float3(0.024, 0.24, 0.31) * _e296));
            return _e298;
        }
    }
    if (!(submerged)) {
        float _e306 = frame.viewport.z;
        local_55 = (_e306 == 0.0);
    } else {
        local_55 = true;
    }
    bool _e310 = local_55;
    if (_e310) {
        float3 _e311 = r_2;
        const float3 _e312 = sky_color(_e311);
        reflected_light = _e312;
    } else {
        float2 _e315 = ripple;
        const float3 _e316 = mirror_color(input_2.clip_position.xy, _e315);
        reflected_light = _e316;
    }
    if (submerged) {
        float3 _e317 = reflected_light;
        const float _e324 = daylight();
        const float4 _e327 = output_rgb(((_e317 * 0.84) + (float3(0.02, 0.12, 0.13) * _e324)));
        return _e327;
    }
    float4 _e330 = frame.light_direction_intensity;
    float3 l_5 = normalize(_e330.xyz);
    float fresnel_1 = (0.072 + (0.89 * pow((1.0 - clamp(dot(_e273, n_19), 0.0, 1.0)), 3.6)));
    const float _e348 = visibility(p_43, max(0.0, dot(n_19, l_5)));
    pool = (lerp(float3(0.008, 0.091, 0.133), input_2.color.xyz, 0.32) * (0.55 + (0.3 * _e348)));
    float _e366 = frame.volume.w;
    if ((_e366 > 0.0)) {
        float3 dir_13 = refract(-(_e273), n_19, 0.751);
        const float3 _e374 = underwater(p_43, dir_13, input_2.color.xyz, _e348);
        pool = _e374;
    }
    float3 _e375 = r_2;
    float _e385 = frame.light_direction_intensity.w;
    specular_1 = (((pow(max(0.0, dot(_e375, l_5)), 320.0) * _e348) * _e385)).xxx;
    float _e392 = frame.solar.w;
    if ((_e392 > 0.0)) {
        const float3 _e395 = celestial_trail(p_43, n_19, _e273, _e348);
        float3 _e399 = specular_1;
        specular_1 = ((_e395 * (1.0 - frozen)) + (_e399 * frozen));
    }
    float _e407 = frame.volume.z;
    if ((_e407 > 0.0)) {
        const float _e416 = smooth_noise(((p_43.xz * 86.0) + (wave_3 * 0.64)));
        const float _e425 = smooth_noise(((p_43.xz * 14.0) + (grad_1 * 1.4)));
        float bubbles = ((0.46 * _e416) + (0.54 * _e425));
        foam = (smoothstep(0.035, 0.69, (state.w * (0.14 + (1.4 * bubbles)))) * (0.33 + (0.67 * smoothstep(0.24, 0.67, bubbles))));
    }
    const float3 _e446 = fire_light(p_43, n_19);
    float3 _e447 = r_2;
    float4 _e450 = frame.flame;
    const float3 _e458 = safe_unit(((_e450.xyz + float3(0.0, 0.55, 0.0)) - p_43));
    float3 fire = (_e446 * (0.13 + (2.6 * pow(max(0.0, dot(_e447, _e458)), 64.0))));
    float3 _e469 = pool;
    const float _e470 = daylight();
    float3 _e472 = reflected_light;
    float3 _e474 = specular_1;
    float3 clear = ((lerp((_e469 * _e470), _e472, fresnel_1) + _e474) + fire);
    const float _e486 = daylight();
    float _e488 = foam;
    result = lerp(clear, ((float3(0.86, 0.97, 1.0) * (0.58 + (0.39 * _e348))) * _e486), (_e488 * 0.95));
    if ((frozen > 0.0)) {
        float _e496 = ice.x;
        float age_3 = smoothstep(0.0, 0.21, _e496);
        float2 under = (p_43.xz - (_e273.xz * 0.012));
        const float _e508 = smooth_noise((p_43.xz * 15.0));
        const float _e514 = smooth_noise((p_43.xz * 64.0));
        const float _e521 = smooth_noise((p_43.xz * 317.0));
        float cloud = (((_e508 * 0.55) + (_e514 * 0.3)) + (_e521 * 0.15));
        const float _e529 = air_pockets((under * 48.0), (pixel_4 * 48.0));
        const float _e534 = air_pockets((under * 113.0), (pixel_4 * 113.0));
        float air_1 = (_e529 + (0.56 * _e534));
        float _e539 = ice.x;
        float ridge_2 = ((1.0 - smoothstep(0.0, 0.005, _e539)) * 0.25);
        float _e548 = ice.y;
        float _e552 = ice.z;
        float vein_1 = (((((0.31 * _e548) + (0.26 * _e552)) * (0.2 + cloud)) * (0.98 - (0.54 * age_3))) + ridge_2);
        const float _e565 = daylight();
        float light_6 = (_e565 * (0.52 + (0.48 * _e348)));
        float haze_1 = (age_3 * (0.08 + ((0.64 * cloud) * cloud)));
        float3 _e577 = pool;
        const float _e583 = daylight();
        float3 _e585 = reflected_light;
        float3 glass = lerp(((_e577 * float3(0.49, 0.72, 0.9)) * _e583), _e585, (0.15 + (0.72 * fresnel_1)));
        float3 _e597 = specular_1;
        float3 slab = (lerp(glass, (float3(0.39, 0.65, 0.78) * light_6), haze_1) + (_e597 * 0.36));
        float inclusion = (((0.03 + (0.48 * age_3)) * air_1) * (0.08 + cloud));
        float3 _e609 = result;
        result = lerp(_e609, (slab + ((float3(0.77, 0.94, 1.0) * light_6) * (vein_1 + inclusion))), frozen);
    }
    if ((phase_5 > 0.0)) {
        float3 _e621 = result;
        float _e623 = peaks.z;
        float _e632 = peaks.w;
        result = ((_e621 * (1.0 - (0.4 * min(1.0, _e623)))) + (_e632 * float3(0.83, 0.94, 1.0)));
    }
    float3 _e639 = result;
    const float4 _e640 = output_rgb(_e639);
    return _e640;
}

float3 rain_at(float3 world_2)
{
    bool local_56 = (bool)0;
    float2 wave = (0.0).xx;
    bool local_57 = (bool)0;
    int j_3 = int(-1);
    int i_19 = (int)0;
    bool local_58 = (bool)0;
    bool local_59 = (bool)0;

    float _e4 = frame.film_grid.w;
    if ((_e4 == 0.0)) {
        float _e10 = frame.viewport.w;
        return float3(_e10, 0.0, 0.0);
    }
    float4 _e17 = frame.film_grid;
    float _e23 = frame.film_grid.z;
    float2 grid_2 = ((world_2.xz - _e17.xy) * _e23);
    int2 cell_4 = naga_f2i32(floor(grid_2));
    if (!(any((cell_4 < (int(0)).xx)))) {
        local_56 = any((cell_4 >= RAIN_FILM_SIZE));
    } else {
        local_56 = true;
    }
    bool _e38 = local_56;
    if (_e38) {
        float _e42 = frame.viewport.w;
        return float3(_e42, 0.0, 0.0);
    }
    const float4 _e46 = rain_texel(cell_4);
    float height_11 = (dot(_e46.xy, float2(256.0, 1.0)) * 1.9921875);
    if ((world_2.y < (height_11 - 0.012))) {
        return (0.0).xxx;
    }
    if ((world_2.y > (height_11 + 0.012))) {
        float _e67 = frame.viewport.w;
        return float3(_e67, 0.0, 0.0);
    }
    if ((_e46.z > 0.08)) {
        float _e82 = frame.film_grid.z;
        local_57 = (_e82 >= 4.0);
    } else {
        local_57 = false;
    }
    bool _e86 = local_57;
    if (_e86) {
        uint2 loop_bound_24 = uint2(4294967295u, 4294967295u);
        bool loop_init_24 = true;
        while(true) {
            if (all(loop_bound_24 == uint2(0u, 0u))) { break; }
            loop_bound_24 -= uint2(loop_bound_24.y == 0u, 1u);
            if (!loop_init_24) {
                int _e156 = j_3;
                j_3 = asint(asuint(_e156) + asuint(int(1)));
            }
            loop_init_24 = false;
            int _e89 = j_3;
            if ((_e89 <= int(1))) {
            } else {
                break;
            }
            {
                i_19 = int(-1);
                uint2 loop_bound_25 = uint2(4294967295u, 4294967295u);
                bool loop_init_25 = true;
                while(true) {
                    if (all(loop_bound_25 == uint2(0u, 0u))) { break; }
                    loop_bound_25 -= uint2(loop_bound_25.y == 0u, 1u);
                    if (!loop_init_25) {
                        int _e153 = i_19;
                        i_19 = asint(asuint(_e153) + asuint(int(1)));
                    }
                    loop_init_25 = false;
                    int _e94 = i_19;
                    if ((_e94 <= int(1))) {
                    } else {
                        break;
                    }
                    {
                        int _e97 = i_19;
                        int _e98 = j_3;
                        int2 q_14 = asint(asuint(cell_4) + asuint(int2(_e97, _e98)));
                        if (!(any((q_14 < (int(0)).xx)))) {
                            local_58 = any((q_14 >= RAIN_FILM_SIZE));
                        } else {
                            local_58 = true;
                        }
                        bool _e111 = local_58;
                        if (_e111) {
                            continue;
                        }
                        const float4 _e112 = rain_texel(q_14);
                        if (!((_e112.w == 0.0))) {
                            local_59 = any((_e46.xy != _e112.xy));
                        } else {
                            local_59 = true;
                        }
                        bool _e124 = local_59;
                        if (_e124) {
                            continue;
                        }
                        float2 delta_9 = (grid_2 - (float2(q_14) + (0.5).xx));
                        float r_18 = max(0.001, length(delta_9));
                        float band_4 = ((r_18 - ((1.0 - _e112.w) * 1.12)) * 7.0);
                        float2 _e141 = wave;
                        wave = (_e141 + ((delta_9 / (r_18).xx) * ((band_4 * exp((-(band_4) * band_4))) * _e112.w)));
                    }
                }
            }
        }
    }
    float2 _e164 = wave;
    return float3((1.0 - exp((-3.2 * _e46.z))), (_e164 * 0.31));
}

Weathering ConstructWeathering(float3 arg0, float2 arg1, float arg2) {
    Weathering ret = (Weathering)0;
    ret.tint = arg0;
    ret.slope = arg1;
    ret.rough = arg2;
    return ret;
}

Weathering weathering(float3 p_26, float3 n_7, float roughness_1, float3 tint_5, float mode_2)
{
    Weathering out_2 = (Weathering)0;
    uint i_20 = 0u;
    bool local_60 = (bool)0;
    bool local_61 = (bool)0;
    uint i_21 = (uint)0;
    bool local_62 = (bool)0;
    bool local_63 = (bool)0;

    out_2 = ConstructWeathering(tint_5, (0.0).xx, roughness_1);
    if ((n_7.y < 0.44)) {
        Weathering _e12 = out_2;
        const Weathering weathering_1 = _e12;
        return weathering_1;
    }
    uint2 loop_bound_26 = uint2(4294967295u, 4294967295u);
    bool loop_init_26 = true;
    while(true) {
        if (all(loop_bound_26 == uint2(0u, 0u))) { break; }
        loop_bound_26 -= uint2(loop_bound_26.y == 0u, 1u);
        if (!loop_init_26) {
            uint _e291 = i_20;
            i_20 = (_e291 + 1u);
        }
        loop_init_26 = false;
        uint _e15 = i_20;
        uint _e19 = frame.history.x;
        if ((_e15 < _e19)) {
        } else {
            break;
        }
        {
            uint _e23 = i_20;
            Mark m_5 = frame.marks[_e23];
            float3 delta_10 = (p_26 - m_5.origin.xyz);
            float kind_2 = m_5.response.y;
            if ((kind_2 >= 6.0)) {
                continue;
            }
            bool soot = (kind_2 == 3.0);
            if (!((abs(delta_10.y) > (soot ? 0.42 : 0.018)))) {
                if (soot) {
                    local_61 = (delta_10.y > 0.105);
                } else {
                    local_61 = false;
                }
                bool _e50 = local_61;
                local_60 = _e50;
            } else {
                local_60 = true;
            }
            bool _e52 = local_60;
            if (_e52) {
                continue;
            }
            float2 q_15 = (delta_10.xz / (m_5.origin.w).xx);
            float d2_1 = dot(q_15, q_15);
            if ((d2_1 >= 1.0)) {
                continue;
            }
            const float _e64 = smooth_noise((p_26.xz * 53.0));
            const float _e67 = smooth_noise((q_15 * 6.8));
            float edge_9 = (0.76 + (0.38 * _e67));
            float r_19 = (sqrt(d2_1) / edge_9);
            float amount = (m_5.response.x * (1.0 - smoothstep(0.52, 0.98, r_19)));
            float2 axis_3 = (q_15 / (max(0.05, length(q_15))).xx);
            if ((kind_2 == 0.0)) {
                float fibre = sin((((74.0 * q_15.y) + (9.0 * q_15.x)) + (_e64 * 6.0)));
                float scratch_1 = (amount * (0.39 + (0.61 * smoothstep(-0.02, 0.72, fibre))));
                float3 _e110 = out_2.tint;
                out_2.tint = lerp(_e110, float3(0.58, 0.36, 0.16), scratch_1);
                float _e118 = out_2.rough;
                out_2.rough = lerp(_e118, 0.96, scratch_1);
                float2 _e122 = out_2.slope;
                out_2.slope = (_e122 + ((float2(0.12, 0.36) * scratch_1) * fibre));
            } else {
                if ((kind_2 == 1.0)) {
                    float rim_3 = exp(((-92.0 * (r_19 - 0.64)) * (r_19 - 0.64)));
                    float3 _e140 = out_2.tint;
                    out_2.tint = (_e140 * ((1.0 - (amount * 0.68)) + ((0.38 * m_5.response.x) * rim_3)));
                    float2 _e153 = out_2.slope;
                    out_2.slope = (_e153 - (axis_3 * ((0.63 * amount) - ((0.36 * rim_3) * m_5.response.x))));
                    float _e166 = out_2.rough;
                    out_2.rough = lerp(_e166, 0.89, amount);
                } else {
                    if ((kind_2 == 2.0)) {
                        float a_12 = atan2(q_15.y, (q_15.x + 1e-5));
                        const float _e180 = smooth_noise((q_15 * 5.0));
                        float rays = (abs(sin((((a_12 * 5.0) + (2.7 * _e180)) + (0.32 * _e64)))) * r_19);
                        float cracks = (1.0 - smoothstep(0.016, 0.067, rays));
                        float chips = (smoothstep(0.27, 0.76, _e64) * (1.0 - smoothstep(0.21, 0.68, r_19)));
                        float3 _e206 = out_2.tint;
                        out_2.tint = lerp(_e206, float3(0.024, 0.019, 0.017), min(1.0, (amount * (cracks + chips))));
                        float _e218 = out_2.rough;
                        out_2.rough = lerp(_e218, 0.98, amount);
                        float2 _e222 = out_2.slope;
                        out_2.slope = (_e222 + (((axis_3 * amount) * (chips - cracks)) * 0.43));
                    } else {
                        if (soot) {
                            float scorch = (amount * (0.71 + (0.29 * _e64)));
                            float3 charred = lerp(float3(0.014, 0.009, 0.007), float3(0.16, 0.047, 0.013), r_19);
                            float3 _e245 = out_2.tint;
                            out_2.tint = lerp(_e245, charred, (scorch * ((mode_2 == 1.0) ? 1.0 : 0.74)));
                            float _e255 = out_2.rough;
                            out_2.rough = lerp(_e255, 0.95, scorch);
                        } else {
                            if ((kind_2 == 4.0)) {
                                float3 _e261 = out_2.tint;
                                out_2.tint = (_e261 * (1.0 - (0.41 * amount)));
                                float _e269 = out_2.rough;
                                out_2.rough = lerp(_e269, 0.13, amount);
                            } else {
                                float3 _e274 = out_2.tint;
                                out_2.tint = lerp(_e274, (float3(0.64, 0.39, 0.15) * (0.72 + (_e64 * 0.48))), amount);
                                float _e287 = out_2.rough;
                                out_2.rough = lerp(_e287, 0.97, amount);
                            }
                        }
                    }
                }
            }
        }
    }
    uint _e296 = frame.history.x;
    i_21 = _e296;
    uint2 loop_bound_27 = uint2(4294967295u, 4294967295u);
    bool loop_init_27 = true;
    while(true) {
        if (all(loop_bound_27 == uint2(0u, 0u))) { break; }
        loop_bound_27 -= uint2(loop_bound_27.y == 0u, 1u);
        if (!loop_init_27) {
            uint _e491 = i_21;
            i_21 = (_e491 + 1u);
        }
        loop_init_27 = false;
        uint _e298 = i_21;
        uint _e302 = frame.history.x;
        uint _e306 = frame.history.y;
        if ((_e298 < (_e302 + _e306))) {
        } else {
            break;
        }
        {
            uint _e311 = i_21;
            Mark m_6 = frame.marks[_e311];
            float3 delta_11 = (p_26 - m_6.origin.xyz);
            float2 size_13 = float2(m_6.origin.w, m_6.response.x);
            float tag = floor((m_6.response.w * 0.5));
            float opacity_2 = (m_6.response.w - (2.0 * tag));
            if ((tag == 0.0)) {
                if (!((delta_11.y > 0.004))) {
                    local_62 = (delta_11.y < -0.75);
                } else {
                    local_62 = true;
                }
                bool _e344 = local_62;
                if (_e344) {
                    continue;
                }
                float2 edge_10 = max((abs(delta_11.xz) - size_13), (0.0).xx);
                float dist_2 = (dot(edge_10, edge_10) + (delta_11.y * delta_11.y));
                float falloff = (0.1 + (min(0.27, (size_13.x + size_13.y)) * 0.43));
                float3 _e366 = out_2.tint;
                out_2.tint = (_e366 * (1.0 - (opacity_2 * (1.0 - smoothstep(0.0, ((falloff * falloff) * 2.7), dist_2)))));
                continue;
            }
            if (!((abs(delta_11.y) > 0.018))) {
                local_63 = (dot(delta_11.xz, delta_11.xz) > dot(size_13, size_13));
            } else {
                local_63 = true;
            }
            bool _e391 = local_63;
            if (_e391) {
                continue;
            }
            float2 forward_1 = m_6.response.yz;
            float2 side_2 = float2(-(forward_1.y), forward_1.x);
            float2 q_16 = (float2(dot(delta_11.xz, side_2), dot(delta_11.xz, forward_1)) / size_13);
            float toe_1 = length(float2(q_16.x, ((q_16.y - 0.35) * 1.43)));
            float heel = length(float2((q_16.x * 1.14), ((q_16.y + 0.58) * 2.25)));
            float outer = min(toe_1, heel);
            float sole = (1.0 - smoothstep(0.81, 1.01, outer));
            float ridges = sin(((q_16.y * 24.0) - (abs(q_16.x) * 3.9)));
            float tread = (0.67 + (0.33 * smoothstep(-0.15, 0.44, ridges)));
            float imprint = ((opacity_2 * sole) * tread);
            float rim_4 = (opacity_2 * (1.0 - smoothstep(0.0, 0.2, abs((outer - 0.93)))));
            float3 _e456 = out_2.tint;
            out_2.tint = (_e456 * ((1.0 - (imprint * ((tag == 3.0) ? 0.48 : 0.72))) + (rim_4 * 0.24)));
            float2 _e470 = out_2.slope;
            out_2.slope = (_e470 + (((-(q_16.x) * side_2) * (0.56 * rim_4)) + (((forward_1 * 0.26) * ridges) * imprint)));
            if ((tag == 2.0)) {
                float _e487 = out_2.rough;
                out_2.rough = lerp(_e487, 0.12, imprint);
            }
        }
    }
    Weathering _e493 = out_2;
    const Weathering weathering_2 = _e493;
    return weathering_2;
}

bool gi_enabled()
{
    float _e3 = asfloat(gi.Load(12+0));
    return (_e3 > 0.0);
}

float3 gi_position(uint index_2)
{
    uint4 c_20 = asuint(gi.Load4(32));
    uint3 cell_5 = uint3(naga_mod(index_2, c_20.x), naga_mod(naga_div(index_2, c_20.x), c_20.y), naga_div(index_2, (c_20.x * c_20.y)));
    float _e21 = asfloat(gi.Load(12+16+0+index_2*1168+64));
    float _e28 = asfloat(gi.Load(12+32+0+index_2*1168+64));
    float _e35 = asfloat(gi.Load(12+48+0+index_2*1168+64));
    float3 shift = float3(_e21, _e28, _e35);
    float4 _e39 = asfloat(gi.Load4(0));
    float4 _e44 = asfloat(gi.Load4(16));
    return ((_e39.xyz + (float3(cell_5) * _e44.xyz)) + shift);
}

float2 gi_oct(float3 d_5)
{
    float2 q_17 = (d_5.xy / (max(((abs(d_5.x) + abs(d_5.y)) + abs(d_5.z)), 1e-9)).xx);
    const float2 _e19 = oct_sign(q_17);
    return ((((d_5.z >= 0.0) ? q_17 : (((1.0).xx - abs(q_17.yx)) * _e19)) * 0.5) + (0.5).xx);
}

float2 gi_seen_texel(uint index_3, int2 at_1)
{
    int2 t_3 = (int2)0;

    t_3 = at_1;
    int _e4 = t_3.x;
    if ((_e4 < int(0))) {
        int _e8 = t_3.x;
        int _e13 = t_3.y;
        t_3 = int2(asint(asuint(int(-1)) - asuint(_e8)), asint(asuint(int(15)) - asuint(_e13)));
    } else {
        int _e17 = t_3.x;
        if ((_e17 >= GI_VIS)) {
            int _e22 = t_3.x;
            int _e26 = t_3.y;
            t_3 = int2(asint(asuint(int(31)) - asuint(_e22)), asint(asuint(int(15)) - asuint(_e26)));
        }
    }
    int _e30 = t_3.y;
    if ((_e30 < int(0))) {
        int _e35 = t_3.x;
        int _e38 = t_3.y;
        t_3 = int2(asint(asuint(int(15)) - asuint(_e35)), asint(asuint(int(-1)) - asuint(_e38)));
    } else {
        int _e43 = t_3.y;
        if ((_e43 >= GI_VIS)) {
            int _e48 = t_3.x;
            int _e52 = t_3.y;
            t_3 = int2(asint(asuint(int(15)) - asuint(_e48)), asint(asuint(int(31)) - asuint(_e52)));
        }
    }
    int _e60 = t_3.y;
    int _e64 = t_3.x;
    uint _e68 = asuint(gi.Load(uint(asint(asuint(asint(asuint(_e60) * asuint(GI_VIS))) + asuint(_e64)))*4+144+index_3*1168+64));
    return (float2(_e68 & 0xFFFF, _e68 >> 16) / 65535.0);
}

float2 gi_seen(uint index_4, float3 d_6)
{
    const float2 _e2 = gi_oct(d_6);
    float2 p_44 = ((_e2 * 16.0) - (0.5).xx);
    int2 base_9 = naga_f2i32(floor(p_44));
    float2 f_10 = (p_44 - floor(p_44));
    const float2 _e12 = gi_seen_texel(index_4, base_9);
    const float2 _e17 = gi_seen_texel(index_4, asint(asuint(base_9) + asuint(int2(int(1), int(0)))));
    float2 a_13 = lerp(_e12, _e17, f_10.x);
    const float2 _e24 = gi_seen_texel(index_4, asint(asuint(base_9) + asuint(int2(int(0), int(1)))));
    const float2 _e29 = gi_seen_texel(index_4, asint(asuint(base_9) + asuint(int2(int(1), int(1)))));
    float2 b_10 = lerp(_e24, _e29, f_10.x);
    return lerp(a_13, b_10, f_10.y);
}

uint3 naga_f2u32(float3 value) {
    return uint3(clamp(value, 0.0, 4294967000.0));
}

GiSample gi_sample(float3 p_27, float3 n_8)
{
    GiSample out_3 = (GiSample)0;
    float total_1 = 0.0;
    float known = 0.0;
    uint i_22 = 0u;
    float w_1 = (float)0;
    uint k_2 = (uint)0;
    uint k_3 = 0u;

    uint4 _e5 = asuint(gi.Load4(32));
    float3 last = float3((_e5.xyz - (1u).xxx));
    float4 _e13 = asfloat(gi.Load4(0));
    float4 _e18 = asfloat(gi.Load4(16));
    float3 lattice = ((p_27 - _e13.xyz) / _e18.xyz);
    float3 outside = max(max(-(lattice), (lattice - last)), (0.0).xxx);
    float _e35 = asfloat(gi.Load(8+48));
    float fade_4 = (1.0 - (max(outside.x, max(outside.y, outside.z)) / _e35));
    if ((fade_4 <= 0.0)) {
        GiSample _e41 = out_3;
        const GiSample gisample = _e41;
        return gisample;
    }
    float _e45 = asfloat(gi.Load(0+48));
    float3 start_4 = (p_27 + (n_8 * _e45));
    float4 _e50 = asfloat(gi.Load4(0));
    float4 _e55 = asfloat(gi.Load4(16));
    float3 at_13 = clamp(((start_4 - _e50.xyz) / _e55.xyz), (0.0).xxx, last);
    uint4 _e64 = asuint(gi.Load4(32));
    uint3 cell_6 = min(naga_f2u32(at_13), (max(_e64.xyz, (2u).xxx) - (2u).xxx));
    float3 f_11 = (at_13 - float3(cell_6));
    uint2 loop_bound_28 = uint2(4294967295u, 4294967295u);
    bool loop_init_28 = true;
    while(true) {
        if (all(loop_bound_28 == uint2(0u, 0u))) { break; }
        loop_bound_28 -= uint2(loop_bound_28.y == 0u, 1u);
        if (!loop_init_28) {
            uint _e215 = i_22;
            i_22 = (_e215 + 1u);
        }
        loop_init_28 = false;
        uint _e81 = i_22;
        if ((_e81 < 8u)) {
        } else {
            break;
        }
        {
            uint _e84 = i_22;
            uint _e87 = i_22;
            uint _e92 = i_22;
            uint3 corner = uint3((_e84 & 1u), ((_e87 >> 1u) & 1u), (_e92 >> 2u));
            float3 w3_ = lerp(((1.0).xxx - f_11), f_11, float3(corner));
            float near_5 = ((w3_.x * w3_.y) * w3_.z);
            if ((near_5 <= 0.0)) {
                continue;
            }
            uint4 _e111 = asuint(gi.Load4(32));
            uint3 c_21 = min((cell_6 + corner), (_e111.xyz - (1u).xxx));
            uint _e121 = asuint(gi.Load(4+32));
            uint _e128 = asuint(gi.Load(0+32));
            uint index_5 = ((((c_21.z * _e121) + c_21.y) * _e128) + c_21.x);
            float state_1 = asfloat(gi.Load(12+0+0+index_5*1168+64));
            if ((state_1 == 0.0)) {
                continue;
            }
            float _e141 = known;
            known = (_e141 + near_5);
            if ((state_1 < 0.0)) {
                continue;
            }
            const float3 _e145 = gi_position(index_5);
            const float3 _e147 = safe_unit((_e145 - p_27));
            float side_3 = ((dot(_e147, n_8) * 0.5) + 0.5);
            w_1 = ((side_3 * side_3) + 0.05);
            float3 ray_7 = (start_4 - _e145);
            float _e162 = asfloat(gi.Load(4+48));
            float d_22 = (length(ray_7) / _e162);
            const float3 _e164 = safe_unit(ray_7);
            const float2 _e165 = gi_seen(index_5, _e164);
            if ((d_22 > _e165.x)) {
                float variance = max((_e165.y - (_e165.x * _e165.x)), 1e-5);
                float past = (d_22 - _e165.x);
                float chance = (variance / (variance + (past * past)));
                float _e180 = w_1;
                w_1 = (_e180 * ((chance * chance) * chance));
            }
            float _e184 = w_1;
            w_1 = (max(_e184, 1e-5) * near_5);
            float _e188 = total_1;
            float _e189 = w_1;
            total_1 = (_e188 + _e189);
            k_2 = 0u;
            uint2 loop_bound_29 = uint2(4294967295u, 4294967295u);
            bool loop_init_29 = true;
            while(true) {
                if (all(loop_bound_29 == uint2(0u, 0u))) { break; }
                loop_bound_29 -= uint2(loop_bound_29.y == 0u, 1u);
                if (!loop_init_29) {
                    uint _e212 = k_2;
                    k_2 = (_e212 + 1u);
                }
                loop_init_29 = false;
                uint _e193 = k_2;
                if ((_e193 < 9u)) {
                } else {
                    break;
                }
                {
                    uint _e197 = k_2;
                    float3 _e199 = out_3.sh[min(uint(_e197), 8u)];
                    uint _e204 = k_2;
                    float4 _e206 = asfloat(gi.Load4(_e204*16+0+index_5*1168+64));
                    float _e208 = w_1;
                    out_3.sh[min(uint(_e197), 8u)] = (_e199 + (_e206.xyz * _e208));
                }
            }
        }
    }
    float _e217 = total_1;
    if ((_e217 > 0.0)) {
        uint2 loop_bound_30 = uint2(4294967295u, 4294967295u);
        bool loop_init_30 = true;
        while(true) {
            if (all(loop_bound_30 == uint2(0u, 0u))) { break; }
            loop_bound_30 -= uint2(loop_bound_30.y == 0u, 1u);
            if (!loop_init_30) {
                uint _e233 = k_3;
                k_3 = (_e233 + 1u);
            }
            loop_init_30 = false;
            uint _e222 = k_3;
            if ((_e222 < 9u)) {
            } else {
                break;
            }
            {
                uint _e226 = k_3;
                float3 _e228 = out_3.sh[min(uint(_e226), 8u)];
                float _e229 = total_1;
                out_3.sh[min(uint(_e226), 8u)] = (_e228 / (_e229).xxx);
            }
        }
    }
    float _e236 = known;
    out_3.weight = (_e236 * min(fade_4, 1.0));
    GiSample _e240 = out_3;
    const GiSample gisample_1 = _e240;
    return gisample_1;
}

typedef float ret_Constructarray9_float_[9];
ret_Constructarray9_float_ Constructarray9_float_(float arg0, float arg1, float arg2, float arg3, float arg4, float arg5, float arg6, float arg7, float arg8) {
    float ret[9] = { arg0, arg1, arg2, arg3, arg4, arg5, arg6, arg7, arg8 };
    return ret;
}

float3 gi_eval(GiSample s_5, float3 n_9)
{
    float3 c_11 = (0.0).xxx;
    uint i_23 = 0u;

    float b_11[9] = Constructarray9_float_(0.282095, (0.488603 * n_9.y), (0.488603 * n_9.z), (0.488603 * n_9.x), ((1.092548 * n_9.x) * n_9.y), ((1.092548 * n_9.y) * n_9.z), (0.315392 * (((3.0 * n_9.z) * n_9.z) - 1.0)), ((1.092548 * n_9.x) * n_9.z), (0.546274 * ((n_9.x * n_9.x) - (n_9.y * n_9.y))));
    uint2 loop_bound_31 = uint2(4294967295u, 4294967295u);
    bool loop_init_31 = true;
    while(true) {
        if (all(loop_bound_31 == uint2(0u, 0u))) { break; }
        loop_bound_31 -= uint2(loop_bound_31.y == 0u, 1u);
        if (!loop_init_31) {
            uint _e63 = i_23;
            i_23 = (_e63 + 1u);
        }
        loop_init_31 = false;
        uint _e51 = i_23;
        if ((_e51 < 9u)) {
        } else {
            break;
        }
        {
            float3 _e54 = c_11;
            uint _e56 = i_23;
            uint _e58 = i_23;
            c_11 = (_e54 + (s_5.sh[min(uint(_e56), 8u)] * b_11[min(uint(_e58), 8u)]));
        }
    }
    float3 _e65 = c_11;
    return max(_e65, (0.0).xxx);
}

float3 gi_irradiance(GiSample s_6, float3 n_10)
{
    const float3 _e2 = gi_eval(s_6, n_10);
    float _e6 = asfloat(gi.Load(12+16));
    return (_e2 * _e6);
}

bool ibl_enabled()
{
    float _e3 = ibl.params.x;
    return (_e3 > 0.0);
}

float2 ibl_dfg_texel(uint x_1, uint y_1)
{
    uint i_32 = ((y_1 * IBL_LUT) + x_1);
    float4 e_1 = ibl.dfg[naga_div(i_32, 2u)];
    return (((i_32 & 1u) == 1u) ? e_1.zw : e_1.xy);
}

float2 ibl_dfg(float n_v_1, float roughness_2)
{
    float x_7 = (clamp(n_v_1, 0.0, 1.0) * 31.0);
    float y_3 = (clamp(roughness_2, 0.0, 1.0) * 31.0);
    uint x0_ = naga_f2u32(floor(x_7));
    uint y0_ = naga_f2u32(floor(y_3));
    uint x1_ = min((x0_ + 1u), 31u);
    uint y1_ = min((y0_ + 1u), 31u);
    float fx = (x_7 - float(x0_));
    float fy = (y_3 - float(y0_));
    const float2 _e27 = ibl_dfg_texel(x0_, y0_);
    const float2 _e28 = ibl_dfg_texel(x1_, y0_);
    float2 top = lerp(_e27, _e28, fx);
    const float2 _e30 = ibl_dfg_texel(x0_, y1_);
    const float2 _e31 = ibl_dfg_texel(x1_, y1_);
    float2 bottom_1 = lerp(_e30, _e31, fx);
    return lerp(top, bottom_1, fy);
}

AmbientResponse ConstructAmbientResponse(float3 arg0, float3 arg1, float3 arg2) {
    AmbientResponse ret = (AmbientResponse)0;
    ret.radiance = arg0;
    ret.specular = arg1;
    ret.specular_weight = arg2;
    return ret;
}

AmbientResponse ibl_response(float3 n_11, float3 v_13, float3 base_2, float metal_3, float roughness_3, float3 irradiance, float3 specular_2)
{
    float n_v_2 = clamp(dot(n_11, v_13), 0.0001, 1.0);
    float3 f0_1 = lerp((0.04).xxx, base_2, metal_3);
    const float2 _e14 = ibl_dfg(n_v_2, roughness_3);
    float ems = (1.0 - (_e14.x + _e14.y));
    float3 fss_ess = ((f0_1 * _e14.x) + (_e14.y).xxx);
    float3 f_avg = (f0_1 + (((1.0).xxx - f0_1) / (21.0).xxx));
    float3 fms_ems = (((fss_ess * f_avg) / ((1.0).xxx - (ems * f_avg))) * ems);
    float3 k_d = max((((1.0).xxx - fss_ess) - fms_ems), (0.0).xxx);
    const AmbientResponse ambientresponse = ConstructAmbientResponse((((fss_ess * specular_2) + (fms_ems * irradiance)) + (((base_2 * (1.0 - metal_3)) * k_d) * irradiance)), specular_2, fss_ess);
    return ambientresponse;
}

float ibl_min3_(float3 v_14)
{
    return min(v_14.x, min(v_14.y, v_14.z));
}

float ibl_probe_weight(uint k_4, float3 p_28)
{
    IblProbe probe_1 = ibl.probes[k_4];
    const float _e9 = ibl_min3_((p_28 - probe_1.box_min.xyz));
    const float _e13 = ibl_min3_((probe_1.box_max.xyz - p_28));
    float depth_4 = min(_e9, _e13);
    if ((depth_4 < 0.0)) {
        return 0.0;
    }
    if ((probe_1.box_min.w <= 0.0)) {
        return 1.0;
    }
    return min((depth_4 / probe_1.box_min.w), 1.0);
}

typedef float ret_Constructarray5_float_[5];
ret_Constructarray5_float_ Constructarray5_float_(float arg0, float arg1, float arg2, float arg3, float arg4) {
    float ret[5] = { arg0, arg1, arg2, arg3, arg4 };
    return ret;
}

typedef float ret_ibl_weights[5];
ret_ibl_weights ibl_weights(float3 p_29)
{
    float w_2[5] = Constructarray5_float_(1.0, 0.0, 0.0, 0.0, 0.0);
    float remaining_1 = 1.0;
    uint k_5 = 0u;

    float _e11 = ibl.params.z;
    uint count_2 = naga_f2u32(_e11);
    uint2 loop_bound_32 = uint2(4294967295u, 4294967295u);
    bool loop_init_32 = true;
    while(true) {
        if (all(loop_bound_32 == uint2(0u, 0u))) { break; }
        loop_bound_32 -= uint2(loop_bound_32.y == 0u, 1u);
        if (!loop_init_32) {
            uint _e30 = k_5;
            k_5 = (_e30 + 1u);
        }
        loop_init_32 = false;
        uint _e17 = k_5;
        if ((_e17 < count_2)) {
        } else {
            break;
        }
        {
            uint _e19 = k_5;
            const float _e20 = ibl_probe_weight(_e19, p_29);
            float _e21 = remaining_1;
            float x_8 = (_e20 * _e21);
            uint _e23 = k_5;
            w_2[min(uint((_e23 + 1u)), 4u)] = x_8;
            float _e27 = remaining_1;
            remaining_1 = (_e27 - x_8);
        }
    }
    float _e33 = remaining_1;
    w_2[0] = _e33;
    float _e34[5] = w_2;
    return _e34;
}

float3 ibl_sh(uint k_6, float3 n_12)
{
    float3 c_12 = (0.0).xxx;
    uint i_24 = 0u;

    float b_12[9] = Constructarray9_float_(0.282095, (0.488603 * n_12.y), (0.488603 * n_12.z), (0.488603 * n_12.x), ((1.092548 * n_12.x) * n_12.y), ((1.092548 * n_12.y) * n_12.z), (0.315392 * (((3.0 * n_12.z) * n_12.z) - 1.0)), ((1.092548 * n_12.x) * n_12.z), (0.546274 * ((n_12.x * n_12.x) - (n_12.y * n_12.y))));
    uint2 loop_bound_33 = uint2(4294967295u, 4294967295u);
    bool loop_init_33 = true;
    while(true) {
        if (all(loop_bound_33 == uint2(0u, 0u))) { break; }
        loop_bound_33 -= uint2(loop_bound_33.y == 0u, 1u);
        if (!loop_init_33) {
            uint _e69 = i_24;
            i_24 = (_e69 + 1u);
        }
        loop_init_33 = false;
        uint _e51 = i_24;
        if ((_e51 < 9u)) {
        } else {
            break;
        }
        {
            float3 _e54 = c_12;
            uint _e59 = i_24;
            float4 _e62 = ibl.sh[((k_6 * 9u) + _e59)];
            uint _e64 = i_24;
            c_12 = (_e54 + (_e62.xyz * b_12[min(uint(_e64), 8u)]));
        }
    }
    float3 _e71 = c_12;
    return max(_e71, (0.0).xxx);
}

float3 ibl_irradiance(float3 p_30, float3 n_13)
{
    float3 c_13 = (0.0).xxx;
    uint k_7 = 0u;
    bool local_64 = (bool)0;

    const float _e2[5] = ibl_weights(p_30);
    uint2 loop_bound_34 = uint2(4294967295u, 4294967295u);
    bool loop_init_34 = true;
    while(true) {
        if (all(loop_bound_34 == uint2(0u, 0u))) { break; }
        loop_bound_34 -= uint2(loop_bound_34.y == 0u, 1u);
        if (!loop_init_34) {
            uint _e35 = k_7;
            k_7 = (_e35 + 1u);
        }
        loop_init_34 = false;
        uint _e8 = k_7;
        float _e12 = ibl.params.z;
        if ((_e8 <= naga_f2u32(_e12))) {
        } else {
            break;
        }
        {
            uint _e15 = k_7;
            if (!((_e15 == 0u))) {
                uint _e21 = k_7;
                local_64 = (_e2[min(uint(_e21), 4u)] > 0.0);
            } else {
                local_64 = true;
            }
            bool _e26 = local_64;
            if (_e26) {
                float3 _e27 = c_13;
                uint _e28 = k_7;
                const float3 _e29 = ibl_sh(_e28, n_13);
                uint _e30 = k_7;
                c_13 = (_e27 + (_e29 * _e2[min(uint(_e30), 4u)]));
            }
        }
    }
    float3 _e37 = c_13;
    float _e41 = ibl.params.y;
    return (_e37 * _e41);
}

float3 ibl_parallax(uint k_8, float3 p_31, float3 d_7)
{
    IblProbe probe_2 = ibl.probes[k_8];
    float3 plane = ((d_7 > (0.0).xxx) ? probe_2.box_max.xyz : probe_2.box_min.xyz);
    float3 safe = ((abs(d_7) > (1e-8).xxx) ? d_7 : (1e-8).xxx);
    float3 t_14 = ((abs(d_7) > (1e-8).xxx) ? ((plane - p_31) / safe) : (3.4e38).xxx);
    const float _e31 = ibl_min3_(t_14);
    float3 hit_2 = (p_31 + (d_7 * max(_e31, 0.0)));
    float3 v_18 = (hit_2 - probe_2.position.xyz);
    return ((dot(v_18, v_18) >= 1e-12) ? normalize(v_18) : d_7);
}

float3 ibl_specular(float3 p_32, float3 d_8, float roughness_4)
{
    float3 c_14 = (0.0).xxx;
    uint k_9 = 0u;
    bool local_65 = (bool)0;
    float3 ray_1 = (float3)0;

    const float _e3[5] = ibl_weights(p_32);
    float _e10 = ibl.params.w;
    float lod_1 = (clamp(roughness_4, IBL_MIN_ROUGHNESS, 1.0) * _e10);
    uint2 loop_bound_35 = uint2(4294967295u, 4294967295u);
    bool loop_init_35 = true;
    while(true) {
        if (all(loop_bound_35 == uint2(0u, 0u))) { break; }
        loop_bound_35 -= uint2(loop_bound_35.y == 0u, 1u);
        if (!loop_init_35) {
            uint _e56 = k_9;
            k_9 = (_e56 + 1u);
        }
        loop_init_35 = false;
        uint _e17 = k_9;
        float _e21 = ibl.params.z;
        if ((_e17 <= naga_f2u32(_e21))) {
        } else {
            break;
        }
        {
            uint _e24 = k_9;
            if ((_e24 > 0u)) {
                uint _e29 = k_9;
                local_65 = (_e3[min(uint(_e29), 4u)] <= 0.0);
            } else {
                local_65 = false;
            }
            bool _e34 = local_65;
            if (_e34) {
                continue;
            }
            ray_1 = d_8;
            uint _e36 = k_9;
            if ((_e36 > 0u)) {
                uint _e39 = k_9;
                const float3 _e42 = ibl_parallax((_e39 - 1u), p_32, d_8);
                ray_1 = _e42;
            }
            float3 _e43 = c_14;
            float3 _e46 = ray_1;
            uint _e47 = k_9;
            float4 _e49 = ibl_cube.SampleLevel(ibl_linear, float4(_e46, int(_e47)), lod_1);
            uint _e51 = k_9;
            c_14 = (_e43 + (_e49.xyz * _e3[min(uint(_e51), 4u)]));
        }
    }
    float3 _e58 = c_14;
    float _e62 = ibl.params.y;
    return (_e58 * _e62);
}

AmbientResponse ibl_ambient(float3 p_33, float3 n_14, float3 v_15, float3 base_3, float metal_4, float roughness_in, float3 diffuse_open, float specular_open)
{
    float roughness_6 = clamp(roughness_in, IBL_MIN_ROUGHNESS, 1.0);
    float3 r_20 = reflect(-(v_15), n_14);
    const float3 _e13 = ibl_irradiance(p_33, n_14);
    const float3 _e15 = ibl_specular(p_33, r_20, roughness_6);
    const AmbientResponse _e17 = ibl_response(n_14, v_15, base_3, metal_4, roughness_6, (_e13 * diffuse_open), (_e15 * specular_open));
    const AmbientResponse ambientresponse_1 = _e17;
    return ambientresponse_1;
}

float3 gi_reflected(GiSample s_7, float3 p_34, float3 r_3, float roughness_5)
{
    const float3 _e4 = gi_irradiance(s_7, r_3);
    const bool _e5 = ibl_enabled();
    if (_e5) {
        const float3 _e6 = ibl_irradiance(p_34, r_3);
        const float3 _e7 = ibl_specular(p_34, r_3, roughness_5);
        float3 local_113 = (_e7 * min((_e4 / max(_e6, (0.0001).xxx)), (4.0).xxx));
        return lerp(local_113, _e4, smoothstep(0.35, 0.85, roughness_5));
    }
    return _e4;
}

AmbientResponse gi_ambient(GiSample s_8, float3 p_35, float3 n_15, float3 v_16, float3 base_4, float metal_5, float roughness_in_1, float3 diffuse_open_1, float specular_open_1)
{
    float roughness_7 = clamp(roughness_in_1, IBL_MIN_ROUGHNESS, 1.0);
    const float3 _e14 = gi_reflected(s_8, p_35, reflect(-(v_16), n_15), roughness_7);
    const float3 _e15 = gi_irradiance(s_8, n_15);
    const AmbientResponse _e18 = ibl_response(n_15, v_16, base_4, metal_5, roughness_7, (_e15 * diffuse_open_1), (_e14 * specular_open_1));
    const AmbientResponse ambientresponse_2 = _e18;
    return ambientresponse_2;
}

float4 shade_surface(VertexOutput input_3, float3 span_4)
{
    float3 n_16 = (float3)0;
    float2 uv_12 = (float2)0;
    float2 footprint_3 = (float2)0;
    float3 tangent = (float3)0;
    float3 bitangent = (float3)0;
    float3 base_5 = (float3)0;
    float rough_2 = 0.8;
    float metal_6 = 0.0;
    float green = 0.0;
    float marbling = 0.0;
    float3 ember = (0.0).xxx;
    float pores = 0.0;
    float3 relief_color = (1.0).xxx;
    float wet = 0.0;
    float film = 0.0;
    float3 albedo_1 = (float3)0;
    uint i_25 = 0u;
    float damage = (float)0;
    bool local_66 = (bool)0;
    bool local_67 = (bool)0;
    float micro = (float)0;
    float2 slope = (float2)0;
    bool local_68 = (bool)0;
    bool local_69 = (bool)0;
    float3 rain = (0.0).xxx;
    bool local_70 = (bool)0;
    bool local_71 = (bool)0;
    bool local_72 = (bool)0;
    bool local_73 = (bool)0;
    bool local_74 = (bool)0;
    bool local_75 = (bool)0;
    bool local_76 = (bool)0;
    bool local_77 = (bool)0;
    float facing = (float)0;
    GiSample grid = (GiSample)0;
    float3 side = (float3)0;
    float3 fill = (float3)0;
    float3 bounce = (float3)0;
    float3 sky_2 = (float3)0;
    float3 ambient = (float3)0;
    float3 indirect = (float3)0;
    float3 rgb_2 = (float3)0;
    bool local_78 = (bool)0;
    bool local_79 = (bool)0;
    bool local_80 = (bool)0;
    bool local_81 = (bool)0;
    bool local_82 = (bool)0;
    float3 mirrored_sky = (0.0).xxx;
    bool local_83 = (bool)0;
    bool local_84 = (bool)0;
    float3 sheen = (float3)0;
    bool local_85 = (bool)0;
    bool local_86 = (bool)0;
    bool local_87 = (bool)0;
    bool local_88 = (bool)0;
    bool local_89 = (bool)0;
    bool local_90 = (bool)0;
    bool local_91 = (bool)0;
    bool local_92 = (bool)0;
    bool local_93 = (bool)0;

    const float3 _e3 = safe_unit(input_3.world_normal);
    n_16 = _e3;
    float4 _e7 = frame.light_direction_intensity;
    const float3 _e9 = safe_unit(_e7.xyz);
    float4 _e12 = frame.camera_position_specular;
    const float3 _e16 = safe_unit((_e12.xyz - input_3.world_position));
    float3 f_12 = (input_3.local * input_3.surface.x);
    float mode_3 = input_3.surface.w;
    float3 w_7 = abs(input_3.local_normal);
    uv_12 = f_12.xy;
    footprint_3 = span_4.xy;
    tangent = input_3.basis_x;
    bitangent = input_3.basis_y;
    if ((w_7.y >= max(w_7.x, w_7.z))) {
        if ((mode_3 == 1.0)) {
            uv_12 = f_12.zx;
            footprint_3 = span_4.zx;
            tangent = input_3.basis_z;
            bitangent = input_3.basis_x;
        } else {
            uv_12 = f_12.xz;
            footprint_3 = span_4.xz;
            bitangent = input_3.basis_z;
        }
    } else {
        if ((w_7.x > w_7.z)) {
            uv_12 = f_12.zy;
            footprint_3 = span_4.zy;
            tangent = input_3.basis_z;
        }
    }
    bool foliage = (mode_3 == 8.0);
    if (foliage) {
        green = smoothstep(0.0, 0.042, (input_3.color.y - input_3.color.x));
        float _e94 = green;
        float bark = (smoothstep(0.76, 0.81, (input_3.color.y / max(0.0001, input_3.color.x))) * (1.0 - _e94));
        albedo_1 = input_3.color.xyz;
        if ((bark > 0.0)) {
            const float _e110 = smooth_noise(((f_12.xy * 3.1) + (f_12.zy * 1.6)));
            float warp_2 = (0.052 * (_e110 - 0.5));
            const float3 _e123 = relief((f_12.xy + float2(warp_2, 0.0)), span_4.xy, float2(39.0, 7.0));
            const float3 _e133 = relief((f_12.zy + float2(-(warp_2), 9.3)), span_4.zy, float2(53.0, 9.0));
            float split = (1.0 - smoothstep(-0.49, -0.15, (_e123.x + _e133.x)));
            float3 _e142 = albedo_1;
            albedo_1 = (_e142 * (1.0 + (bark * ((0.6 * (_e123.x + _e133.x)) - (0.37 * split)))));
            float3 slope_8 = ((input_3.basis_x * _e123.y) + (input_3.basis_z * _e133.y));
            float3 _e162 = n_16;
            float3 _e165 = n_16;
            float3 _e166 = n_16;
            const float3 _e172 = safe_unit((_e162 - ((0.31 * bark) * (slope_8 - (_e165 * dot(_e166, slope_8))))));
            n_16 = _e172;
        }
        const float _e184 = smooth_noise(((f_12.xz * float2(61.0, 78.0)) + (float2(6.0, -5.0) * f_12.y)));
        const float _e196 = smooth_noise(((f_12.xy * float2(159.0, 39.0)) + (f_12.zy * float2(186.0, 14.0))));
        float furrow_1 = smoothstep(0.22, 0.48, (_e184 + (0.2 * (_e196 - 0.5))));
        float _e205 = green;
        float4 _e210 = frame.camera_position_specular;
        float mask_1 = ((1.0 - _e205) * (1.0 - smoothstep(1.6, 3.0, distance(_e210.xyz, input_3.world_position))));
        float3 _e220 = albedo_1;
        albedo_1 = (_e220 * lerp(1.0, ((0.52 + (1.6 * furrow_1)) * (0.55 + (1.15 * _e196))), mask_1));
        uint2 loop_bound_36 = uint2(4294967295u, 4294967295u);
        bool loop_init_36 = true;
        while(true) {
            if (all(loop_bound_36 == uint2(0u, 0u))) { break; }
            loop_bound_36 -= uint2(loop_bound_36.y == 0u, 1u);
            if (!loop_init_36) {
                uint _e311 = i_25;
                i_25 = (_e311 + 1u);
            }
            loop_init_36 = false;
            uint _e235 = i_25;
            uint _e239 = frame.history.x;
            if ((_e235 < _e239)) {
            } else {
                break;
            }
            {
                uint _e243 = i_25;
                Mark m_7 = frame.marks[_e243];
                if ((m_7.response.y == 6.0)) {
                    float3 v0_ = ((input_3.world_position - m_7.origin.xyz) / (m_7.origin.w).xxx);
                    const float _e268 = smooth_noise(((input_3.world_position.xz * 160.0) + ((input_3.world_position.y * 8.0)).xx));
                    const float _e282 = smooth_noise((input_3.world_position.xy * 80.0));
                    float d_23 = ((length((v0_ * float3(0.75, 0.56, 1.0))) + (0.38 * _e268)) + (0.13 * _e282));
                    float3 _e286 = albedo_1;
                    albedo_1 = lerp(_e286, lerp(float3(0.092, 0.038, 0.016), (float3(0.95, 0.52, 0.193) * (0.45 + _e268)), (1.0 - smoothstep(0.78, 0.93, d_23))), (1.0 - smoothstep(0.94, 1.09, d_23)));
                }
            }
        }
        if ((bark > 0.0)) {
            float lod_2 = clamp(log2(max(1.0, (1280.0 * max(span_4.y, max(span_4.x, span_4.z))))), 0.0, 10.0);
            float weight_4 = (w_7.x / max(0.0001, (w_7.x + w_7.z)));
            float2 xy = (f_12.xy * float2(1.25, -1.25));
            float2 zy = ((f_12.zy * float2(1.25, -1.25)) + (0.27).xx);
            float4 _e351 = measured.SampleLevel(albedo_sampler, float3(xy, int(0)), lod_2);
            float4 _e355 = measured.SampleLevel(albedo_sampler, float3(zy, int(0)), lod_2);
            float4 col = lerp(_e351, _e355, weight_4);
            float4 a_14 = measured.SampleLevel(albedo_sampler, float3(xy, int(1)), lod_2);
            float4 b_13 = measured.SampleLevel(albedo_sampler, float3(zy, int(1)), lod_2);
            float3 perturb = lerp(((input_3.basis_x * ((2.0 * a_14.x) - 1.0)) + (input_3.basis_y * ((2.0 * a_14.y) - 1.0))), ((input_3.basis_z * ((2.0 * b_13.x) - 1.0)) + (input_3.basis_y * ((2.0 * b_13.y) - 1.0))), weight_4);
            float3 _e396 = n_16;
            float3 _e399 = n_16;
            float3 _e400 = n_16;
            const float3 _e406 = safe_unit((_e396 + ((0.73 * bark) * (perturb - (_e399 * dot(_e400, perturb))))));
            n_16 = _e406;
            pores = lerp(a_14.w, b_13.w, weight_4);
            float _e420 = pores;
            relief_color = (clamp(((col.xyz * col.xyz) * 5.4), (0.18).xxx, (2.6).xxx) * (0.48 + _e420));
            float3 _e424 = albedo_1;
            float3 _e425 = albedo_1;
            float3 _e428 = relief_color;
            albedo_1 = lerp(_e424, ((0.27 * _e425) + (0.171 * _e428)), bark);
            float3 _e433 = albedo_1;
            albedo_1 = (_e433 * (1.0 + ((0.5 - col.w) * 0.22)));
        }
        float _e445 = frame.solar.w;
        if ((_e445 > 0.0)) {
            const float3 _e448 = vegetation();
            float _e454 = frame.season.w;
            float3 season = lerp(_e448, (1.0).xxx, (0.38 * (1.0 - _e454)));
            float3 _e460 = albedo_1;
            float _e463 = green;
            float _e473 = frame.season.z;
            float _e475 = n_16.y;
            albedo_1 = lerp((_e460 * lerp((1.0).xxx, season, _e463)), float3(0.85, 0.9, 1.0), (_e473 * max(0.0, _e475)));
        }
        const float _e488 = smooth_noise(((f_12.xz * 15.0) + ((f_12.y * 7.0)).xx));
        marbling = _e488;
        float _e497 = marbling;
        float3 silver = lerp(float3(0.62, 0.78, 0.59), float3(1.07, 1.11, 1.01), _e497);
        float3 _e499 = albedo_1;
        float _e502 = green;
        albedo_1 = (_e499 * lerp((1.0).xxx, silver, _e502));
        damage = ((input_3.color.w >= 2.0) ? (input_3.color.w - 2.0) : input_3.color.w);
        float4 _e520 = frame.strike;
        float3 at_14 = (input_3.world_position - _e520.xyz);
        const float _e536 = smooth_noise((at_14.xy * 11.0));
        float split_1 = abs((((at_14.x - 0.095) - (0.062 * sin((at_14.y * 4.0)))) - (0.092 * (_e536 - 0.5))));
        float path_1 = (((1.0 - smoothstep(0.21, 0.46, length(at_14.xz))) * step(at_14.y, 0.04)) * step(-0.018, at_14.z));
        const bool _e558 = local_scar();
        if (_e558) {
            local_66 = (input_3.color.w < 2.0);
        } else {
            local_66 = false;
        }
        bool _e566 = local_66;
        if (_e566) {
            Mark m_8 = frame.marks[0];
            const float _e581 = char_at(((input_3.world_position.y - m_8.origin.y) / max(0.5, m_8.origin.w)));
            damage = ((_e581 * path_1) * (1.0 - smoothstep(0.045, 0.15, split_1)));
        }
        float3 grain3_ = input_3.world_position;
        const float _e597 = smooth_noise(((grain3_.xy * 13.0) + (grain3_.zy * 7.0)));
        float2 fibre_1 = float2((((grain3_.x * 87.0) + (grain3_.z * 39.0)) + (_e597 * 1.7)), ((grain3_.y * 21.0) + (grain3_.z * 31.0)));
        const float _e616 = smooth_noise(fibre_1);
        const float _e621 = smooth_noise((fibre_1 * 2.7));
        float fissure = ((0.76 * _e616) + (0.24 * _e621));
        const float _e632 = smooth_noise(((grain3_.xy * 167.0) + (grain3_.zy * 97.0)));
        float3 charred_1 = ((float3(0.046, 0.044, 0.043) * (0.18 + (1.65 * _e632))) + (float3(0.31, 0.28, 0.25) * smoothstep(0.5, 0.91, fissure)));
        float3 _e651 = albedo_1;
        float _e656 = damage;
        float3 dead = lerp(_e651, float3(0.33, 0.096, 0.014), smoothstep(0.0, 0.31, _e656));
        float3 _e661 = relief_color;
        float _e668 = damage;
        albedo_1 = lerp(dead, (charred_1 * ((0.33).xxx + (0.86 * _e661))), smoothstep(0.2, 0.82, _e668));
        float residual = frame.optics.w;
        const bool _e677 = local_scar();
        if (_e677) {
            local_67 = (input_3.color.w < 2.0);
        } else {
            local_67 = false;
        }
        bool _e685 = local_67;
        if (_e685) {
            const float _e695 = smooth_noise(((at_14.xy * float2(126.0, 36.0)) + (at_14.zy * 69.0)));
            const float _e707 = smooth_noise(((at_14.zy * float2(52.0, 9.0)) + (at_14.xy * float2(46.0, 3.0))));
            float rim_5 = ((0.009 + (0.031 * _e695)) + (0.015 * _e707));
            float peeled = ((1.0 - smoothstep((rim_5 * 0.52), rim_5, split_1)) * path_1);
            float groove = ((1.0 - smoothstep(0.001, (0.008 + (0.005 * _e707)), split_1)) * path_1);
            float3 wood_1 = lerp(float3(0.26, 0.108, 0.042), float3(0.81, 0.59, 0.32), _e695);
            float3 _e739 = albedo_1;
            float _e740 = damage;
            albedo_1 = lerp(_e739, wood_1, (peeled * (1.0 - _e740)));
            float3 _e745 = albedo_1;
            albedo_1 = (_e745 * (1.0 - (0.85 * groove)));
        }
        float _e756 = damage;
        float _e758 = pores;
        float _e780 = frame.weather.x;
        ember = ((((((float3(1.49, 0.082, 0.003) * residual) * _e756) * (1.36 - (0.9 * _e758))) * (1.0 - smoothstep(0.21, 0.32, fissure))) * smoothstep(0.5, 0.8, (_e632 + (0.21 * residual)))) * (0.68 + (0.32 * sin(((_e780 * 5.6) + (fissure * 29.0))))));
        float3 _e792 = albedo_1;
        base_5 = _e792;
    } else {
        float2 _e793 = uv_12;
        float2 _e794 = footprint_3;
        const FinishSample _e799 = pattern(_e793, _e794, mode_3, input_3.surface.z, input_3.color.xyz);
        micro = clamp((input_3.surface.y + _e799.rough_delta), 0.08, 1.0);
        slope = _e799.slope;
        metal_6 = input_3.surface.z;
        if ((mode_3 >= 9.0)) {
            local_68 = (mode_3 <= 16.0);
        } else {
            local_68 = false;
        }
        bool _e819 = local_68;
        if (_e819) {
            float2 _e820 = uv_12;
            uint4 _e823 = surface_atlas.legacy;
            const float2 _e827 = atlas_uv(_e820, mode_3, _e823.zw, NagaDimensions2D(detail_map));
            float4 detail_1 = detail_map.SampleLevel(albedo_sampler, _e827, 0.0);
            slope = clamp((((detail_1.xy * 255.0) - (128.0).xx) / (127.0).xx), (-1.0).xx, (1.0).xx);
            micro = clamp((input_3.surface.y * detail_1.z), 0.08, 1.0);
            float _e853 = metal_6;
            metal_6 = (_e853 * detail_1.w);
        } else {
            if ((mode_3 == 5.0)) {
                float _e863 = frame.landscape.z;
                local_69 = (_e863 > 0.0);
            } else {
                local_69 = false;
            }
            bool _e867 = local_69;
            if (_e867) {
                float2 _e868 = uv_12;
                uint4 _e871 = surface_atlas.legacy;
                const float2 _e875 = atlas_uv(_e868, mode_3, _e871.zw, NagaDimensions2D(detail_map));
                float4 _e879 = detail_map.SampleLevel(albedo_sampler, _e875, 0.0);
                float3 detail_2 = _e879.xyz;
                slope = clamp((((detail_2.xy * 255.0) - (128.0).xx) / (127.0).xx), (-1.0).xx, (1.0).xx);
                float _e895 = micro;
                micro = clamp((_e895 * detail_2.z), 0.08, 1.0);
            }
        }
        float2 _e901 = slope;
        float2 _e902 = slope;
        if ((dot(_e901, _e902) > 0.0)) {
            float3 _e906 = tangent;
            float3 _e907 = n_16;
            float3 _e908 = n_16;
            float3 _e909 = tangent;
            const float3 _e913 = safe_unit((_e906 - (_e907 * dot(_e908, _e909))));
            float3 _e914 = bitangent;
            float3 _e915 = n_16;
            float3 _e916 = n_16;
            float3 _e917 = bitangent;
            float3 _e921 = bitangent;
            const float3 _e925 = safe_unit(((_e914 - (_e915 * dot(_e916, _e917))) - (_e913 * dot(_e913, _e921))));
            float3 _e926 = n_16;
            float2 _e927 = slope;
            float2 _e928 = slope;
            float _e937 = slope.x;
            float _e941 = slope.y;
            const float3 _e944 = safe_unit((((_e926 * sqrt(max(0.001, (1.0 - dot(_e927, _e928))))) + (_e913 * _e937)) + (_e925 * _e941)));
            n_16 = _e944;
        }
        float _e951 = frame.solar.w;
        if (!((_e951 == 0.0))) {
            float _e960 = frame.viewport.w;
            local_70 = (_e960 > 0.0);
        } else {
            local_70 = true;
        }
        bool _e964 = local_70;
        if (_e964) {
            float _e970 = frame.options.z;
            local_71 = (_e970 > 0.0);
        } else {
            local_71 = false;
        }
        bool _e974 = local_71;
        if (_e974) {
            float _e980 = frame.options.w;
            local_72 = (_e980 >= 0.0);
        } else {
            local_72 = false;
        }
        bool _e984 = local_72;
        if (_e984) {
            float _e988 = n_16.y;
            local_73 = (_e988 > 0.1);
        } else {
            local_73 = false;
        }
        bool _e992 = local_73;
        if (_e992) {
            const float3 _e994 = rain_at(input_3.world_position);
            rain = _e994;
        }
        float _e996 = rain.x;
        float _e998 = n_16.y;
        float _e1006 = frame.season.z;
        wet = ((_e996 * smoothstep(0.1, 0.96, _e998)) * (1.0 - _e1006));
        float _e1010 = wet;
        if ((_e1010 > 0.0)) {
            float2 at_15 = input_3.world_position.xz;
            const float _e1019 = smooth_noise((at_15 * float2(2.2, 0.87)));
            const float _e1024 = smooth_noise((at_15 * 5.2));
            const float _e1030 = smooth_noise((at_15 * 17.0));
            float streak_1 = (((0.62 * _e1019) + (0.25 * _e1024)) + (0.13 * _e1030));
            float _e1034 = wet;
            float _e1035 = wet;
            film = (_e1034 * smoothstep(0.38, 0.69, (streak_1 + (_e1035 * 0.13))));
        }
        float3 _e1043 = n_16;
        float _e1045 = rain.y;
        float _e1047 = rain.z;
        float _e1050 = film;
        const float3 _e1053 = safe_unit((_e1043 + (float3(_e1045, 0.0, _e1047) * _e1050)));
        n_16 = _e1053;
        base_5 = (input_3.color.xyz * _e799.tint);
        if (!((mode_3 == 1.0))) {
            local_74 = (mode_3 == 3.0);
        } else {
            local_74 = true;
        }
        bool _e1066 = local_74;
        if (_e1066) {
            float3 _e1067 = base_5;
            float _e1074 = wet;
            base_5 = (_e1067 * lerp((1.0).xxx, float3(0.73, 0.66, 0.58), _e1074));
        }
        float _e1080 = frame.season.z;
        if ((_e1080 > 0.0)) {
            float _e1086 = n_16.y;
            local_75 = (_e1086 > 0.23);
        } else {
            local_75 = false;
        }
        bool _e1090 = local_75;
        if (_e1090) {
            float _e1096 = frame.film_grid.w;
            local_76 = (_e1096 > 0.0);
        } else {
            local_76 = false;
        }
        bool _e1100 = local_76;
        if (_e1100) {
            float4 _e1105 = frame.film_grid;
            float _e1111 = frame.film_grid.z;
            int2 cell_7 = naga_f2i32(floor(((input_3.world_position.xz - _e1105.xy) * _e1111)));
            if (all((cell_7 >= (int(0)).xx))) {
                local_77 = all((cell_7 < RAIN_FILM_SIZE));
            } else {
                local_77 = false;
            }
            bool _e1125 = local_77;
            if (_e1125) {
                const float4 _e1126 = rain_texel(cell_7);
                float height_12 = (dot(_e1126.xy, float2(256.0, 1.0)) * 1.9921875);
                if ((input_3.world_position.y >= (height_12 - 0.012))) {
                    float3 _e1139 = base_5;
                    float _e1147 = frame.season.z;
                    float _e1149 = n_16.y;
                    base_5 = lerp(_e1139, float3(0.86, 0.92, 1.0), (_e1147 * smoothstep(0.23, 0.89, _e1149)));
                }
            }
        }
        uint _e1158 = frame.history.x;
        uint _e1162 = frame.history.y;
        if (((_e1158 + _e1162) > 0u)) {
            float3 _e1167 = n_16;
            float _e1168 = micro;
            float3 _e1169 = base_5;
            const Weathering _e1170 = weathering(input_3.world_position, _e1167, _e1168, _e1169, mode_3);
            base_5 = _e1170.tint;
            micro = _e1170.rough;
            float3 _e1173 = n_16;
            const float3 _e1181 = safe_unit((_e1173 + float3(_e1170.slope.x, 0.0, _e1170.slope.y)));
            n_16 = _e1181;
        }
        float _e1182 = micro;
        float _e1183 = micro;
        float _e1188 = wet;
        rough_2 = lerp(_e1182, max(0.085, (_e1183 * 0.24)), _e1188);
    }
    float3 _e1190 = n_16;
    float ndl = dot(_e1190, _e9);
    float nl_6 = clamp(ndl, 0.0, 1.0);
    facing = nl_6;
    if (foliage) {
        facing = abs(ndl);
    }
    float _e1198 = facing;
    const float _e1199 = visibility(input_3.world_position, _e1198);
    float3 _e1201 = n_16;
    const float3 _e1202 = bounce_light(input_3.world_position, _e1201);
    const float _e1204 = ambient_visibility(input_3.clip_position);
    float3 _e1206 = n_16;
    float3 _e1207 = base_5;
    float _e1208 = rough_2;
    float _e1209 = metal_6;
    const float3 _e1211 = local_radiance(input_3.world_position, _e1206, _e16, _e1207, _e1208, _e1209, !(foliage));
    float3 _e1213 = n_16;
    const float3 _e1214 = fire_light(input_3.world_position, _e1213);
    const bool _e1216 = gi_enabled();
    if (_e1216) {
        float3 _e1217 = n_16;
        side = _e1217;
        if (!(foliage)) {
            const float3 _e1221 = safe_unit(input_3.world_normal);
            side = _e1221;
        }
        float3 _e1223 = side;
        const GiSample _e1224 = gi_sample(input_3.world_position, _e1223);
        grid = _e1224;
    }
    if (foliage) {
        float _e1231 = green;
        float transmission = (pow(max(0.0, dot(-(_e9), _e16)), 3.0) * _e1231);
        float _e1240 = green;
        float diffuse_2 = lerp(max(0.0, ndl), ((abs(ndl) * 0.63) + 0.14), _e1240);
        float4 _e1244 = frame.light_color_ambient;
        float _e1249 = frame.light_direction_intensity.w;
        float3 sun_5 = ((_e1244.xyz * _e1249) * _e1199);
        float _e1255 = frame.light_color_ambient.w;
        float _e1262 = n_16.y;
        fill = ((_e1255 * float3(0.7, 0.84, 0.99)) * (0.82 + (0.18 * _e1262)));
        bounce = (0.84 * _e1202);
        const bool _e1272 = gi_enabled();
        if (_e1272) {
            float3 _e1273 = fill;
            GiSample _e1274 = grid;
            float3 _e1275 = n_16;
            const float3 _e1276 = gi_irradiance(_e1274, _e1275);
            float _e1278 = grid.weight;
            fill = lerp(_e1273, _e1276, _e1278);
            float3 _e1280 = bounce;
            float _e1282 = grid.weight;
            bounce = (_e1280 * (1.0 - _e1282));
        }
        float3 _e1286 = fill;
        fill = (_e1286 * _e1204);
        float _e1288 = green;
        float3 _e1292 = n_16;
        const float3 _e1294 = safe_unit((_e9 + _e16));
        float sheen_2 = ((_e1288 * max(ndl, 0.0)) * pow(max(0.0, dot(_e1292, _e1294)), 23.0));
        float3 _e1301 = bounce;
        float3 _e1302 = fill;
        float _e1303 = marbling;
        float3 light_leaf = ((_e1301 + (_e1302 * (0.81 + (0.45 * _e1303)))) + (sun_5 * (((diffuse_2 * 0.36)).xxx + (transmission * float3(0.32, 0.41, 0.19)))));
        float3 _e1321 = base_5;
        float3 _e1328 = ember;
        const float4 _e1331 = output_rgb(((((_e1321 * (light_leaf + _e1214)) + ((sun_5 * sheen_2) * 0.096)) + _e1328) + _e1211));
        return _e1331;
    }
    const float3 _e1333 = safe_unit((_e9 + _e16));
    float3 _e1334 = n_16;
    float nv_1 = clamp(dot(_e1334, _e16), 0.0001, 1.0);
    float3 _e1339 = n_16;
    float nh_1 = clamp(dot(_e1339, _e1333), 0.0, 1.0);
    float vh_1 = clamp(dot(_e16, _e1333), 0.0, 1.0);
    float3 _e1350 = base_5;
    float _e1351 = metal_6;
    float3 f0_2 = lerp((0.04).xxx, _e1350, _e1351);
    float3 fresnel_2 = (f0_2 + (((1.0).xxx - f0_2) * pow((1.0 - vh_1), 5.0)));
    float _e1362 = rough_2;
    float _e1363 = rough_2;
    float _e1365 = rough_2;
    float _e1367 = rough_2;
    float a2_1 = (((_e1362 * _e1363) * _e1365) * _e1367);
    float d_24 = (((nh_1 * nh_1) * (a2_1 - 1.0)) + 1.0);
    float distribution_1 = (a2_1 / ((3.1415927 * d_24) * d_24));
    float _e1379 = rough_2;
    float _e1382 = rough_2;
    float k_14 = (((_e1379 + 1.0) * (_e1382 + 1.0)) / 8.0);
    float smith_1 = (0.25 / (((nv_1 * (1.0 - k_14)) + k_14) * ((nl_6 * (1.0 - k_14)) + k_14)));
    float _e1402 = metal_6;
    float3 _e1406 = base_5;
    float3 diffuse_3 = (((((1.0).xxx - fresnel_2) * (1.0 - _e1402)) * _e1406) / (3.1415927).xxx);
    float4 _e1416 = frame.light_color_ambient;
    float _e1422 = frame.light_direction_intensity.w;
    float3 direct = (((diffuse_3 + ((distribution_1 * smith_1) * fresnel_2)) * _e1416.xyz) * ((nl_6 * _e1422) * _e1199));
    float _e1435 = n_16.y;
    sky_2 = lerp(float3(0.52, 0.48, 0.45), float3(0.88, 0.95, 1.0), (0.5 + (0.5 * _e1435)));
    float _e1445 = frame.options.z;
    if ((_e1445 > 0.0)) {
        float3 upper = float3(0.66, 0.81, 1.02);
        float3 lower = float3(0.49, 0.35, 0.23);
        float _e1457 = n_16.y;
        float3 ambient_tint = lerp(lower, upper, (0.5 + (0.5 * _e1457)));
        float _e1466 = frame.weather.y;
        float overcast = clamp(_e1466, 0.0, 1.0);
        float3 _e1470 = sky_2;
        float _e1476 = frame.season.z;
        sky_2 = lerp(ambient_tint, _e1470, ((0.58 * overcast) + (0.25 * _e1476)));
    }
    float3 _e1481 = base_5;
    const float3 _e1482 = diffuse_occlusion(_e1204, _e1481);
    float _e1483 = rough_2;
    const float _e1484 = specular_occlusion(_e1204, nv_1, _e1483);
    float3 _e1485 = base_5;
    float _e1486 = metal_6;
    float _e1491 = rough_2;
    float3 _e1499 = sky_2;
    float _e1504 = frame.light_color_ambient.w;
    ambient = (((((_e1485 * (1.0 - _e1486)) * _e1482) + ((f0_2 * (1.05 - (0.45 * _e1491))) * _e1484)) * _e1499) * _e1504);
    const bool _e1507 = ibl_enabled();
    if (_e1507) {
        float3 _e1509 = n_16;
        float3 _e1510 = base_5;
        float _e1511 = metal_6;
        float _e1512 = rough_2;
        const AmbientResponse _e1513 = ibl_ambient(input_3.world_position, _e1509, _e16, _e1510, _e1511, _e1512, _e1482, _e1484);
        ambient = _e1513.radiance;
        float3 _e1516 = n_16;
        float _e1517 = rough_2;
        mirror_surface = float4(_e1516, _e1517);
        mirror_weight = float4(_e1513.specular_weight, 1.0);
        mirror_environment = float4(_e1513.specular, 1.0);
    }
    indirect = (diffuse_3 * _e1202);
    const bool _e1529 = gi_enabled();
    if (_e1529) {
        GiSample _e1530 = grid;
        float3 _e1532 = n_16;
        float3 _e1533 = base_5;
        float _e1534 = metal_6;
        float _e1535 = rough_2;
        const AmbientResponse _e1536 = gi_ambient(_e1530, input_3.world_position, _e1532, _e16, _e1533, _e1534, _e1535, _e1482, _e1484);
        float3 _e1537 = ambient;
        float _e1540 = grid.weight;
        ambient = lerp(_e1537, _e1536.radiance, _e1540);
        float4 _e1544 = mirror_environment;
        float _e1549 = grid.weight;
        mirror_environment = lerp(_e1544, float4(_e1536.specular, 1.0), _e1549);
        float3 _e1551 = indirect;
        float _e1553 = grid.weight;
        indirect = (_e1551 * (1.0 - _e1553));
    }
    float3 _e1557 = ambient;
    float3 _e1559 = indirect;
    rgb_2 = (((direct + _e1557) + _e1559) + _e1211);
    float _e1566 = frame.options.z;
    if ((_e1566 > 0.0)) {
        float3 _e1570 = n_16;
        float3 ray_8 = reflect(-(_e16), _e1570);
        float _e1575 = frame.options.w;
        if ((_e1575 == 0.0)) {
            float _e1583 = frame.viewport.z;
            local_78 = (_e1583 > 0.0);
        } else {
            local_78 = false;
        }
        bool _e1587 = local_78;
        if (_e1587) {
            float _e1595 = frame.weather.w;
            local_79 = (abs((input_3.world_position.y - _e1595)) < 0.004);
        } else {
            local_79 = false;
        }
        bool mirrored = local_79;
        if (!(_e1507)) {
            float _e1605 = metal_6;
            if (!((_e1605 > 0.54))) {
                float _e1611 = rough_2;
                if ((_e1611 < 0.25)) {
                    local_82 = (input_3.surface.w == 0.0);
                } else {
                    local_82 = false;
                }
                bool _e1621 = local_82;
                local_81 = _e1621;
            } else {
                local_81 = true;
            }
            bool _e1623 = local_81;
            local_80 = _e1623;
        } else {
            local_80 = false;
        }
        bool polished = local_80;
        if (!(polished)) {
            float _e1632 = wet;
            if ((_e1632 > 0.001)) {
                local_84 = !(mirrored);
            } else {
                local_84 = false;
            }
            bool _e1639 = local_84;
            local_83 = _e1639;
        } else {
            local_83 = true;
        }
        bool _e1641 = local_83;
        if (_e1641) {
            const float3 _e1642 = sky_color(ray_8);
            mirrored_sky = _e1642;
        }
        float _e1643 = wet;
        if ((_e1643 > 0.001)) {
            float3 _e1646 = mirrored_sky;
            sheen = _e1646;
            if (mirrored) {
                float3 _e1650 = n_16;
                const float3 _e1654 = mirror_color(input_3.clip_position.xy, (_e1650.xz * 0.73));
                sheen = _e1654;
            }
            float _e1655 = film;
            float veil = (_e1655 * (0.12 + (0.78 * pow((1.0 - nv_1), 2.4))));
            float3 _e1665 = rgb_2;
            float _e1666 = wet;
            float3 _e1672 = sheen;
            rgb_2 = lerp((_e1665 * (1.0 - (0.34 * _e1666))), _e1672, veil);
            float4 _e1675 = mirror_weight;
            float _e1676 = wet;
            mirror_weight = (_e1675 * float4((((1.0 - (0.34 * _e1676)) * (1.0 - veil))).xxx, 1.0));
        }
        if (_e1507) {
        } else {
            float _e1688 = metal_6;
            if ((_e1688 > 0.54)) {
                float horizon_1 = smoothstep(-0.19, 0.11, ray_8.y);
                const float _e1704 = daylight();
                float3 broad = (lerp(float3(0.084, 0.053, 0.039), float3(0.45, 0.61, 0.77), horizon_1) * _e1704);
                float3 _e1706 = mirrored_sky;
                float _e1707 = rough_2;
                float3 shine_2 = lerp(_e1706, broad, smoothstep(0.12, 0.54, _e1707));
                float edge_11 = pow((1.0 - nv_1), 3.8);
                const float _e1727 = smooth_noise(((input_3.world_position.xy * float2(22.0, 31.0)) + (input_3.world_position.zy * 13.0)));
                const float _e1739 = smooth_noise(((input_3.world_position.xy * float2(12.0, 613.0)) + (input_3.world_position.zy * 14.0)));
                float3 _e1740 = rgb_2;
                float3 _e1743 = base_5;
                float _e1748 = rough_2;
                rgb_2 = (((_e1740 * 0.69) + ((shine_2 * lerp(_e1743, (1.0).xxx, edge_11)) * (0.98 - (0.63 * _e1748)))) * ((0.64 + (0.39 * _e1727)) + (0.27 * _e1739)));
            } else {
                float _e1763 = rough_2;
                if ((_e1763 < 0.25)) {
                    local_85 = (input_3.surface.w == 0.0);
                } else {
                    local_85 = false;
                }
                bool _e1773 = local_85;
                if (_e1773) {
                    float3 _e1774 = rgb_2;
                    float3 _e1775 = mirrored_sky;
                    float _e1784 = rough_2;
                    rgb_2 = lerp(_e1774, _e1775, ((0.32 + (0.38 * pow((1.0 - nv_1), 3.0))) * (1.0 - _e1784)));
                }
            }
        }
        float3 _e1789 = rgb_2;
        float3 _e1790 = base_5;
        rgb_2 = (_e1789 + (_e1214 * ((0.105).xxx + _e1790)));
        float4 _e1799 = frame.flame;
        float3 pit = (input_3.world_position - _e1799.xyz);
        const bool _e1802 = burning_tree();
        if (!(_e1802)) {
            float _e1809 = frame.optics.w;
            local_86 = (_e1809 > 0.0);
        } else {
            local_86 = false;
        }
        bool _e1813 = local_86;
        if (_e1813) {
            local_87 = (abs(pit.x) < 0.51);
        } else {
            local_87 = false;
        }
        bool _e1821 = local_87;
        if (_e1821) {
            local_88 = (abs(pit.z) < 0.5);
        } else {
            local_88 = false;
        }
        bool _e1829 = local_88;
        if (_e1829) {
            local_89 = (abs(pit.y) < 0.36);
        } else {
            local_89 = false;
        }
        bool _e1837 = local_89;
        if (_e1837) {
            local_90 = (mode_3 != 1.0);
        } else {
            local_90 = false;
        }
        bool _e1843 = local_90;
        if (_e1843) {
            float3 iron = input_3.world_position;
            const float _e1852 = smooth_noise(((iron.xy * 201.0) + (iron.zy * 145.0)));
            const float _e1865 = smooth_noise((((iron.xz * 32.0) + ((iron.y * 14.0)).xx) + ((_e1852 * 0.48)).xx));
            float soot_1 = smoothstep(0.18, 0.84, _e1865);
            float3 tarnish = lerp(float3(0.7, 0.74, 0.82), float3(0.91, 0.55, 0.31), soot_1);
            float3 _e1878 = rgb_2;
            rgb_2 = ((_e1878 * (0.45 + (0.73 * _e1852))) * tarnish);
            float4 _e1886 = mirror_weight;
            mirror_weight = (_e1886 * float4(((0.45 + (0.73 * _e1852)) * tarnish), 1.0));
        }
        float4 _e1898 = frame.flame;
        float3 delta_12 = (input_3.world_position - _e1898.xyz);
        if ((mode_3 == 1.0)) {
            local_91 = (abs(delta_12.y) < 0.13);
        } else {
            local_91 = false;
        }
        bool _e1910 = local_91;
        if (_e1910) {
            local_92 = (length(delta_12.xz) < 0.58);
        } else {
            local_92 = false;
        }
        bool _e1918 = local_92;
        if (_e1918) {
            float _e1924 = frame.optics.w;
            local_93 = (_e1924 > 0.0);
        } else {
            local_93 = false;
        }
        bool _e1928 = local_93;
        if (_e1928) {
            const float _e1935 = smooth_noise((input_3.world_position.xz * float2(163.0, 23.0)));
            const float _e1940 = smooth_noise((input_3.world_position.xz * 207.0));
            const float _e1951 = smooth_noise(((input_3.world_position.xz * float2(21.0, 16.0)) + ((0.31 * _e1935)).xx));
            float line_2 = (1.0 - smoothstep(0.013, 0.082, abs((_e1951 - 0.52))));
            float _e1970 = frame.optics.w;
            float coal = ((1.0 - smoothstep(0.24, 0.56, length(delta_12.xz))) * _e1970);
            float _e1975 = frame.weather.x;
            float flicker_1 = (0.8 + (0.2 * sin(((_e1975 * 6.0) + (_e1940 * 6.0)))));
            float3 _e1986 = rgb_2;
            rgb_2 = (_e1986 * (1.0 - (coal * (0.96 - (0.19 * _e1940)))));
            float4 _e1996 = mirror_weight;
            mirror_weight = (_e1996 * float4(((1.0 - (coal * (0.96 - (0.19 * _e1940))))).xxx, 1.0));
            float3 _e2008 = rgb_2;
            rgb_2 = (_e2008 + ((((float3(2.42, 0.19, 0.003) * coal) * coal) * (0.022 + ((line_2 * _e1935) * _e1935))) * flicker_1));
        }
    }
    float3 _e2022 = rgb_2;
    const float4 _e2023 = output_rgb(_e2022);
    return _e2023;
}

float3 media_dome(float3 p_36, float3 dir_11)
{
    float3 c_15 = (float3)0;
    bool local_94 = (bool)0;
    bool local_95 = (bool)0;

    const bool _e2 = physical_sky_enabled();
    const float2 _e3 = media_uv(p_36);
    if (_e2) {
        const bool _e7 = media_main_camera();
        local_94 = _e7;
    } else {
        local_94 = false;
    }
    bool _e9 = local_94;
    if (_e9) {
        float _e13 = frame.viewport.y;
        const float3 _e18 = physical_sky(dir_11, (1.0 / max(128.0, _e13)));
        c_15 = _e18;
        float _e22 = media.ambient.w;
        if ((_e22 > 0.0)) {
            const float4 _e26 = media_cloud_view(_e3, 0u);
            float3 _e27 = c_15;
            c_15 = ((_e27 * _e26.w) + _e26.xyz);
        }
    } else {
        const float3 _e32 = sky_color(dir_11);
        c_15 = _e32;
        if (!(_e2)) {
            float _e39 = media.sun_light.w;
            local_95 = (_e39 <= 0.0);
        } else {
            local_95 = true;
        }
        bool _e43 = local_95;
        if (_e43) {
            float3 _e44 = c_15;
            return _e44;
        }
    }
    float3 _e46 = c_15;
    const float3 _e47 = media_fog_layer(_e3, dir_11, FOG_HORIZON, _e46);
    return _e47;
}

float4 shade_main(VertexOutput input_4)
{
    bool local_96 = (bool)0;
    bool local_97 = (bool)0;
    bool local_98 = (bool)0;
    bool local_99 = (bool)0;
    bool local_100 = (bool)0;
    bool local_101 = (bool)0;
    float4 layer_5 = (float4)0;
    float specular_3 = 0.0;
    bool local_102 = (bool)0;
    bool local_103 = (bool)0;
    float3 ambient_1 = (float3)0;

    float3 _e2 = fwidth(input_4.local);
    float3 span_11 = (_e2 * input_4.surface.x);
    if ((input_4.surface.w == 8.0)) {
        local_96 = (input_4.color.w > 2.8);
    } else {
        local_96 = false;
    }
    bool _e17 = local_96;
    if (_e17) {
        discard;
    }
    float _e21 = frame.options.w;
    if ((_e21 < 0.0)) {
        if (!((input_4.surface.w == 6.0))) {
            local_97 = (input_4.surface.w == 7.0);
        } else {
            local_97 = true;
        }
        bool _e36 = local_97;
        if (_e36) {
            discard;
        }
        const float2 _e39 = pool_uv(input_4.world_position.xz);
        const float2 _e40 = water_uv(_e39);
        float4 _e44 = water_map.SampleLevel(albedo_sampler, _e40, 0.0);
        float height_13 = _e44.x;
        float _e51 = frame.weather.w;
        if ((input_4.world_position.y > (_e51 + (((height_13 * 255.0) - 128.0) / 1200.0)))) {
            discard;
        }
    }
    float _e63 = frame.options.w;
    if ((_e63 > 0.0)) {
        if (!((input_4.surface.w == 6.0))) {
            float _e80 = frame.weather.w;
            local_99 = (input_4.world_position.y <= (_e80 + 0.0001));
        } else {
            local_99 = true;
        }
        bool _e85 = local_99;
        local_98 = _e85;
    } else {
        local_98 = false;
    }
    bool _e87 = local_98;
    if (_e87) {
        discard;
    }
    bool dome = (input_4.surface.w == 7.0);
    if (!(dome)) {
        local_100 = (input_4.surface.w == 6.0);
    } else {
        local_100 = true;
    }
    bool _e100 = local_100;
    if (!(_e100)) {
        local_101 = (input_4.surface.y > 0.0);
    } else {
        local_101 = true;
    }
    bool _e109 = local_101;
    if (_e109) {
        if (dome) {
            float4 _e114 = frame.camera_position_specular;
            const float3 _e117 = safe_unit((input_4.world_position - _e114.xyz));
            const float3 _e119 = media_dome(input_4.world_position, _e117);
            const float4 _e120 = output_rgb(_e119);
            layer_5 = _e120;
        } else {
            if ((input_4.surface.w == 6.0)) {
                const float4 _e125 = shade_pool(input_4);
                layer_5 = _e125;
            } else {
                const float4 _e126 = shade_surface(input_4, span_11);
                layer_5 = _e126;
            }
        }
        float _e130 = frame.options.w;
        if ((_e130 >= 0.0)) {
            float4 _e134 = layer_5;
            const float4 _e135 = through_gas(input_4.world_position, _e134);
            layer_5 = _e135;
            if (!(dome)) {
                float4 _e138 = layer_5;
                const float4 _e139 = aerial_layer(input_4.world_position, _e138);
                layer_5 = _e139;
            }
        }
        float4 _e140 = layer_5;
        const float4 _e141 = encode_target(_e140);
        return _e141;
    }
    float3 normal_5 = normalize(input_4.world_normal);
    float4 _e146 = frame.light_direction_intensity;
    float3 direction_to_light = normalize(_e146.xyz);
    float _e155 = frame.light_direction_intensity.w;
    float diffuse_4 = (max(dot(normal_5, direction_to_light), 0.0) * _e155);
    float specular_intensity = frame.camera_position_specular.w;
    if ((specular_intensity > 0.0)) {
        local_102 = (input_4.surface.x > 0.0);
    } else {
        local_102 = false;
    }
    bool _e172 = local_102;
    if (_e172) {
        local_103 = (diffuse_4 > 0.0);
    } else {
        local_103 = false;
    }
    bool _e178 = local_103;
    if (_e178) {
        float4 _e181 = frame.camera_position_specular;
        float3 view_direction = normalize((_e181.xyz - input_4.world_position));
        float3 half_vector = normalize((direction_to_light + view_direction));
        specular_3 = (pow(max(dot(normal_5, half_vector), 0.0), input_4.surface.x) * specular_intensity);
    }
    float _e198 = frame.light_color_ambient.w;
    ambient_1 = (_e198).xxx;
    const bool _e201 = ibl_enabled();
    if (_e201) {
        const float3 _e203 = ibl_irradiance(input_4.world_position, normal_5);
        ambient_1 = _e203;
    }
    const bool _e204 = gi_enabled();
    if (_e204) {
        const GiSample _e206 = gi_sample(input_4.world_position, normal_5);
        float3 _e207 = ambient_1;
        const float3 _e208 = gi_irradiance(_e206, normal_5);
        ambient_1 = lerp(_e207, _e208, _e206.weight);
    }
    float3 _e211 = ambient_1;
    const float _e213 = ambient_visibility(input_4.clip_position);
    const float3 _e216 = diffuse_occlusion(_e213, input_4.color.xyz);
    ambient_1 = (_e211 * _e216);
    const float _e219 = media_sun(input_4.world_position);
    float3 _e220 = ambient_1;
    float4 _e223 = frame.light_color_ambient;
    float4 _e230 = frame.light_color_ambient;
    float _e232 = specular_3;
    float3 illumination = ((_e220 + ((_e223.xyz * diffuse_4) * _e219)) + ((_e230.xyz * _e232) * _e219));
    float4 _e238 = frame.camera_position_specular;
    float3 eye_4 = normalize((_e238.xyz - input_4.world_position));
    const float3 _e252 = local_radiance(input_4.world_position, normal_5, eye_4, input_4.color.xyz, 1.0, 0.0, false);
    float3 shaded = ((input_4.color.xyz * illumination) + _e252);
    const float3 _e255 = media_surface(input_4.world_position, shaded);
    float _e259 = frame.options.y;
    if ((_e259 == 2.0)) {
        const float4 _e264 = encode_target(float4(_e255, 1.0));
        return _e264;
    }
    return float4(clamp(_e255, (0.0).xxx, (1.0).xxx), input_4.color.w);
}

Medium sky_medium(SkyUniforms s_9, float r_4)
{
    Medium m = (Medium)0;

    float h_6 = max(0.0, (r_4 - s_9.shell.x));
    float rayleigh = exp((-(h_6) / s_9.rayleigh.w));
    float mie = exp((-(h_6) / s_9.mie.z));
    float ozone = max(0.0, (1.0 - (abs((h_6 - s_9.ozone.w)) / s_9.ground.w)));
    m.scattering = (s_9.rayleigh.xyz * rayleigh);
    m.mie = (s_9.mie.x * mie);
    float3 _e39 = m.scattering;
    m.extinction = ((_e39 + (((s_9.mie.x + s_9.mie.y) * mie)).xxx) + (s_9.ozone.xyz * ozone));
    Medium _e52 = m;
    const Medium medium = _e52;
    return medium;
}

float sky_sphere_far(float r_5, float mu, float radius_2)
{
    float d_25 = (((r_5 * r_5) * ((mu * mu) - 1.0)) + (radius_2 * radius_2));
    if ((d_25 < 0.0)) {
        return -1.0;
    }
    return ((-(r_5) * mu) + sqrt(d_25));
}

float sky_sphere_near(float r_6, float mu_1, float radius_3)
{
    float d_26 = (((r_6 * r_6) * ((mu_1 * mu_1) - 1.0)) + (radius_3 * radius_3));
    if ((d_26 < 0.0)) {
        return -1.0;
    }
    float t_15 = ((-(r_6) * mu_1) - sqrt(d_26));
    return ((t_15 > 0.0) ? t_15 : -1.0);
}

bool sky_hits_ground(SkyUniforms s_10, float r_7, float mu_2)
{
    bool local_104 = (bool)0;

    if ((mu_2 < 0.0)) {
        local_104 = ((((r_7 * r_7) * ((mu_2 * mu_2) - 1.0)) + (s_10.shell.x * s_10.shell.x)) >= 0.0);
    } else {
        local_104 = false;
    }
    bool _e21 = local_104;
    return _e21;
}

float2 transmittance_uv(SkyUniforms s_11, float r_8, float mu_3)
{
    float h_7 = sqrt(max(0.0, ((s_11.shell.y * s_11.shell.y) - (s_11.shell.x * s_11.shell.x))));
    float rho = sqrt(max(0.0, ((r_8 * r_8) - (s_11.shell.x * s_11.shell.x))));
    const float _e29 = sky_sphere_far(r_8, mu_3, s_11.shell.y);
    float d_27 = max(0.0, _e29);
    float d_min = (s_11.shell.y - r_8);
    float d_max = (rho + h_7);
    float x_mu = ((d_27 - d_min) / max((d_max - d_min), 1e-6));
    float x_r = (rho / h_7);
    float2 size_14 = float2(256.0, 64.0);
    return (((float2(x_mu, x_r) * (size_14 - (1.0).xx)) + (0.5).xx) / size_14);
}

float2 transmittance_rmu(SkyUniforms s_12, float2 uv_13)
{
    float mu_4 = 1.0;

    float2 size_15 = float2(256.0, 64.0);
    float2 x_9 = clamp((((uv_13 * size_15) - (0.5).xx) / (size_15 - (1.0).xx)), (0.0).xx, (1.0).xx);
    float h_8 = sqrt(max(0.0, ((s_12.shell.y * s_12.shell.y) - (s_12.shell.x * s_12.shell.x))));
    float rho_1 = (h_8 * x_9.y);
    float r_21 = sqrt(((rho_1 * rho_1) + (s_12.shell.x * s_12.shell.x)));
    float d_min_1 = (s_12.shell.y - r_21);
    float d_max_1 = (rho_1 + h_8);
    float d_28 = (d_min_1 + (x_9.x * (d_max_1 - d_min_1)));
    if ((d_28 > 0.0)) {
        mu_4 = clamp(((((h_8 * h_8) - (rho_1 * rho_1)) - (d_28 * d_28)) / ((2.0 * r_21) * d_28)), -1.0, 1.0);
    }
    float _e66 = mu_4;
    return float2(r_21, _e66);
}

float2 scatter_uv(SkyUniforms s_13, float r_9, float mu_s)
{
    float2 size_16 = float2(32.0, 32.0);
    float2 x_10 = float2((0.5 + (0.5 * mu_s)), ((r_9 - s_13.shell.x) / (s_13.shell.y - s_13.shell.x)));
    return (((clamp(x_10, (0.0).xx, (1.0).xx) * (size_16 - (1.0).xx)) + (0.5).xx) / size_16);
}

float2 view_angles(SkyUniforms s_14, float r_10, float2 uv_14, float2 size_3)
{
    float elevation_1 = (float)0;

    float2 x_11 = clamp((((uv_14 * size_3) - (0.5).xx) / (size_3 - (1.0).xx)), (0.0).xx, (1.0).xx);
    const float _e17 = horizon_elevation(s_14, r_10);
    elevation_1 = _e17;
    if ((x_11.y >= 0.5)) {
        float k_15 = ((2.0 * x_11.y) - 1.0);
        elevation_1 = (_e17 + ((k_15 * k_15) * (1.5707964 - _e17)));
    } else {
        float k_16 = (1.0 - (2.0 * x_11.y));
        elevation_1 = (_e17 - ((k_16 * k_16) * (_e17 + 1.5707964)));
    }
    float _e42 = elevation_1;
    return float2(_e42, (x_11.x * SKY_PI));
}

float aerial_slice_distance(SkyUniforms s_15, float slice)
{
    float k_17 = (slice / 32.0);
    return ((s_15.sun_seen.w * k_17) * k_17);
}

float rayleigh_phase(float c_16)
{
    return (0.059683103 * (1.0 + (c_16 * c_16)));
}

float mie_phase(float g_1, float c_17)
{
    float g2_1 = (g_1 * g_1);
    float k_18 = ((0.119366206 * (1.0 - g2_1)) / (2.0 + g2_1));
    return ((k_18 * (1.0 + (c_17 * c_17))) / pow(max(((1.0 + g2_1) - ((2.0 * g_1) * c_17)), 0.0001), 1.5));
}

float3 octa_dir(float2 uv_15)
{
    float3 d_9 = (float3)0;

    float2 p_45 = ((uv_15 * 2.0) - (1.0).xx);
    float y_4 = ((1.0 - abs(p_45.x)) - abs(p_45.y));
    d_9 = float3(p_45.x, y_4, p_45.y);
    if ((y_4 < 0.0)) {
        float2 q_18 = (((1.0).xx - abs(p_45.yx)) * ((p_45 >= (0.0).xx) ? (1.0).xx : (-1.0).xx));
        d_9 = float3(q_18.x, y_4, q_18.y);
    }
    float3 _e36 = d_9;
    return normalize(_e36);
}

float3 gi_oct_dir(float2 uv_16)
{
    float2 q_19 = ((uv_16 * 2.0) - (1.0).xx);
    float z_4 = ((1.0 - abs(q_19.x)) - abs(q_19.y));
    const float2 _e18 = oct_sign(q_19);
    return normalize(float3(((z_4 >= 0.0) ? q_19 : (((1.0).xx - abs(q_19.yx)) * _e18)), z_4));
}

ReflectiveTargets ConstructReflectiveTargets(float4 arg0, float4 arg1, float4 arg2, float4 arg3) {
    ReflectiveTargets ret = (ReflectiveTargets)0;
    ret.color = arg0;
    ret.surface = arg1;
    ret.weight = arg2;
    ret.environment = arg3;
    return ret;
}

ReflectiveTargets fs_reflective(FragmentInput_fs_reflective fragmentinput_fs_reflective)
{
    VertexOutput input_1 = { fragmentinput_fs_reflective.clip_position, fragmentinput_fs_reflective.color_7, fragmentinput_fs_reflective.world_normal, fragmentinput_fs_reflective.world_position_1, fragmentinput_fs_reflective.surface_3, fragmentinput_fs_reflective.local_105, fragmentinput_fs_reflective.local_normal, fragmentinput_fs_reflective.basis_x, fragmentinput_fs_reflective.basis_y, fragmentinput_fs_reflective.basis_z };
    float4 weight = (float4)0;
    float3 lit_ = (0.0).xxx;
    float3 dark = (0.0).xxx;
    int i = int(0);

    const float4 _e1 = shade_main(input_1);
    float4 _e3 = mirror_weight;
    weight = _e3;
    float _e6 = weight.x;
    float _e8 = weight.y;
    float _e10 = weight.z;
    if ((max(_e6, max(_e8, _e10)) > 0.0)) {
        float3 p_46 = input_1.world_position;
        uint2 loop_bound_37 = uint2(4294967295u, 4294967295u);
        bool loop_init_37 = true;
        while(true) {
            if (all(loop_bound_37 == uint2(0u, 0u))) { break; }
            loop_bound_37 -= uint2(loop_bound_37.y == 0u, 1u);
            if (!loop_init_37) {
                int _e39 = i;
                i = asint(asuint(_e39) + asuint(int(1)));
            }
            loop_init_37 = false;
            int _e24 = i;
            if ((_e24 < int(2))) {
            } else {
                break;
            }
            {
                float3 _e27 = dark;
                lit_ = _e27;
                int _e28 = i;
                const float4 _e35 = through_gas(p_46, float4((float(asint(asuint(int(1)) - asuint(_e28)))).xxx, 1.0));
                const float4 _e36 = aerial_layer(p_46, _e35);
                dark = _e36.xyz;
            }
        }
        float4 _e41 = weight;
        float3 _e43 = lit_;
        float3 _e44 = dark;
        float _e53 = weight.w;
        weight = float4((_e41.xyz * clamp((_e43 - _e44), (0.0).xxx, (1.0).xxx)), _e53);
    }
    float4 _e56 = mirror_surface;
    float4 _e57 = weight;
    float4 _e59 = mirror_environment;
    const ReflectiveTargets reflectivetargets = ConstructReflectiveTargets(_e1, _e56, _e57, _e59);
    return reflectivetargets;
}

