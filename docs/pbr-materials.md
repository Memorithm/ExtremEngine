# Imported PBR materials

ExtremEngine imports glTF 2.0 metal/roughness materials into `extrem_gpu::GltfMaterial` and shades
them with the WGSL library `crates/extrem_gpu/src/pbr.wgsl`. This document is the contract between
the importer, the CPU reference and the GPU material stage.

## Import

- Images: PNG and JPEG only, identified by signature. Dimensions are checked against the texture
  contract (4096 per axis) before allocation; at most 64 images and 256 MiB of decoded RGBA8 per
  document. An image used both as colour and as data is decoded once per colour space.
- Slots: base colour, metal/roughness (B = metal, G = roughness), normal (with scale), occlusion
  (R, with strength), emissive, plus clear coat (factor R, roughness G, normal), sheen (colour RGB,
  roughness A) and transmission (R). Index of refraction and emissive strength are factors.
- Every texture carries its glTF sampler (wrap, filters, mip filter), its texture-coordinate set
  (0 or 1) and an optional UV transform (scale, rotation, offset).
- `TEXCOORD_1` and `TANGENT` are imported. Normal-mapped primitives without `TANGENT` receive
  generated tangents (`generate_tangents`), `w = ±1` being the handedness.
- Alpha drives coverage only through `alpha_mode`. Optional unknown material extensions are
  ignored; required unknown extensions still reject the document.

## Mip chains

`MipChain::generate` builds every level down to 1x1 with area weights, so odd extents keep every
texel's contribution. Colour textures are averaged in linear light, normal maps are averaged as
vectors and renormalised, alpha is averaged linearly.

## Shading

`brdf.rs` is the reference; `pbr.wgsl` mirrors it:

- GGX distribution, height-correlated Smith visibility, Schlick Fresnel, IOR-driven dielectric
  reflectance.
- Multiple-scattering compensation from a 32x32 directional-albedo table (`PbrLut`), applied to
  direct light (`1 + f0 (1/E - 1)`) and to the split-sum ambient term. The diffuse lobe receives
  the energy left after all specular scattering. A white rough metal returns 1 in the furnace.
- Thin-surface transmission replaces part of the diffuse lobe and passes light from behind.
- Sheen adds a fibre lobe and scales the base by its directional albedo.
- Clear coat adds a second GGX lobe and attenuates everything beneath it by its Fresnel.

## GPU residency

`GpuMaterial::upload` uploads every texture with its full mip chain (sRGB formats for colour
slots), creates one sampler per slot and packs the factors into a 496-byte uniform. The bind group
layout (`material_bind_group_layout`) is fixed: binding 0 is the uniform, then texture `1 + 2i` and
sampler `2 + 2i` for slot `i` in `MATERIAL_SLOTS` order. `material_shader_source(group, implicit)`
returns the WGSL library plus the material bindings at the chosen group.

## Evidence

`cargo run -p extrem_gpu --example pbr_qualification -- out.ppm` runs on the adapter it finds and
fails on any mismatch: GPU against CPU shading for 72 layered surfaces, the GPU material stage
against `GltfMaterial::sample` (transforms, mirrored wrap, second UV set), every uploaded mip level
against the CPU chain, and pixel controls on a rendered row of spheres. The mesh qualification
workflow runs it on a software Vulkan adapter and keeps the image.

## In the frame

`MeshRenderer::set_imported_draws(&[ImportedDraw])` places imported primitives (a
`TexturedGeometry`, a `GltfMaterial` and a model matrix) in every following frame. They are drawn
after the regular draws of the main opaque pass, depth-tested against them, and written to the
normal/roughness, base colour/metalness and motion planes when the geometry prepass is enabled.
Meshes and materials stay resident while later lists reference the same `Arc`s. An empty list
removes them, and a frame without imported draws is pixel-identical to one rendered before they
were ever set.

Current limits, stated plainly: imported surfaces are lit by the frame sun and a hemispherical fill
that matches the regular ambient (no environment probes yet), they neither cast nor receive sun
shadows, they are not frustum-culled, and blended materials are drawn opaque.
