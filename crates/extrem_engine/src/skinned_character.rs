//! Plays an imported skinned character on the GPU.
//!
//! [`SkinnedCharacter`] joins a [`SkinnedAsset`] read from a GLB to the GPU
//! skinning pass: it uploads the rest vertices and the morph targets once,
//! then per frame only morph weights and palettes, built from animation
//! poses. Morphing and skinning run in the same GPU pass. The skinned vertices stay on the
//! GPU in [`GpuSkin::output`], with the previous frame in
//! [`GpuSkin::previous_output`] for motion vectors.
use crate::mesh::MeshInstance;
use extrem_animation::dual_quat::DualQuat;
use extrem_animation::gltf::{GltfError, SkinnedAsset, import_skinned_glb};
use extrem_animation::morph::MorphError;
use extrem_animation::skin::SkinVertex;
use extrem_animation::{AnimationClip, AnimationError, LocalPose, ModelPose, sample_clip};
use extrem_app::Time;
use extrem_character::RgbaImage;
use extrem_ecs::{Entity, World, WorldError};
use extrem_gpu::GpuContext;
use extrem_gpu::skinning::{
    GpuSkin, MorphTargetData, SkinPalette, SkinVertexData, SkinningError, SkinningMethod,
};
use extrem_gpu::{Aabb, MeshData, MeshError, MeshVertex};
use extrem_math::{Transform, Vec3};
use std::sync::Arc;

/// Reason a character cannot be played.
#[derive(Clone, Debug, PartialEq)]
pub enum CharacterPlaybackError {
    Animation(AnimationError),
    Morph(MorphError),
    Skinning(SkinningError),
    /// The pose holds scale or shear, which dual quaternions cannot carry.
    NonRigidPose,
    Import(GltfError),
    Mesh(MeshError),
    /// An animator names a clip the asset does not have.
    UnknownClip(usize),
    World(WorldError),
}

impl From<GltfError> for CharacterPlaybackError {
    fn from(e: GltfError) -> Self {
        Self::Import(e)
    }
}

impl From<MeshError> for CharacterPlaybackError {
    fn from(e: MeshError) -> Self {
        Self::Mesh(e)
    }
}

impl From<AnimationError> for CharacterPlaybackError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl From<MorphError> for CharacterPlaybackError {
    fn from(e: MorphError) -> Self {
        Self::Morph(e)
    }
}

impl From<SkinningError> for CharacterPlaybackError {
    fn from(e: SkinningError) -> Self {
        Self::Skinning(e)
    }
}

impl std::fmt::Display for CharacterPlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for CharacterPlaybackError {}

/// Converts reference vertices to the GPU layout.
pub fn skin_vertex_data(vertices: &[SkinVertex]) -> Vec<SkinVertexData> {
    vertices
        .iter()
        .map(|v| SkinVertexData {
            position: [v.position.x, v.position.y, v.position.z],
            normal: [v.normal.x, v.normal.y, v.normal.z],
            joints: v.influences.map(|(j, _)| j.0 as u32),
            weights: v.influences.map(|(_, w)| w),
        })
        .collect()
}

/// Skinning palette of a pose, in the layout the GPU pass reads.
#[derive(Clone, Debug, PartialEq)]
pub enum PosePalette {
    Matrices(Vec<[f32; 16]>),
    DualQuaternions(Vec<[f32; 8]>),
}

impl PosePalette {
    /// Builds the palette of `pose` for `method`.
    pub fn new(
        asset: &SkinnedAsset,
        pose: &LocalPose,
        method: SkinningMethod,
    ) -> Result<Self, CharacterPlaybackError> {
        let matrices =
            ModelPose::from_local_pose(pose, &asset.skeleton)?.matrix_palette(&asset.skeleton)?;
        Ok(match method {
            SkinningMethod::Linear => Self::Matrices(matrices.iter().map(|m| m.data).collect()),
            SkinningMethod::DualQuaternion => Self::DualQuaternions(
                matrices
                    .iter()
                    .map(|m| {
                        DualQuat::from_matrix(m)
                            .map(|q| q.to_array())
                            .map_err(|_| CharacterPlaybackError::NonRigidPose)
                    })
                    .collect::<Result<_, _>>()?,
            ),
        })
    }

    pub fn as_skin_palette(&self) -> SkinPalette<'_> {
        match self {
            Self::Matrices(m) => SkinPalette::Matrices(m),
            Self::DualQuaternions(q) => SkinPalette::DualQuaternions(q),
        }
    }
}

/// An imported character with its GPU skinning resources.
pub struct SkinnedCharacter {
    asset: Arc<SkinnedAsset>,
    skin: GpuSkin,
    morph_weights: Vec<f32>,
}

