use super::puzzle::{Cell, Puzzle};
use extrem_ecs::World;
use extrem_engine::{
    Camera, DirectionalLight, Entity, MeshData, MeshInstance, Projection, Visibility,
};
use extrem_math::{Quat, Transform, Vec3};
use std::error::Error;
use std::sync::Arc;

const INK: u32 = 0x0c142a;
const CYAN: u32 = 0x25f4ff;
const MINT: u32 = 0x54ff9d;
const AMBER: u32 = 0xff9023;
const ICE: u32 = 0xe9f8ff;
const CORAL: u32 = 0xff4567;

fn tint(rgb: u32) -> [f32; 4] {
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b, 255].map(|v| f32::from(v) / 255.0)
}

fn center((x, z): Cell) -> Vec3 {
    Vec3::new(f32::from(x) - 4.0, 0.0, f32::from(z) - 3.0)
}

struct Builder<'a> {
    world: &'a mut World,
    cube: Arc<MeshData>,
}

impl Builder<'_> {
    fn block(&mut self, pos: [f32; 3], size: [f32; 3], color: u32) -> Entity {
        let entity = self.world.spawn(Transform {
            translation: Vec3::new(pos[0], pos[1], pos[2]),
            scale: Vec3::new(size[0], size[1], size[2]),
            ..Transform::IDENTITY
        });
        self.world
            .insert(
                entity,
                MeshInstance {
                    geometry: Arc::clone(&self.cube),
                    color: tint(color),
                    shininess: 0.0,
                },
            )
            .expect("fresh entity");
        entity
    }

    fn deck(&mut self) {
        self.block([0.0, -0.75, 0.0], [9.3, 0.95, 7.3], INK);
        self.block([0.0, -0.36, 0.0], [9.46, 0.07, 7.46], CYAN);
        self.block([0.0, -0.22, 0.0], [9.5, 0.22, 7.5], 0x283450);
        for x in -4..=4 {
            for z in -3..=3 {
                let tone = if (x + z) % 2 == 0 { 0x576a89 } else { 0x506382 };
                self.block([x as f32, -0.07, z as f32], [0.96, 0.14, 0.96], tone);
            }
            let x = x as f32;
            self.block([x, -0.81, 3.66], [0.92, 0.63, 0.1], 0x273650);
            for offset in [-0.25, 0.0, 0.25] {
                self.block([x + offset, -0.8, 3.72], [0.11, 0.32, 0.04], INK);
            }
        }
        for side in [-1.0, 1.0] {
            for end in [-1.0, 1.0] {
                let (x, z) = (4.59 * side, 3.54 * end);
                self.block([x, -0.48, z], [0.37, 1.18, 0.48], 0x303856);
                self.block([x, 0.13, z], [0.35, 0.08, 0.42], CORAL);
            }
            for i in -3..=3 {
                let z = i as f32;
                self.block([side * 4.65, -0.76, z], [0.17, 0.58, 0.86], 0x29354f);
                self.block([side * 4.73, -0.76, z], [0.05, 0.09, 0.43], CYAN);
            }
        }
    }

    fn skyline(&mut self) {
        // Recessed towers around the floating freight deck.
        for i in -9..=9 {
            for j in -9..=6 {
                if (-5..=5).contains(&i) && (-4..=5).contains(&j) {
                    continue;
                }
                let seed = (i * 73 + j * 41 + i * j * 29 + 5000) as usize;
                let x = i as f32 * 1.17;
                let z = j as f32 * 1.18;
                let roof = -1.65 - (seed % 11) as f32 * 0.36;
                let color = [0x1f2851, 0x16254a, 0x242c55, 0x172044][seed % 4];
                self.block([x, roof - 4.0, z], [0.99, 8.0, 1.0], color);
                self.block([x, roof, z], [0.78, 0.14, 0.8], 0x101b36);
                let neon = [0x187eb5, 0x825297, 0x32457a][seed % 3];
                for h in [0.28, 0.49, 0.7] {
                    self.block([x, roof - h, z + 0.51], [0.66, 0.065, 0.03], neon);
                }
                if seed % 4 == 1 {
                    self.block([x, roof + 0.42, z], [0.045, 0.83, 0.045], 0x566589);
                    self.block([x, roof + 0.85, z], [0.09; 3], CORAL);
                }
            }
        }
    }

    fn robot(&mut self) -> Vec<Entity> {
        let mut parts = vec![
            self.block([0.0, 0.04, 0.0], [0.72, 0.04, 0.61], INK),
            self.block([0.0, 0.41, 0.0], [0.52, 0.46, 0.42], ICE),
            self.block([0.0, 0.42, 0.23], [0.29, 0.15, 0.05], CORAL),
            self.block([0.0, 0.83, 0.0], [0.76, 0.48, 0.6], ICE),
            self.block([0.0, 0.83, 0.25], [0.64, 0.32, 0.15], INK),
            self.block([0.21, 1.17, -0.11], [0.045, 0.25, 0.045], INK),
            self.block([0.21, 1.32, -0.11], [0.12; 3], CORAL),
            self.block([-0.09, 1.08, 0.0], [0.15, 0.03, 0.52], CORAL),
        ];
        for sign in [-1.0, 1.0] {
            parts.push(self.block([sign * 0.15, 0.84, 0.33], [0.09, 0.16, 0.04], CYAN));
            parts.push(self.block([sign * 0.35, 0.45, 0.0], [0.15, 0.33, 0.35], CORAL));
            parts.push(self.block([sign * 0.19, 0.15, 0.0], [0.23, 0.21, 0.45], 0x1c2442));
        }
        parts
    }

    fn battery(&mut self) -> Vec<Entity> {
        let mut parts = vec![
            self.block([0.0, 0.04, 0.0], [0.88, 0.045, 0.88], INK),
            self.block([0.0, 0.4, 0.0], [0.74, 0.68, 0.74], AMBER),
            self.block([0.0, 0.74, 0.0], [0.39, 0.03, 0.37], INK),
            self.block([0.0, 0.77, 0.0], [0.22, 0.04, 0.19], 0xffef99),
        ];
        for sign in [-1.0, 1.0] {
            parts.push(self.block([sign * 0.26, 0.4, 0.0], [0.085, 0.73, 0.78], 0x914328));
            parts.push(self.block([0.0, 0.41, sign * 0.38], [0.32, 0.11, 0.04], 0xffef99));
        }
        parts
    }
}

