# Static GLB and glTF import

`extrem_gpu::import_static_glb` is a fail-closed decoder for glTF 2.0 binary containers.

## Claims

- Imports `TRIANGLES` primitives into validated `MeshData`, with optional `TexturedGeometry` when `TEXCOORD_0` is present.
- Uses authored `NORMAL` when provided; otherwise derives area-weighted normals via `MeshData::new`.
- Applies opaque `pbrMetallicRoughness.baseColorFactor` as a linear multiplier of vertex RGB (white by default).
- Rejects skins, morphs, sparse accessors, required extensions, external URIs, textures, non-triangle modes and transparent base-color alpha.

## Non-claims

- Not a full glTF 2.0 implementation.
- Does not load embedded images or fetch remote buffers.
- Does not apply node/scene transforms, animations, cameras, skins or PBR shading.
- Does not claim Meshopt/Draco/KTX2 support.

Evidence: unit tests in `crates/extrem_gpu/src/gltf_static.rs`.

## JSON and Studio

`extrem_gpu::import_static_gltf` accepts one JSON buffer. Standard padded Base64 with MIME type application/octet-stream or application/gltf-buffer is decoded directly. For a sibling buffer the resolver receives only an ASCII .bin basename beginning with a letter or digit and containing letters, digits, dot, underscore or hyphen. The resolver owns I/O and must bound reads. Both formats use the same validated primitive decoder.

Studio combines the primitives in mesh-local space, normalizes the bounds and adjusts normals for non-uniform scaling. Thin axes use a 0.01 minimum handle extent. Thumbnails sample at most 1,024 triangles. Selection tests the actual triangles after the bounds test. The reserved entity name `@<FNV-1a 64 hex>:<filename>` references a catalog item. Bundled examples use a demo/ prefix. The checksum detects accidental source changes and provides no authenticity guarantee. The editor checks the catalog before save and on a staged reload.
