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
- 55-joint rig: pelvis, 3 spine joints, 2 neck joints, head, 2 eyes,
  clavicles, arms, 3 phalanges per finger, legs, feet, toes. Each joint has a
  ball or hinge constraint.
- Skinned body mesh with continuous weights across joints and texture
  coordinates projected on the source picture.
- Distance-based automatic weights to bind any external mesh to the rig.
- Binary glTF export (skeleton, skin, inverse bind matrices, embedded
  texture, joint constraints in node extras).
- Example: `cargo run -p extrem_character --example image_to_character -- in.png out.glb`.

## Known limits of step 1

- No depth information: depths come from fixed width ratios; the back reuses
  the front colours.
- Arms are straight from shoulder to fingertip; a bent arm in the picture is
  straightened, so its texture can slide.
- Hands and fingers are generic; their size follows arm length.
- Long clothing hiding the legs falls back to average proportions.

## Next steps

1. Keypoint input: accept 2D keypoints (manual or from an optional local
   estimator) to place elbows, knees, wrists and the head precisely.
2. Optional side or back picture for real depths and a true back texture.
3. Mesh quality: welded single-surface body, subdivision, face detail.
4. Twist joints and corrective blend shapes; hand-off to the skeletal
   animation work (retargeting onto the 55-joint rig, constraint-aware IK).
5. Optional learned reconstruction backend behind a feature flag, with the
   parametric fit kept as fail-closed fallback.
6. Studio integration: drop an image, preview, export.
