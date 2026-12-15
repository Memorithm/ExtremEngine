# Affine palettes for skeletal deformation

Local joints are authored as translation, rotation and scale. The full affine
model matrix must remain a matrix: a nonuniform scale above a rotated joint
may create shear that cannot be represented by another translation/rotation/
scale triplet. Flattening to triplets before applying the inverse bind can
deform even the simplest limb incorrectly.

`extrem_animation::affine_skinning::AffinePalette::from_local_pose` composes
parent matrices in joint order, then multiplies each model matrix by its
inverse bind matrix. Matrices and positions use the common bind space of the
input; convert imported bind matrices to that space before producing a
palette. A scene instance transform belongs outside this palette.
`ModelPose` remains the convenience triplet representation for existing
consumers. No existing rigid-part consumer is redirected by this change.

Use the existing CPU deformation path for both positions and normals:

```rust,ignore
let palette = AffinePalette::from_local_pose(&skeleton, &local_pose)?;
let deformed = skin::deform(&mesh_vertices, palette.skin_matrices());
```

There is no second deformation path or weight policy. The palette refuses
invalid hierarchies, non-unit rotations, projective inverse binds and
non-finite matrix arithmetic before returning any matrices. The existing
deformer continues to own weight tolerances, joint lookups, normal handling
and all-or-nothing publication. The caller must pass the vertices bound to
that skeleton. Collapsed transforms can supply positions mathematically but
are rejected by the existing normal-producing deformer.

The test fixture uses clips on a branching skeleton and a separate scalar
f64 oracle. It checks 257 poses and 16 weighted vertices (4,112 positions and
their corresponding normals), plus rest pose, nonuniform scaling, reflection,
multiple roots, malformed palettes, singular maps, overflow and weights.

```sh
cargo test --locked -p extrem_animation --test affine_skinning
```

This qualifies an input path into the existing CPU reference. It does not
change the visible Studio character, import a new character, build a shader,
or measure hardware throughput.