struct Group(Vec<(Entity, Vec3)>);

impl Group {
    fn new(world: &World, parts: Vec<Entity>) -> Self {
        Self(
            parts
                .into_iter()
                .map(|id| (id, world.get::<Transform>(id).unwrap().translation))
                .collect(),
        )
    }

    fn place(&self, world: &mut World, position: Vec3) {
        for &(id, offset) in &self.0 {
            world.get_mut::<Transform>(id).unwrap().translation = position + offset;
        }
    }
}

pub struct View {
    camera: Entity,
    actors: [Group; 3],
    pads: [Group; 2],
    walls: Vec<(Cell, [Entity; 3])>,
    lights: [Entity; 3],
    positions: [Vec3; 3],
}

impl View {
    pub fn new(world: &mut World) -> Result<Self, Box<dyn Error>> {
        let rotation = Quat::from_euler(-0.88, 0.37, 0.0);
        let camera = world.try_spawn(Transform {
            rotation,
            translation: rotation.rotate_vec3(Vec3::Z * 22.0),
            scale: Vec3::ONE,
        })?;
        world.insert(camera, Camera::default())?;
        world.try_spawn(DirectionalLight {
            direction_to_light: Vec3::new(-0.45, 0.85, 0.4),
            intensity: 0.86,
            ambient: 0.35,
            ..DirectionalLight::default()
        })?;
        let mut b = Builder {
            world,
            cube: MeshData::unit_cube()?,
        };
        b.skyline();
        b.deck();
        let mut walls = Vec::new();
        for x in 0..9 {
            for z in 0..7 {
                let v = center((x, z));
                let parts = [
                    b.block([v.x, 0.31, v.z], [0.94, 0.62, 0.94], 0x232e51),
                    b.block([v.x, 0.64, v.z], [0.86, 0.09, 0.86], 0x374366),
                    b.block([v.x, 0.7, v.z], [0.57, 0.04, 0.08], 0x8097be),
                ];
                walls.push(((x, z), parts));
            }
        }
        let lights = [-0.65, 0.0, 0.65].map(|x| b.block([x, 0.0, 3.66], [0.5, 0.1, 0.1], INK));
        let actors = [b.robot(), b.battery(), b.battery()].map(|parts| Group::new(b.world, parts));
        let pads = [0, 1].map(|_| {
            let parts = vec![
                b.block([0.0, 0.012, 0.0], [0.95, 0.02, 0.95], CYAN),
                b.block([0.0, 0.028, 0.0], [0.71, 0.015, 0.71], 0x133858),
                b.block([0.0, 0.04, 0.0], [0.42, 0.015, 0.12], CYAN),
                b.block([0.0, 0.04, 0.0], [0.12, 0.015, 0.42], CYAN),
            ];
            Group::new(b.world, parts)
        });
        Ok(Self {
            camera,
            actors,
            pads,
            walls,
            lights,
            positions: [Vec3::ZERO; 3],
        })
    }

    pub fn refresh(&self, world: &mut World, game: &Puzzle) {
        for &(cell, parts) in &self.walls {
            for id in parts {
                world
                    .insert(id, Visibility(game.level().blocked(cell)))
                    .unwrap();
            }
        }
        for (i, pad) in self.pads.iter().enumerate() {
            let cell = game.level().pads[i];
            pad.place(world, center(cell));
            let on = game.positions[1..].contains(&cell);
            let id = pad.0[0].0;
            world.get_mut::<MeshInstance>(id).unwrap().color = tint(if on { MINT } else { CYAN });
        }
        for i in 1..3 {
            let on = game.level().pads.contains(&game.positions[i]);
            let id = self.actors[i].0[1].0;
            world.get_mut::<MeshInstance>(id).unwrap().color = tint(if on { MINT } else { AMBER });
        }
        for (i, id) in self.lights.iter().enumerate() {
            let lit = i < game.stage || (game.won() && i == game.stage);
            let color = if lit {
                MINT
            } else if i == game.stage {
                CYAN
            } else {
                INK
            };
            world.get_mut::<MeshInstance>(*id).unwrap().color = tint(color);
        }
    }

    pub fn animate(&mut self, world: &mut World, game: &Puzzle, aspect: f32, delta: f32) {
        let height = 9.0_f32.max(12.5 / aspect);
        world.get_mut::<Camera>(self.camera).unwrap().projection = Projection::Orthographic {
            width: height * aspect,
            height,
            near: 0.1,
            far: 64.0,
        };
        for (i, actor) in self.actors.iter().enumerate() {
            let target = center(game.positions[i]);
            let mut p = self.positions[i].lerp(target, 1.0 - (-22.0 * delta).exp());
            if delta == 0.0 || (target - p).length_squared() < 0.0001 {
                p = target;
            }
            self.positions[i] = p;
            actor.place(world, p);
        }
    }
}
