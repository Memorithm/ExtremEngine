//! Editable voxel terrain for ExtremEngine.
//!
//! The crate is organised in layers that can be used independently:
//!
//! - [`VoxelBuffer`]: a dense box of voxels with two channels, a material type (`u16`)
//!   and a signed distance (`f32`, negative inside matter). Uniform channels are kept
//!   compressed as a single value.
//! - [`VoxelMap`]: an unbounded grid of equally sized blocks addressed in voxel
//!   coordinates, with dirty tracking for remeshing.
//! - [`generator`]: deterministic procedural sources (flat ground, noise heightmaps,
//!   3D noise with caves, spheres, arbitrary distance functions).
//! - [`blocky`] and [`smooth`]: meshers producing triangle lists for cube-based worlds
//!   (face culling, transparency classes, baked ambient occlusion) and for smooth
//!   distance-field worlds (dual contouring of sign changes with gradient normals).
//! - [`edit`] and [`raycast`]: runtime modification (spheres, boxes, painting) and
//!   picking against either representation.
//! - [`stream`]: versioned, run-length encoded block persistence that fails closed on
//!   malformed input.
//! - [`VoxelTerrain`]: viewer-driven loading, unloading, saving and remeshing with a
//!   bounded amount of work per update, plus triangle and solidity queries that other
//!   systems (navigation, collision) can consume without knowing about voxels.
//!
//! Coordinates are integer voxel positions; the terrain maps them to world units with
//! a uniform voxel size. All code is safe Rust and deterministic for a given seed.

pub mod blocky;
pub mod buffer;
pub mod edit;
pub mod generator;
pub mod instancer;
pub mod lod;
pub mod map;
pub mod mesh;
pub mod noise;
pub mod parallel;
pub mod raycast;
pub mod seam;
pub mod smooth;
pub mod stream;
pub mod terrain;

pub use blocky::{BlockyLibrary, BlockyModel};
pub use buffer::{Channel, VoxelBuffer};
pub use edit::{EditMode, EditRecord, EditReport, VoxelTool, VoxelValue};
pub use generator::VoxelGenerator;
pub use instancer::{Instance, InstanceRule};
pub use lod::{LodSettings, LodUpdate, VoxelLodTerrain};
pub use map::VoxelMap;
pub use mesh::{MeshSurface, TriangleSoup, VoxelMesh};
pub use raycast::RayHit;
pub use stream::{FileStream, MemoryStream, VoxelStream};
pub use terrain::{MesherKind, TerrainSettings, TerrainUpdate, VoxelTerrain};

use std::fmt;

/// Integer voxel position in world voxel space.
pub type VoxelPos = [i32; 3];

/// Integer block position: a voxel position divided by the block size.
pub type BlockPos = [i32; 3];

/// Material type reserved for empty space.
pub const AIR: u16 = 0;

/// Distance stored in voxels that were never written. Positive means outside matter.
pub const DEFAULT_SDF: f32 = 1.0;

/// Generators clamp distances to this many voxels. Larger magnitudes carry no useful
/// information for meshing or editing and would only hurt compression.
pub const SDF_CLAMP: f32 = 4.0;

/// Errors reported by voxel storage, generation and persistence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoxelError {
    /// A buffer dimension was zero or the volume exceeded [`buffer::MAX_VOLUME`].
    InvalidSize([u32; 3]),
    /// Block sizes must be powers of two between 4 and 64 voxels.
    InvalidBlockSize(u32),
    /// A position fell outside the addressed buffer.
    OutOfBounds,
    /// The block containing a position is not loaded.
    BlockNotLoaded(BlockPos),
    /// Two buffers that must match in size did not.
    SizeMismatch,
    /// A distance value was NaN or infinite.
    NonFinite,
    /// Serialized data was malformed; the message names the failed check.
    Corrupt(&'static str),
    /// A storage backend failed.
    Stream(String),
    /// A settings value was rejected; the message names it.
    InvalidSettings(&'static str),
}

impl fmt::Display for VoxelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSize(size) => write!(f, "invalid voxel buffer size {size:?}"),
            Self::InvalidBlockSize(size) => write!(f, "invalid voxel block size {size}"),
            Self::OutOfBounds => f.write_str("voxel position out of bounds"),
            Self::BlockNotLoaded(pos) => write!(f, "voxel block {pos:?} is not loaded"),
            Self::SizeMismatch => f.write_str("voxel buffer sizes do not match"),
            Self::NonFinite => f.write_str("non-finite voxel distance"),
            Self::Corrupt(what) => write!(f, "corrupt voxel data: {what}"),
            Self::Stream(message) => write!(f, "voxel stream failed: {message}"),
            Self::InvalidSettings(what) => write!(f, "invalid voxel settings: {what}"),
        }
    }
}

impl std::error::Error for VoxelError {}

/// Floor division for block addressing of negative coordinates.
pub(crate) fn div_floor(value: i32, divisor: i32) -> i32 {
    value.div_euclid(divisor)
}
