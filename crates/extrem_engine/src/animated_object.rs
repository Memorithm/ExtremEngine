//! Imported objects whose rigid parts move: doors, cranes, machines.
//!
//! An [`ObjectModel`] joins the node hierarchy and clips of a GLB to its
//! surfaces. The file may describe how it behaves in the `extrem.object` extra
//! of its scene (see [`ObjectBehavior`]): what starts the motion, and the boxes
//! that stop bodies. Place it with [`spawn_object`], advance every object with
//! [`animate_objects`], and hand [`object_draws`] to
//! [`MeshRenderer::set_imported_draws`](extrem_gpu::MeshRenderer::set_imported_draws).
use extrem_animation::gltf::GltfError;
use extrem_animation::gltf::object::{ObjectAsset, import_object_glb};
use extrem_animation::{AnimationError, JointId, LocalPose, ModelPose, sample_clip};
use extrem_ecs::{Entity, World, WorldError};
use extrem_gpu::{
    Aabb, GltfImportError, GltfMaterial, ImportedDraw, ImportedGeometry, MAX_IMPORTED_DRAWS,
    MeshError, TexturedGeometry, import_static_glb, transform_aabb,
};
use extrem_math::{Mat4, Transform, Vec3};
use extrem_scene::{GlobalTransform, Visibility};
use serde::Deserialize;
use std::sync::Arc;

/// Key of the behaviour in the extras of the file's scene.
pub const BEHAVIOR_KEY: &str = "extrem.object";
/// Largest number of collision boxes in one object.
pub const MAX_SOLIDS: usize = 64;
/// Vertical reach of a proximity trigger, in metres.
const TRIGGER_HEIGHT: f32 = 2.5;

/// Reason an object cannot be imported or played.
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectError {
    Hierarchy(GltfError),
    Surface(GltfImportError),
    Animation(AnimationError),
    Mesh(MeshError),
    /// The embedded behaviour does not match its contract.
    Behavior(String),
    /// An animator names a clip the object does not have.
    UnknownClip(usize),
    /// Too many surfaces for one frame.
    Capacity,
    World(WorldError),
}

impl From<GltfError> for ObjectError {
    fn from(e: GltfError) -> Self {
        Self::Hierarchy(e)
    }
}

impl From<GltfImportError> for ObjectError {
    fn from(e: GltfImportError) -> Self {
        Self::Surface(e)
    }
}

impl From<AnimationError> for ObjectError {
    fn from(e: AnimationError) -> Self {
        Self::Animation(e)
    }
}

impl From<MeshError> for ObjectError {
    fn from(e: MeshError) -> Self {
        Self::Mesh(e)
    }
}

impl std::fmt::Display for ObjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hierarchy(e) => write!(f, "object hierarchy refused: {e}"),
            Self::Surface(e) => write!(f, "object surface refused: {e}"),
            Self::Animation(e) => write!(f, "object animation refused: {e:?}"),
            Self::Mesh(e) => write!(f, "object bounds refused: {e}"),
            Self::Behavior(e) => write!(f, "object behaviour refused: {e}"),
            Self::UnknownClip(i) => write!(f, "object has no clip {i}"),
            Self::Capacity => write!(f, "too many object surfaces"),
            Self::World(e) => write!(f, "object entity refused: {e:?}"),
        }
    }
}

impl std::error::Error for ObjectError {}

/// What moves an object.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ObjectTrigger {
    /// Stays at rest until the application moves its clock.
    #[default]
    Manual,
    /// Plays its clip in a loop.
    Loop,
    /// Plays its clip forward while someone stands closer than this many
    /// metres, and backward to rest once everyone has left.
    Proximity(f32),
}

/// A box that stops bodies, in the frame of the joint that carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectSolid {
    pub joint: JointId,
    pub center: Vec3,
    pub half: Vec3,
}

