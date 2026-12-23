//! Plays an imported skinned character on the GPU.
//!
//! [`SkinnedCharacter`] joins a [`SkinnedAsset`] read from a GLB to the GPU
//! skinning pass: it uploads the rest vertices and the morph targets once,
//! then per frame only morph weights and palettes, built from animation
//! poses. Morphing and skinning run in the same GPU pass. The skinned vertices stay on the
//! GPU in [`GpuSkin::output`], with the previous frame in
//! [`GpuSkin::previous_output`] for motion vectors.
use extrem_animation::dual_quat::DualQuat;
use extrem_animation::gltf::SkinnedAsset;
use extrem_animation::morph::MorphError;
use extrem_animation::skin::SkinVertex;
use extrem_animation::{AnimationClip, AnimationError, LocalPose, ModelPose, sample_clip};
use extrem_gpu::GpuContext;
use extrem_gpu::skinning::{
    GpuSkin, MorphTargetData, SkinPalette, SkinVertexData, SkinningError, SkinningMethod,
};
use extrem_math::Vec3;

/// Reason a character cannot be played.
#[derive(Clone, Debug, PartialEq)]
pub enum CharacterPlaybackError {
    Animation(AnimationError),
    Morph(MorphError),
    Skinning(SkinningError),
    /// The pose holds scale or shear, which dual quaternions cannot carry.
    NonRigidPose,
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
    asset: SkinnedAsset,
    skin: GpuSkin,
    morph_weights: Vec<f32>,
}

impl SkinnedCharacter {
    /// Uploads the rest vertices and morph targets, with the asset's default
    /// morph weights.
    pub fn new(gpu: &GpuContext, asset: SkinnedAsset) -> Result<Self, CharacterPlaybackError> {
        let morph_weights = asset.morph_weights.clone();
        let mut skin = GpuSkin::new(
            gpu.device(),
            &skin_vertex_data(&asset.vertices),
            asset.skeleton.len(),
        )?;
        skin.set_morph_targets(gpu.device(), &morph_target_data(&asset))?;
        skin.set_morph_weights(gpu.queue(), &morph_weights)?;
        Ok(Self {
            asset,
            skin,
            morph_weights,
        })
    }

    pub fn asset(&self) -> &SkinnedAsset {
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
