//! Deterministic CPU path tracer that renders ground-truth reference images of
//! ExtremEngine test scenes, plus the perceptual metrics used to measure how far
//! the real-time renderer is from that reference.
//!
//! The crate has no GPU dependency. Scenes are described once ([`Scene`]) and
//! consumed by both the path tracer ([`render`]) and, through the plain mesh
//! data they expose, by the real-time renderer in `extrem_gpu`.
//!
//! Determinism contract: for a given scene, [`RenderSettings`] and build, the
//! output image is bit-identical whatever the number of worker threads. Every
//! random number is derived from the pixel, the sample index and the seed,
//! never from scheduling order.
//!
//! Material contract: the metallic-roughness model of the glTF 2.0 core
//! specification (Lambert diffuse, GGX distribution, height-correlated Smith
//! visibility, Schlick Fresnel with F0 = 0.04 for dielectrics), so that
//! real-time physically based shading can be checked against it.
//!
//! Lighting contract, shared with the real-time physically based path: a sun
//! of `intensity` I and colour C delivers irradiance `I · C` on a surface
//! facing it, so a white Lambert surface reflects radiance `I · C / π`; a
//! uniform sky of radiance `S` makes an unoccluded white Lambert surface
//! reflect radiance `S`. The real-time `ambient` term is therefore the
//! unoccluded approximation of the sky.

mod bvh;
mod geometry;
mod image;
mod metric;
mod sampling;
mod scene;
pub mod scenes;
mod trace;

pub use bvh::{Bvh, Hit, Ray};
pub use geometry::{Material, Object, Shape};
pub use image::{DisplayImage, ImageError, LinearImage};
pub use metric::{Comparison, compare, delta_e_map};
pub use scene::{Camera, Scene, SceneError, Sky, Sun};
pub use trace::{ConvergedImage, RenderSettings, render, render_converged};