/// Behaviour embedded in the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectBehavior {
    pub trigger: ObjectTrigger,
    /// Clip played by the trigger.
    pub clip: Option<usize>,
    pub solids: Vec<ObjectSolid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BehaviorFile {
    version: u32,
    trigger: String,
    clip: Option<String>,
    distance: Option<f32>,
    #[serde(default)]
    solids: Vec<SolidFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SolidFile {
    node: String,
    center: [f32; 3],
    half: [f32; 3],
}

impl ObjectBehavior {
    fn read(asset: &ObjectAsset) -> Result<Option<Self>, ObjectError> {
        let refuse = |why: &str| ObjectError::Behavior(why.to_owned());
        let Some(value) = asset.extras.as_ref().and_then(|e| e.get(BEHAVIOR_KEY)) else {
            return Ok(None);
        };
        // Modelling tools store nested extras either as an object or as text.
        let file: BehaviorFile = match value.as_str() {
            Some(text) => serde_json::from_str(text),
            None => serde_json::from_value(value.clone()),
        }
        .map_err(|e| ObjectError::Behavior(e.to_string()))?;
        if file.version != 1 {
            return Err(refuse("unknown version"));
        }
        let clip = match &file.clip {
            None => None,
            Some(name) => Some(
                asset
                    .clips
                    .iter()
                    .position(|c| c.name == *name)
                    .ok_or_else(|| refuse("the triggered clip is absent"))?,
            ),
        };
        let trigger = match (file.trigger.as_str(), file.distance) {
            ("manual", None) => ObjectTrigger::Manual,
            ("loop", None) => ObjectTrigger::Loop,
            ("proximity", Some(d)) if (0.1..=50.).contains(&d) => ObjectTrigger::Proximity(d),
            _ => return Err(refuse("unknown trigger or distance out of range")),
        };
        if trigger != ObjectTrigger::Manual && clip.is_none() {
            return Err(refuse("the trigger has no clip"));
        }
        if file.solids.len() > MAX_SOLIDS {
            return Err(refuse("too many collision boxes"));
        }
        let solids = file
            .solids
            .iter()
            .map(|s| {
                let vector = |[x, y, z]: [f32; 3]| Vec3::new(x, y, z);
                if !s.center.iter().all(|v| v.is_finite())
                    || !s.half.iter().all(|v| v.is_finite() && *v > 0.)
                {
                    return Err(refuse("invalid collision box"));
                }
                Ok(ObjectSolid {
                    joint: asset
                        .joint(&s.node)
                        .ok_or_else(|| refuse("a collision box names an absent node"))?,
                    center: vector(s.center),
                    half: vector(s.half),
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Some(Self {
            trigger,
            clip,
            solids,
        }))
    }
}

/// One surface of an object, in the frame of its joint.
#[derive(Clone, Debug)]
pub struct ObjectPart {
    pub joint: JointId,
    pub geometry: Arc<TexturedGeometry>,
    pub material: Arc<GltfMaterial>,
}

/// An imported object shared by every place it is drawn.
#[derive(Clone, Debug)]
pub struct ObjectModel {
    asset: Arc<ObjectAsset>,
    parts: Arc<[ObjectPart]>,
    behavior: ObjectBehavior,
    described: bool,
    rest: Arc<[Transform]>,
    bounds: Aabb,
}

impl ObjectModel {
    pub fn from_glb(bytes: &[u8]) -> Result<Self, ObjectError> {
        let asset = import_object_glb(bytes)?;
        let surfaces = import_static_glb(bytes)?;
        let mut parts = Vec::new();
        for &(joint, mesh) in &asset.meshes {
            for surface in surfaces.iter().filter(|s| s.mesh_index == mesh) {
                if parts.len() == MAX_IMPORTED_DRAWS {
                    return Err(ObjectError::Capacity);
                }
                let geometry = match &surface.geometry {
                    ImportedGeometry::Textured(mesh) => Arc::clone(mesh),
                    ImportedGeometry::Untextured(mesh) => {
                        let count = mesh.vertices().len();
                        TexturedGeometry::new(Arc::clone(mesh), vec![[0.; 2]; count])
                            .map_err(|e| ObjectError::Surface(e.into()))?
                    }
                };
                parts.push(ObjectPart {
                    joint,
                    geometry,
                    material: Arc::clone(&surface.material),
                });
            }
        }
        if parts.is_empty() {
            return Err(ObjectError::Hierarchy(GltfError::Missing("mesh node")));
        }
        let rest: Arc<[Transform]> = ModelPose::from_local_pose(
            &LocalPose::from_bind_pose(&asset.skeleton),
            &asset.skeleton,
        )?
        .transforms
        .into();
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for part in &parts {
            let model = rest[part.joint.0].to_mat4().data;
            let b = transform_aabb(&model, part.geometry.mesh().local_aabb())?;
            for i in 0..3 {
                lo[i] = lo[i].min(b.min[i]);
                hi[i] = hi[i].max(b.max[i]);
            }
        }
        let behavior = ObjectBehavior::read(&asset)?;
        Ok(Self {
            described: behavior.is_some(),
            behavior: behavior.unwrap_or_default(),
            asset: Arc::new(asset),
            parts: parts.into(),
            rest,
            bounds: Aabb::from_min_max(lo, hi)?,
        })
    }

    pub fn asset(&self) -> &Arc<ObjectAsset> {
        &self.asset
    }

    pub fn parts(&self) -> &[ObjectPart] {
        &self.parts
    }

    pub fn behavior(&self) -> &ObjectBehavior {
        &self.behavior
    }

    /// Whether the file itself carries an `extrem.object` behaviour.
    pub fn is_described(&self) -> bool {
        self.described
    }

    /// Bounds of the object at rest, in its own frame.
    pub fn bounds(&self) -> Aabb {
        self.bounds
    }

    /// Transform of every joint at rest, in the object's frame.
    pub fn rest(&self) -> &Arc<[Transform]> {
        &self.rest
    }

    /// Transform of every joint at `time` in a clip, in the object's frame.
    pub fn pose(
        &self,
        clip: usize,
        time: f32,
        looping: bool,
    ) -> Result<Arc<[Transform]>, ObjectError> {
        let skeleton = &self.asset.skeleton;
        let clip = self
            .asset
            .clips
            .get(clip)
            .ok_or(ObjectError::UnknownClip(clip))?;
        let pose = sample_clip(clip, skeleton, time, looping)?;
        Ok(ModelPose::from_local_pose(&pose, skeleton)?
            .transforms
            .into())
    }

    /// Surfaces of the object in a pose returned by [`Self::pose`] or
    /// [`Self::rest`], placed by `root`.
    pub fn draws<'a>(
        &'a self,
        pose: &'a [Transform],
        root: Mat4,
    ) -> impl Iterator<Item = ImportedDraw> + 'a {
        self.parts.iter().filter_map(move |part| {
            Some(ImportedDraw {
                geometry: Arc::clone(&part.geometry),
                material: Arc::clone(&part.material),
                model: root.multiply(pose.get(part.joint.0)?.to_mat4()).data,
            })
        })
    }

    /// Duration of the triggered clip, or zero.
    pub fn duration(&self) -> f32 {
        self.behavior
            .clip
            .and_then(|i| self.asset.clips.get(i))
            .map_or(0., |c| c.duration)
    }

    /// Next clock value of the behaviour after `dt` seconds. `near` tells
    /// whether someone stands within the trigger distance.
    pub fn advance(&self, time: f32, dt: f32, near: bool) -> f32 {
        let end = self.duration();
        if !dt.is_finite() || !time.is_finite() || end <= 0. {
            return time;
        }
        match self.behavior.trigger {
            ObjectTrigger::Manual => time,
            ObjectTrigger::Loop => (time + dt).rem_euclid(end),
            ObjectTrigger::Proximity(_) if near => (time + dt).min(end),
            ObjectTrigger::Proximity(_) => (time - dt).max(0.),
        }
    }

    /// Whether a visitor at `point` triggers an object whose base centre is
    /// at `center`.
    pub fn is_near(&self, center: Vec3, point: Vec3) -> bool {
        let d = point - center;
        matches!(self.behavior.trigger, ObjectTrigger::Proximity(r)
            if d.x * d.x + d.z * d.z <= r * r && d.y.abs() <= TRIGGER_HEIGHT)
    }
}

/// A placed object. `pose` holds one transform per joint in the object's frame.
#[derive(Clone, Debug)]
pub struct ObjectInstance {
    pub model: ObjectModel,
    pub pose: Arc<[Transform]>,
    /// Clock of the behaviour, in seconds.
    pub time: f32,
}

/// Places an object at rest. Its origin goes to the entity's [`Transform`].
pub fn spawn_object(
    world: &mut World,
    model: &ObjectModel,
    transform: Transform,
) -> Result<Entity, ObjectError> {
    let entity = world.try_spawn(transform).map_err(ObjectError::World)?;
    let instance = ObjectInstance {
        pose: Arc::clone(model.rest()),
        model: model.clone(),
        time: 0.,
    };
    world.insert(entity, instance).map_err(ObjectError::World)?;
    Ok(entity)
}

fn placed(world: &World, entity: Entity) -> Option<Transform> {
    world
        .get::<GlobalTransform>(entity)
        .map(|g| g.0)
        .or_else(|| world.get::<Transform>(entity).copied())
}

/// Advances every object by `dt` seconds. `visitors` are the world positions
/// that proximity triggers react to: players, characters. An object that fails
/// keeps its pose; the first error is returned after all are processed.
pub fn animate_objects(world: &mut World, dt: f32, visitors: &[Vec3]) -> Result<(), ObjectError> {
    let entities: Vec<Entity> = world.iter::<ObjectInstance>().map(|(e, _)| e).collect();
    let mut first_error = None;
    for entity in entities {
        let Some(transform) = placed(world, entity) else {
            continue;
        };
        let Some(object) = world.get_mut::<ObjectInstance>(entity) else {
            continue;
        };
        let Some(clip) = object.model.behavior.clip else {
            continue;
        };
        let near = visitors
            .iter()
            .any(|&v| object.model.is_near(transform.translation, v));
        let time = object.model.advance(object.time, dt, near);
        match object.model.pose(clip, time, false) {
            Ok(pose) => {
                object.time = time;
                object.pose = pose;
            }
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Every visible object's surfaces, ordered by entity.
pub fn object_draws(world: &World) -> Result<Vec<ImportedDraw>, ObjectError> {
    let mut objects: Vec<(Entity, &ObjectInstance)> = world.iter::<ObjectInstance>().collect();
    objects.sort_unstable_by_key(|(e, _)| *e);
    let mut draws = Vec::new();
    for (entity, object) in objects {
        if world.get::<Visibility>(entity).is_some_and(|v| !v.0) {
            continue;
        }
        let Some(transform) = placed(world, entity) else {
            continue;
        };
        draws.extend(object.model.draws(&object.pose, transform.to_mat4()));
        if draws.len() > MAX_IMPORTED_DRAWS {
            return Err(ObjectError::Capacity);
        }
    }
    Ok(draws)
}
