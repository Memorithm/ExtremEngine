//! GPU context/surface authority and native indexed world-mesh rendering.
mod atmosphere;
pub mod sky;
pub use sky::{AtmosphereModel, Exposure, PhysicalSky, SkyState};
pub mod volumetric;
pub use volumetric::{CloudLayer, HeightFog, Volumetrics};
pub mod ibl;
pub use ibl::{
    EnvironmentBaker, EnvironmentCube, EnvironmentLighting, EnvironmentSource, ReflectionProbe,
};
pub mod gi;
pub use gi::{IrradianceProbe, IrradianceProbes, ProbeState};
mod develop;
pub use develop::{
    MAX_GLOW_LEVELS, METERING_RANGE, Metering, PostProcess, SCENE_FORMAT, glow_levels,
};
mod wear;
pub use atmosphere::Atmosphere;
pub use wear::{ContactKind, SurfaceContact, SurfaceMark};
mod context;
pub use context::*;
mod frustum;
pub use frustum::{Aabb, Frustum, retain_draws_in_frustum, transform_aabb};
mod mesh_data;
pub use mesh_data::{
    MAX_FRAME_DRAWS, MAX_GEOMETRY_BYTES, MAX_LIGHT_INTENSITY, MAX_MESH_INDICES, MAX_MESH_VERTICES,
    MAX_RESIDENT_MESHES, MAX_SHININESS, MAX_TARGET_PIXELS, MeshData, MeshDraw, MeshError,
    MeshLight, MeshVertex, shade_blinn_phong, shade_lambert, transform_normal_reference,
    validate_extent, validate_frame, validate_lit_frame, validate_matrix,
    validate_normal_transform,
};
mod weather;
pub use weather::{Particle, ParticleKind, Weather};
pub mod local_light;
mod surface_light;
pub use local_light::{
    CLUSTER_GRID, LightColor, LightPower, LocalLight, LocalLightKind, LocalLights,
    MAX_LIGHTS_PER_CLUSTER, MAX_LOCAL_LIGHTS,
};
mod light_clusters;
pub use surface_light::{
    PROCEDURAL_EDGE, PROCEDURAL_SLOTS, PbrMaterial, ProceduralMaps, SurfacePattern,
};
mod cascades;
pub use cascades::{CascadeFrame, ContactShadows, MAX_SHADOW_CASCADES, ShadowCascades};
mod shadow_atlas;
pub use shadow_atlas::{
    AtlasTile, CUBE_FACES, LocalShadow, LocalShadowKind, LocalShadowRequest, ShadowAtlas,
    ShadowView,
};
mod geometry;
mod screen_space;
pub use screen_space::{AmbientOcclusion, ScreenReflections};
mod temporal;
pub use temporal::{
    MAX_JITTER_PHASES, MIN_RENDER_SCALE, TemporalSettings, jitter as temporal_jitter,
    radical_inverse,
};
mod mesh_renderer;
mod mesh_shader;
pub use extrem_render::{FramePass, FramePassPlan, FramePassRequest};
pub use geometry::GeometryPlane;
pub use mesh_renderer::{MeshFrameReport, MeshRenderer, MotionHistory};
mod mesh_safety;
mod mesh_uv;
pub use mesh_uv::TexturedGeometry;
mod texture;
pub use texture::{
    MAX_TEXTURE_BYTES, MAX_TEXTURE_DIMENSION, MAX_TEXTURE_PIXELS, MeshMaterial, TextureColorSpace,
    TextureData, TextureError,
};
mod gltf_static;
pub use gltf_static::{
    GltfImportError, ImportedGeometry, ImportedStaticMesh, import_static_glb, import_static_gltf,
};
mod overlay;
pub use overlay::OverlayRect;
mod image_decode;
pub use image_decode::{ImageFormat, MAX_ENCODED_IMAGE_BYTES, decode_image};
mod mipmap;
pub use mipmap::{MipChain, MipFilter, MipLevel, mip_level_count};
mod tangent;
pub use tangent::{generate_tangents, validate_tangents};
mod pbr_material;
pub use pbr_material::{
    AlphaMode, Clearcoat, FilterMode, GltfMaterial, MAX_EMISSIVE_STRENGTH, MaterialTexture,
    SamplerDesc, Sheen, SurfaceSample, TextureRole, TextureTransform, Transmission, WrapMode,
};
pub mod brdf;
mod gltf_material;
pub mod skinning;
pub use gltf_material::{MAX_DECODED_IMAGE_BYTES, MAX_IMAGES};
mod pbr_gpu;
pub use pbr_gpu::{
    GpuMaterial, MATERIAL_UNIFORM_BYTES, PbrLutTexture, SLOTS as MATERIAL_SLOTS,
    material_bind_group_layout, material_shader_source, pack_material_uniform, sampler_descriptor,
    upload_material_texture,
};
mod imported;
pub use imported::{ImportedDraw, MAX_IMPORTED_DRAWS};
mod heightmap;
mod skinned_mesh;
pub use heightmap::{
    HeightmapLayer, HeightmapPatch, HeightmapTile, MAX_HEIGHTMAP_PATCH_CELLS,
    MAX_HEIGHTMAP_PATCHES, MAX_HEIGHTMAP_TEXTURE_SIDE, MAX_HEIGHTMAP_TILES,
};
#[cfg(test)] mod dump_tmp;
