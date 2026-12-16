//! Test scenes shared by the path tracer and the real-time comparison.
//!
//! Materials are plain metallic-roughness values, without textures, so that
//! real-time physically based shading can be checked against them directly.
use crate::geometry::{Material, Object, Shape};
use crate::scene::{Camera, Scene, Sky, Sun};
use std::sync::Arc;

/// Names accepted by [`by_name`], in catalogue order.
pub const NAMES: [&str; 2] = ["terrasse", "alcove"];

pub fn catalogue() -> Vec<Scene> {
    vec![terrasse(), alcove()]
}

pub fn by_name(name: &str) -> Option<Scene> {
    match name {
        "terrasse" => Some(terrasse()),
        "alcove" => Some(alcove()),
        _ => None,
    }
}

fn sphere() -> Arc<Shape> {
    Arc::new(Shape::sphere(0.6, 48, 24))
}

/// Outdoor daylight: ground, three spheres (rough white, gold, glossy red
/// plastic) and a blue column. Measures contact shadows, sky occlusion and
/// specular reflections of the environment.
pub fn terrasse() -> Scene {
    let ball = sphere();
    Scene {
        name: "terrasse".into(),
        camera: Camera {
            position: [0.0, 1.7, 4.8],
            target: [0.0, 0.55, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 45f32.to_radians(),
        },
        sun: Sun {
            direction_to_light: [-0.5, 0.8, 0.45],
            color: [1.0, 0.95, 0.88],
            intensity: 3.0,
        },
        sky: Sky { radiance: [0.3; 3] },
        objects: vec![
            Object::new(
                Arc::new(Shape::cuboid([14.0, 0.2, 14.0])),
                [0.0, -0.1, 0.0],
                Material::dielectric([0.45, 0.43, 0.40], 0.9),
            ),
            Object::new(
                Arc::clone(&ball),
                [-1.45, 0.6, 0.2],
                Material::dielectric([0.8, 0.8, 0.8], 0.85),
            ),
            Object::new(
                Arc::clone(&ball),
                [0.0, 0.6, -0.35],
                Material::metal([1.0, 0.78, 0.34], 0.3),
            ),
            Object::new(
                ball,
                [1.45, 0.6, 0.2],
                Material::dielectric([0.7, 0.07, 0.05], 0.2),
            ),
            Object::new(
                Arc::new(Shape::cuboid([0.7, 1.6, 0.7])),
                [-0.55, 0.8, -1.9],
                Material::dielectric([0.1, 0.22, 0.55], 0.5),
            ),
        ],
    }
}

/// Three-walled alcove open to the sky: coloured side walls, a white block
/// and a rough steel sphere. Measures indirect light, colour bleeding and
/// occlusion that a constant ambient term cannot reproduce.
pub fn alcove() -> Scene {
    let wall = |size: [f32; 3], at: [f32; 3], color: [f32; 3]| {
        Object::new(
            Arc::new(Shape::cuboid(size)),
            at,
            Material::dielectric(color, 0.95),
        )
    };
    Scene {
        name: "alcove".into(),
        camera: Camera {
            position: [0.3, 1.5, 4.6],
            target: [0.0, 0.9, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 50f32.to_radians(),
        },
        sun: Sun {
            direction_to_light: [0.55, 0.75, 0.35],
            color: [1.0, 0.96, 0.9],
            intensity: 2.9,
        },
        sky: Sky {
            radiance: [0.25; 3],
        },
        objects: vec![
            wall([10.0, 0.2, 10.0], [0.0, -0.1, 0.0], [0.6, 0.58, 0.55]),
            wall([4.2, 2.6, 0.2], [0.0, 1.3, -1.6], [0.75, 0.74, 0.72]),
            wall([0.2, 2.6, 3.2], [-2.0, 1.3, 0.0], [0.65, 0.12, 0.08]),
            wall([0.2, 2.6, 3.2], [2.0, 1.3, 0.0], [0.12, 0.45, 0.15]),
            Object::new(
                Arc::new(Shape::cuboid([0.8, 1.2, 0.8])),
                [-0.7, 0.6, -0.5],
                Material::dielectric([0.8, 0.8, 0.78], 0.7),
            ),
            Object::new(
                Arc::new(Shape::sphere(0.5, 48, 24)),
                [0.75, 0.5, 0.3],
                Material::metal([0.75, 0.75, 0.77], 0.35),
            ),
        ],
    }
}