impl SkinnedCharacter {
    /// Uploads the rest vertices and morph targets, with the asset's default
    /// morph weights and the bind-pose palette, so the character can be drawn
    /// at once.
    pub fn new(
        gpu: &GpuContext,
        asset: impl Into<Arc<SkinnedAsset>>,
    ) -> Result<Self, CharacterPlaybackError> {
        let asset = asset.into();
        let morph_weights = asset.morph_weights.clone();
        let mut skin = GpuSkin::new(
            gpu.device(),
            &skin_vertex_data(&asset.vertices),
            asset.skeleton.len(),
        )?;
        skin.set_morph_targets(gpu.device(), &morph_target_data(&asset))?;
        skin.set_morph_weights(gpu.queue(), &morph_weights)?;
        let bind = PosePalette::new(
            &asset,
            &LocalPose::from_bind_pose(&asset.skeleton),
            SkinningMethod::Linear,
        )?;
        skin.upload(gpu.queue(), bind.as_skin_palette())?;
        Ok(Self {
            asset,
            skin,
            morph_weights,
        })
    }

    pub fn asset(&self) -> &Arc<SkinnedAsset> {
        &self.asset
    }

    pub fn skin(&self) -> &GpuSkin {
        &self.skin
    }

    pub fn morph_weights(&self) -> &[f32] {
        &self.morph_weights
    }

    /// Uploads new morph weights, one per target. On refusal the previous
    /// weights stay.
    pub fn set_morph_weights(
        &mut self,
        gpu: &GpuContext,
        weights: &[f32],
    ) -> Result<(), CharacterPlaybackError> {
        if weights == self.morph_weights.as_slice() {
            return Ok(());
        }
        let rest = morphed_vertices(&self.asset, weights)?;
        self.skin
            .update_rest(gpu.queue(), &skin_vertex_data(&rest))?;
        self.morph_weights = weights.to_vec();
        Ok(())
    }

    /// Uploads the palette of `pose`.
    pub fn set_pose(
        &mut self,
        gpu: &GpuContext,
        pose: &LocalPose,
        method: SkinningMethod,
    ) -> Result<(), CharacterPlaybackError> {
        let palette = PosePalette::new(&self.asset, pose, method)?;
        self.skin.upload(gpu.queue(), palette.as_skin_palette())?;
        Ok(())
    }

    /// Samples one of the asset's clips at `time` and uploads its palette.
    pub fn play(
        &mut self,
        gpu: &GpuContext,
        clip: &AnimationClip,
        time: f32,
        looping: bool,
        method: SkinningMethod,
    ) -> Result<(), CharacterPlaybackError> {
        let pose = sample_clip(clip, &self.asset.skeleton, time, looping)?;
        self.set_pose(gpu, &pose, method)
    }

    /// Runs the skinning pass in its own submission. To record it into a
    /// frame's encoder instead, call [`GpuSkin::encode`] on [`Self::skin`].
    pub fn submit(&self, gpu: &GpuContext) {
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        self.skin.encode(&mut encoder);
        gpu.queue().submit([encoder.finish()]);
    }
}

/// The asset's morph targets in the GPU layout.
pub fn morph_target_data(asset: &SkinnedAsset) -> Vec<MorphTargetData> {
    let v3 = |v: &Vec3| [v.x, v.y, v.z];
    asset
        .morphs
        .targets()
        .iter()
        .map(|t| MorphTargetData {
            vertices: t.vertices.clone(),
            positions: t.positions.iter().map(v3).collect(),
            normals: t.normals.iter().map(v3).collect(),
        })
        .collect()
}

/// Rest vertices with `weights` applied to the asset's morph targets, on the
/// CPU (reference for the GPU morph stage).
pub fn morphed_vertices(
    asset: &SkinnedAsset,
    weights: &[f32],
) -> Result<Vec<SkinVertex>, CharacterPlaybackError> {
    if asset.morphs.is_empty() && weights.is_empty() {
        return Ok(asset.vertices.clone());
    }
    let positions: Vec<Vec3> = asset.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<Vec3> = asset.vertices.iter().map(|v| v.normal).collect();
    let (mut p, mut n) = (Vec::new(), Vec::new());
    asset
        .morphs
        .apply(weights, &positions, &normals, &mut p, &mut n)?;
    Ok(asset
        .vertices
        .iter()
        .zip(p.into_iter().zip(n))
        .map(|(v, (position, normal))| SkinVertex {
            position,
            normal,
            influences: v.influences,
        })
        .collect())
}

/// An imported character ready to be placed in a world: the asset and the
/// mesh the renderer draws with the GPU-skinned vertices.
#[derive(Clone, Debug)]
pub struct CharacterModel {
    asset: Arc<SkinnedAsset>,
    mesh: Arc<MeshData>,
}

