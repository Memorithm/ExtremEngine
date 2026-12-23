//! Import of articulated objects without a skin: a door, a crane, a machine.
//!
//! Every node of the file becomes one joint of a [`Skeleton`], so the clips of
//! this crate drive rigid parts exactly like they drive bones. The surfaces are
//! not decoded here: [`ObjectAsset::meshes`] says which joint carries which mesh
//! of the file, and a static mesh importer reads the triangles.
//!
//! The same fail-closed rules as [`import_skinned_glb`](super::import_skinned_glb)
//! apply. Files with a skin or with animated morph weights are refused.
use super::{
    AnimationContext, Document, GltfError, MAX_JOINTS, array, get, index, parent_first, split_glb,
};
use crate::{AnimationClip, Joint, JointId, Skeleton};
use extrem_math::{Mat4, Transform};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// An articulated object read from a GLB.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectAsset {
    /// The file's nodes in parent-first order, at rest.
    pub skeleton: Skeleton,
    /// Joint and mesh index of every node that carries a mesh.
    pub meshes: Vec<(JointId, usize)>,
    pub clips: Vec<AnimationClip>,
    /// Extras of the file's scene, left uninterpreted.
    pub extras: Option<Value>,
}

impl ObjectAsset {
    /// Joint of a node name.
    pub fn joint(&self, name: &str) -> Option<JointId> {
        self.skeleton
            .joints()
            .iter()
            .position(|j| j.name == name)
            .map(JointId)
    }

    /// Whether a clip moves this joint or one of its ancestors.
    pub fn is_moving(&self, joint: JointId) -> bool {
        let mut at = Some(joint);
        while let Some(j) = at {
            let driven = self.clips.iter().any(|c| {
                c.translation_tracks.iter().any(|t| t.joint == j)
                    || c.rotation_tracks.iter().any(|t| t.joint == j)
                    || c.scale_tracks.iter().any(|t| t.joint == j)
            });
            if driven {
                return true;
            }
            at = self.skeleton.joints().get(j.0).and_then(|j| j.parent);
        }
        false
    }
}

/// Reads the nodes and the node animations of a GLB.
pub fn import_object_glb(bytes: &[u8]) -> Result<ObjectAsset, GltfError> {
    let (json, bin) = split_glb(bytes)?;
    let root: Value = serde_json::from_slice(json).map_err(|e| GltfError::Json(e.to_string()))?;
    Document::new(&root, bin)?.import_object()
}

impl Document<'_> {
    fn import_object(&self) -> Result<ObjectAsset, GltfError> {
        if self.nodes.is_empty() {
            return Err(GltfError::Missing("nodes"));
        }
        if self.nodes.len() > MAX_JOINTS {
            return Err(GltfError::TooLarge("nodes"));
        }
        let parents = self.parents()?;
        let (order, position) = parent_first(&parents);
        let mesh_count = array(self.root, "meshes")?.len();
        let mut joints = Vec::with_capacity(order.len());
        let mut meshes = Vec::new();
        for (slot, &node) in order.iter().enumerate() {
            let value = &self.nodes[node];
            if get(value, "skin").is_some() {
                return Err(GltfError::Unsupported("skinned node in an object"));
            }
            if let Some(mesh) = index(value, "mesh")? {
                if mesh >= mesh_count {
                    return Err(GltfError::Invalid("mesh index"));
                }
                meshes.push((JointId(slot), mesh));
            }
            joints.push(Joint {
                name: get(value, "name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.is_empty())
                    .map_or_else(|| format!("node{node}"), str::to_owned),
                parent: parents[node].map(|p| JointId(position[p])),
                bind_pose: self.node_transform(node)?,
                inverse_bind_matrix: Mat4::IDENTITY,
            });
        }
        let skeleton = Skeleton::new(joints)?;

        let slots: HashMap<usize, usize> = (0..self.nodes.len()).map(|i| (i, i)).collect();
        let context = AnimationContext {
            slot_of_node: &slots,
            new_of_slot: &position,
            prefixes: &vec![Transform::IDENTITY; self.nodes.len()],
            folded_nodes: &HashSet::new(),
            // No node has this index: morph weights are refused as a path.
            mesh_node: usize::MAX,
            target_names: &[],
        };
        let mut clips = Vec::new();
        for (i, animation) in array(self.root, "animations")?.iter().enumerate() {
            if let (Some(clip), _) = self.animation(i, animation, &context)? {
                clip.validate_for_skeleton(&skeleton)?;
                clips.push(clip);
            }
        }
        let scene = index(self.root, "scene")?.unwrap_or(0);
        let extras = array(self.root, "scenes")?
            .get(scene)
            .and_then(|s| get(s, "extras"))
            .cloned();
        Ok(ObjectAsset {
            skeleton,
            meshes,
            clips,
            extras,
        })
    }
}
