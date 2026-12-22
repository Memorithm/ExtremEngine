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

`TexturedGeometry::with_vertex_colors` adds an optional linear RGBA multiplier per vertex, every
component in `[0, 1]`. The shading multiplies the material's base colour by RGB and its alpha by A
before the mask test and before blending; geometry without colours behaves as white. A blended
material drawn over identical opaque geometry with a vertex alpha that goes from 0 to 1 therefore
fades in across the surface: the transparent pass tests depth with less-or-equal so that such a
coplanar layer is not rejected.

## Transparency

Materials with `AlphaMode::Mask` stay in the opaque pass and discard fragments below the cutoff.
Materials with `AlphaMode::Blend` or a transmission factor above zero leave the opaque pass and the
geometry prepass (the planes keep what is behind them) and are drawn in a transparent pass right
after the opaque one:

- Draws are sorted back to front by the distance from the eye to the centre of their world bounds,
  so the image does not depend on the order of the draw list. Ordering is per draw, not per
  triangle: interpenetrating transparent surfaces can still show order errors.
- The pass tests depth against the opaque scene without writing it and blends with premultiplied
  alpha. Single-sided materials keep only their front faces there.
- Before the pass, the finished opaque colour is captured into a texture of the frame size. A
  transmissive surface follows the refracted view ray a short fixed distance into the surface,
  projects that point to the screen and samples the capture there, widened by a 9-tap disc that
  grows with roughness. The sample replaces the ambient term behind the surface, so transmitted
  light is tinted by the base colour through the layered model. Index of refraction 1 bends
  nothing.
- The capture is taken from offscreen, developed and objective targets, and from a presented
  surface only when the platform allows sampling it. Otherwise transmission falls back to letting
  the destination through by its transmittance, without bending.

Screen-space refraction only sees what is on screen and in front of nothing else: content hidden
behind other opaque surfaces or outside the frame is clamped to the frame edge, and one
transparent surface does not refract another. In frames stored with the display tone curve the
captured colour is decoded only through the storage transfer, so refraction there is approximate;
developed (linear) frames are exact.

The qualification example checks that the blended frame is identical for both list orders, that
the nearer blended sphere dominates the overlap while the farther one still shows, that a glass
sphere moves part of the backdrop at index of refraction 1.5 and none at 1 while keeping its
light, that the geometry planes are untouched behind it, and that removing the transparent draw
restores the opaque frame exactly. It also renders a quad at half vertex colour (darker than the
plain quad) and a blended blue layer over an opaque red quad with alpha 0 on the left corners and 1
on the right ones: red must dominate on the left, blue on the right, and the blue share must grow
from left to middle to right.

## Limits

Imported surfaces are lit by the frame sun and a hemispherical fill that matches the regular
ambient (no environment probes yet), they neither cast nor receive sun shadows, and they are not
frustum-culled.