impl CharacterModel {
    /// Builds the drawable mesh: vertex colours from the base colour texture
    /// (PNG, sampled at each vertex's texture coordinate and converted to
    /// linear) times the base colour factor; bounds widened to the reach of
    /// the skeleton (see [`character_envelope`]).
    pub fn new(asset: impl Into<Arc<SkinnedAsset>>) -> Result<Self, CharacterPlaybackError> {
        let asset = asset.into();
        let colors = vertex_colors(&asset);
        let vertices = asset
            .vertices
            .iter()
            .zip(&colors)
            .map(|(v, &color)| MeshVertex {
                position: [v.position.x, v.position.y, v.position.z],
                color,
            })
            .collect();
        let normals = asset
            .vertices
            .iter()
            .map(|v| [v.normal.x, v.normal.y, v.normal.z])
            .collect();
        let mesh = MeshData::new_with_normals(vertices, normals, asset.indices.clone())?
            .with_envelope(character_envelope(&asset)?)?;
        Ok(Self { asset, mesh })
    }

    /// Imports a GLB and builds its model.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, CharacterPlaybackError> {
        Self::new(import_skinned_glb(bytes)?)
    }

    pub fn asset(&self) -> &Arc<SkinnedAsset> {
        &self.asset
    }

    /// The template mesh. Each placed character draws its own copy (the
    /// renderer binds one skin per mesh).
    pub fn mesh(&self) -> &Arc<MeshData> {
        &self.mesh
    }
}

/// Object-space box that every vertex stays inside for any rotation of the
/// joints: around the root joint, a sphere whose radius is the longest path
/// from the root through a vertex's joints to the vertex, grown by the
/// translation key displacements summed along that joint's ancestry. Joint scale animation is
/// not covered.
pub fn character_envelope(asset: &SkinnedAsset) -> Result<Aabb, CharacterPlaybackError> {
    let skeleton = &asset.skeleton;
    let model = ModelPose::from_local_pose(&LocalPose::from_bind_pose(skeleton), skeleton)?;
    let positions: Vec<Vec3> = model.transforms.iter().map(|t| t.translation).collect();
    let mut depth = vec![0f32; skeleton.len()];
    for (i, joint) in skeleton.joints().iter().enumerate() {
        if let Some(p) = joint.parent {
            depth[i] = depth[p.0] + (positions[i] - positions[p.0]).length();
        }
    }
    let root = skeleton
        .joints()
        .iter()
        .position(|j| j.parent.is_none())
        .unwrap_or(0);
    // Translation keys may move a joint away from its bind offset; a vertex
    // moves by the sum of the displacements along its joint's ancestry.
    let mut travel = vec![0f32; skeleton.len()];
    for clip in &asset.clips {
        for track in &clip.translation_tracks {
            let bind = skeleton.joints()[track.joint.0].bind_pose.translation;
            for key in &track.keyframes {
                let t = &mut travel[track.joint.0];
                *t = t.max((key.value - bind).length());
            }
        }
    }
    for (i, joint) in skeleton.joints().iter().enumerate() {
        if let Some(p) = joint.parent {
            travel[i] += travel[p.0];
        }
    }
    let mut r = 0f32;
    for v in &asset.vertices {
        for (joint, weight) in v.influences {
            if weight > 0. {
                let reach =
                    depth[joint.0] + travel[joint.0] + (v.position - positions[joint.0]).length();
                r = r.max(reach);
            }
        }
    }
    let c = positions[root];
    Aabb::from_min_max([c.x - r, c.y - r, c.z - r], [c.x + r, c.y + r, c.z + r])
        .map_err(CharacterPlaybackError::Mesh)
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn vertex_colors(asset: &SkinnedAsset) -> Vec<[f32; 3]> {
    let (factor, image) = match &asset.material {
        Some(m) => (
            m.base_color,
            m.base_color_image
                .as_ref()
                .filter(|i| i.mime_type == "image/png")
                .and_then(|i| RgbaImage::decode_png(&i.bytes).ok()),
        ),
        None => ([1.; 4], None),
    };
    asset
        .vertices
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let texel = match (&image, asset.uvs.get(i)) {
                (Some(img), Some(uv)) => {
                    // Texture coordinates start at the top left; clamp to the edge.
                    let x = (uv[0].clamp(0., 1.) * (img.width() - 1) as f32).round() as u32;
                    let y = (uv[1].clamp(0., 1.) * (img.height() - 1) as f32).round() as u32;
                    let p = img.pixel(x, y);
                    [
                        srgb_to_linear(p[0]),
                        srgb_to_linear(p[1]),
                        srgb_to_linear(p[2]),
                    ]
                }
                _ => [1.; 3],
            };
            [0, 1, 2].map(|k| (texel[k] * factor[k]).clamp(0., 1.))
        })
        .collect()
}

