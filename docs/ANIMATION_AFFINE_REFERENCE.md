# Affine palettes and position skinning

Local joints are authored as translation, rotation and scale. The full affine
model matrix must remain a matrix: a nonuniform scale above a rotated joint
may create shear that cannot be represented by another translation/rotation/
scale triplet. Flattening to triplets before applying the inverse bind can
deform even the simplest limb incorrectly.

`extrem_animation::affine_skinning::AffinePalette::from_local_pose` composes
parent matrices in joint order, then multiplies each model matrix by its
inverse bind matrix. Matrices and positions are in the common posed/bind
space of the input; convert imported bind matrices to that same space before
binding. Any scene instance transform belongs outside this palette.
`ModelPose` remains the convenience triplet representation for existing
consumers. No existing consumer is redirected by this change.

`PositionSkin` provides a reference CPU consumer for up to four influences
per position. Positive influences must resolve to a valid joint. Zero-weight
padding is not dereferenced. Positive weights must sum to one within 0.001;
small rounding residue is normalized at preparation, other values are rejected.
Binding and palette must reference the same immutable skeleton instance,
not merely have the same number of joints. Re-create the binding together
with its palette after a scene reload. Projective inverse binds, invalid
parents, mismatched poses and non-finite arithmetic are refused. A failed
deformation returns no partial frame.

The test fixture uses clips on a branching skeleton and an independent scalar
f64 position oracle. It checks 257 poses and 16 weighted vertices (4,112
positions), plus rest pose, nonuniform scaling, reflection, multiple roots,
invalid input, overflow and accidental reuse with a different skeleton.

```sh
cargo test --locked -p extrem_animation --test affine_skinning
```

This is a position oracle for integration and future renderer parity tests.
It does not build shaders, handle normals or tangents, import a character, or
make skinning visible in Studio by itself. It is not a GPU throughput result.
