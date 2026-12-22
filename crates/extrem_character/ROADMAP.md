# Characters from an image: roadmap

## Approach

A full 3D reconstruction from one picture normally needs a trained model.
`extrem_character` starts with a parametric fit that needs none: the body is
measured on the front-view silhouette, a detailed humanoid skeleton is placed
from those measures, and a closed body made of tubes is built and skinned
around it. Everything runs locally, deterministically, and in safe Rust.

Learned models are planned as optional inputs to the same pipeline (better
keypoints, depth), never as a hard dependency.

## Step 1 (this crate)

- Foreground extraction (transparent or uniform background).
- Silhouette measurements with plausible-range clamping.
- The engine's standard humanoid rig (`extrem.rig`, 72 joints: spine, neck,
  head and face, clavicles, arms with twist joints, 3 phalanges per finger,
  legs, feet, toes) fitted to the measured landmarks. Limbs are rotated and
  scaled as rigid copies so every anatomical limit, role, mirror and chain
  stays valid; the fitted bind pose satisfies every limit.
- Skinned body mesh with continuous weights across joints and texture
  coordinates projected on the source picture.
- Distance-based automatic weights to bind any external mesh to the rig.
- Binary glTF export (skeleton, skin, inverse bind matrices, embedded
  texture, joint limits in node extras, full rig definition in scene extras)
  and the rig alone as `extrem.rig` JSON.
- Example: `cargo run -p extrem_character --example image_to_character -- in.png out.glb`.

## Step 2: elbows, knees and keypoints

- The visible arm's centre line is traced on the silhouette; elbow and wrist
  follow it, so bent arms are rebuilt bent and their texture stays in place.
- Optional 2D keypoints (shoulder, elbow, wrist, hip, knee, ankle per side,
  in image pixels) replace any estimate; points outside the image are
  refused.
- Bent limbs are fitted so that the elbow or knee bend is a pure rotation
  about that joint's hinge axis: the bind pose stays inside every limit.

## Step 3: welded body

- Trunk, neck, head, arms, legs and feet become one signed distance field,
  joined with a smooth union; a single closed, consistently wound surface is
  extracted on a regular grid (one vertex per boundary cell), with normals
  from the field gradient.
- Skin weights blend the joint chains of the two nearest parts, so they stay
  continuous where parts meet. Palms and fingers, thinner than the grid,
  remain tubes.
- `MeshStyle::Tubes` keeps the step-1 surface.

## Step 4: side and back views

- `character_from_views` takes an optional side view (facing left or
  right) and an optional back view next to the front view.
- The side view gives the front and back of the body at every height; the
  trunk, neck and head take that depth (implausible measures fall back to
  the front-view estimate).
- The back view fills the right half of the texture; each triangle uses the
  picture it faces and seam vertices are duplicated.
- Example: `--side side.png [--side-faces-left] --back back.png`.

## Step 5: face and hands

- The head is welded on its own, finer grid with facial relief: nose,
  brow ridge, carved eye sockets, chin and jaw line, ears. The chin and the
  jaw line are skinned to the jaw joint, so opening the jaw opens the face.
- Each hand (palm and three-phalanx fingers) is welded on a grid sized
  from its finger radius; fingers are thin enough to keep clear gaps.
- Body, head and hands are separate closed, consistently wound surfaces
  that overlap at the neck and wrists. Very thin places may share a few
  edges between two sheets of a surface.

## Step 6: facial expressions

- 19 morph targets built on the face of every character: mouth open,
  smile and frown per side, pucker, wide, lips pressed, brows raised and
  lowered per side, eyes closed and wide per side, cheeks puffed, nose
  wrinkled, jaw clenched. Each is a smooth displacement placed on the face
  landmarks and limited to vertices skinned to the head and jaw; normal
  offsets come from re-shading the moved triangles.
- Presets (`Character::face.expressions`): neutral, joy, sadness, anger,
  surprise, fear, disgust, blink and one expression per viseme of
  `extrem_animation::face::Viseme`, named `viseme:<name>` like the
  joint-driven expressions. The studio preview shows them on a face
  close-up.
- Drivers (`Character::face.drivers`) map the face joints (jaw, upper
  eyelids, brows, lip corners) to the shapes, so joint clips also play
  expressions (`extrem_animation::morph`).
- The GLB stores them as sparse morph targets with `targetNames`, and the
  presets and drivers under `extrem.face` in the scene extras.
  `CharacterOptions::expressions = false` leaves them out.

## Known limits

- Without a side view, depths come from fixed width ratios; without a back
  view, the back reuses the front colours. Limb depths always come from the
  front view.
- Knees are only bent when keypoints say so (legs seen from the front
  rarely show their bend).
- Hands and fingers are generic; their size follows arm length.
- Long clothing hiding the legs falls back to average proportions.

## Next steps

1. Mesh quality: one adaptive grid instead of three, decimation, lips
   and eyelids geometry.
2. Corrective shapes for elbows, knees and shoulders; retargeting of
   clips onto the fitted rig through anatomical roles.
3. Optional learned reconstruction backend behind a feature flag, with the
   parametric fit kept as fail-closed fallback.
4. Studio: preview the expressions next to the skinning preview.
