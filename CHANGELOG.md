# Changelog

## Unreleased

- A model connected to the local Studio server can create objects on demand: it describes parts, materials and motions as a bounded plan, an installed modelling application builds it, and the animated object lands in the project, optionally placed in the scene (`object_guide`, `object_preview`, `object_create`, docs/OBJETS_A_LA_DEMANDE.md).
- Animated objects made of moving parts are imported with their hierarchy, clips and behaviour (`extrem_animation::gltf::object`, `extrem_engine::animated_object`). The Studio plays them, with doors that open for visitors and collisions that follow.
- The mesh renderer draws on the software adapter of Windows, which crashed on its first draw. The main passes call each large shader function once and select between results instead of branching (docs/ADAPTATEUR_LOGICIEL_WINDOWS.md); images are unchanged.
- Meshes skinned on the GPU are drawn by the mesh renderer in every pass, with geometry-prepass motion from the skin's previous output (`MeshRenderer::set_skinned_mesh`, `MeshData::with_envelope`).
- Added opt-in horizon-based ambient occlusion and screen-space reflections that replace the environment's specular light where a ray finds the scene (`MeshRenderer::set_ambient_occlusion`, `MeshRenderer::set_screen_reflections`, docs/OCCLUSION_ET_REFLEXIONS.md).
- Added opt-in volumetric media: froxel height fog lit by the shadowed sun and local lights, and a raymarched cloud layer with ground shadows that reaches reflections, image-based lighting and exposure (`MeshRenderer::set_volumetrics`, Studio **Nuages 3D** and **Brouillard**, docs/NUAGES_ET_BROUILLARD.md). The physical sky gained a moonlit night with stars (`PhysicalSky::moonlit`).
- Geometry-prepass motion now covers deformations (foliage wind, pool water heights, CPU-deformed meshes through `MeshRenderer::render_with_history`), and particles, arcs and imported transparent surfaces write a reactivity mask that keeps temporal anti-aliasing from trailing them.
- Added opt-in temporal anti-aliasing for developed renderers: sub-pixel projection jitter, reprojection along unjittered geometry-buffer motion, neighbourhood clipping, contrast-adaptive sharpening and reconstruction from a dynamic internal resolution (`MeshRenderer::set_temporal`, `FramePass::TemporalResolve`).
- Added opt-in cascaded sun shadows with texel-snapped, rotation-stable cascades, cross-fading, a variable penumbra from the light size, screen-space contact shadows from the geometry prepass, and a shadow atlas planner for local lights (`MeshRenderer::set_shadow_cascades`, `ShadowAtlas`, docs/OMBRES.md).
- Added an opt-in physical sky: transmittance, multiple-scattering, sky-view and aerial-perspective tables built on the GPU and checked against a CPU reference, a photometric sun and EV100 exposure (`MeshRenderer::set_physical_sky`, Studio **Physique**).

## 0.1.0 - initial engine kernel

- Added a modular Rust workspace for ExtremEngine.
- Added typed entities, components, resources and lifecycle operations.
- Added startup, fixed-update, update, post-update and render schedules.
- Added fixed timestep configuration with a per-frame step cap.
- Added vector math, transforms and parent/child scene propagation.
- Added a replaceable render backend contract and a headless renderer.
- Added numerical simulation primitives for future SciRust/SciRS2 integration.
- Added typed asset handles, path normalization and in-memory asset registries.
- Added RON scene documents with hierarchy round-tripping and runtime instantiation.
- Added platform-neutral keyboard and mouse input state.
- Added camera projections and a dependency-checked render graph.
- Added deterministic rigid-body physics, gravity and ground contacts.
- Added audio command/backend boundaries and a null audio backend.
- Added editor inspection commands with selection and undo support.
- Added RK4 numerical integration alongside Euler integration.
- Added a native window host and redraw-driven event loop abstraction.
- Added headless `wgpu` device discovery and re-exported GPU/window APIs from the engine facade.
- Added workspace tests, a runnable sandbox and GitHub Actions CI.