/// A placed character. The renderer skins it on the GPU every frame from
/// `pose` and `morph_weights`. Not `Clone`: each instance owns a distinct
/// mesh, since the renderer binds one skin per mesh; build another with
/// [`CharacterInstance::new`].
#[derive(Debug)]
pub struct CharacterInstance {
    model: CharacterModel,
    /// Local pose of the asset's skeleton.
    pub pose: LocalPose,
    /// One weight per morph target of the asset.
    pub morph_weights: Vec<f32>,
    pub method: SkinningMethod,
}

impl CharacterInstance {
    /// At the bind pose with the asset's default morph weights, with its own
    /// copy of the model's mesh.
    pub fn new(model: &CharacterModel) -> Result<Self, CharacterPlaybackError> {
        let asset = &model.asset;
        Ok(Self {
            model: CharacterModel {
                asset: Arc::clone(asset),
                mesh: model.mesh.with_envelope(model.mesh.local_aabb())?,
            },
            pose: LocalPose::from_bind_pose(&asset.skeleton),
            morph_weights: asset.morph_weights.clone(),
            method: SkinningMethod::Linear,
        })
    }

    pub fn model(&self) -> &CharacterModel {
        &self.model
    }
}

/// Plays the asset's clips on a [`CharacterInstance`]; see
/// [`animate_characters`].
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterAnimator {
    /// Index into the asset's joint clips.
    pub clip: Option<usize>,
    /// Index into the asset's morph weight clips.
    pub morph_clip: Option<usize>,
    pub time: f32,
    pub speed: f32,
    pub looping: bool,
}

impl Default for CharacterAnimator {
    fn default() -> Self {
        Self {
            clip: None,
            morph_clip: None,
            time: 0.,
            speed: 1.,
            looping: true,
        }
    }
}

/// Places a character: transform, mesh instance (drawn by the mesh renderer
/// with GPU-skinned vertices) and [`CharacterInstance`].
pub fn spawn_character(
    world: &mut World,
    model: &CharacterModel,
    transform: Transform,
) -> Result<Entity, CharacterPlaybackError> {
    let instance = CharacterInstance::new(model)?;
    let entity = world.spawn(transform);
    world
        .insert(
            entity,
            MeshInstance {
                geometry: Arc::clone(instance.model.mesh()),
                color: [1.; 4],
                shininess: 0.,
            },
        )
        .map_err(CharacterPlaybackError::World)?;
    world
        .insert(entity, instance)
        .map_err(CharacterPlaybackError::World)?;
    Ok(entity)
}

/// Advances every [`CharacterAnimator`] by `dt` seconds and writes the
/// sampled pose and morph weights into its [`CharacterInstance`]. An
/// animator whose clip is missing or fails to sample leaves the pose as it
/// was; the first error is returned after all characters are processed.
pub fn animate_characters(world: &mut World, dt: f32) -> Result<(), CharacterPlaybackError> {
    let entities: Vec<Entity> = world.iter::<CharacterAnimator>().map(|(e, _)| e).collect();
    let mut first_error = None;
    for entity in entities {
        let Some(animator) = world.get_mut::<CharacterAnimator>(entity) else {
            continue;
        };
        if dt.is_finite() && animator.speed.is_finite() {
            animator.time += dt * animator.speed;
        }
        let animator = animator.clone();
        let Some(instance) = world.get_mut::<CharacterInstance>(entity) else {
            continue;
        };
        let asset = Arc::clone(&instance.model.asset);
        let result = (|| -> Result<(), CharacterPlaybackError> {
            if let Some(i) = animator.clip {
                let clip = asset
                    .clips
                    .get(i)
                    .ok_or(CharacterPlaybackError::UnknownClip(i))?;
                instance.pose =
                    sample_clip(clip, &asset.skeleton, animator.time, animator.looping)?;
            }
            if let Some(i) = animator.morph_clip {
                let clip = asset
                    .morph_clips
                    .get(i)
                    .ok_or(CharacterPlaybackError::UnknownClip(i))?;
                instance.morph_weights = clip
                    .bind(&asset.morphs)?
                    .sample(animator.time, animator.looping)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Resource holding the last error of [`character_animation_system`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharacterAnimationStatus {
    pub last_error: Option<CharacterPlaybackError>,
}

/// [`animate_characters`] as an application system, for
/// `app.add_systems(Stage::Update, character_animation_system)`. Errors are
/// kept in the [`CharacterAnimationStatus`] resource.
pub fn character_animation_system(world: &mut World, time: Time) {
    let result = animate_characters(world, time.delta_seconds);
    world.insert_resource(CharacterAnimationStatus {
        last_error: result.err(),
    });
}
