//! Native bounded CPU baker for seamless procedural materials.
//!
//! Nodes are evaluated in declaration order. Cables may reference earlier nodes
//! only; the rule makes evaluation predictable and rejects every cycle without
//! recursive traversal. Colors are linear in the graph and encoded as sRGB in
//! the albedo map. Scalar and normal maps are data, not color.

use serde::{Deserialize, Serialize};

pub(super) const MAX_NODES: usize = 64;
pub(super) const MAX_EDGE: usize = 256;
const MAX_CELLS: u8 = 64;

pub(super) type NodeId = usize;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Node {
    Scalar(f32),
    Color([f32; 3]),
    Checker {
        cells: [u8; 2],
    },
    Noise {
        seed: u32,
        cells: [u8; 2],
    },
    Mix {
        a: NodeId,
        b: NodeId,
        factor: NodeId,
    },
    Ramp {
        source: NodeId,
        low: [f32; 3],
        high: [f32; 3],
    },
    Normal {
        height: NodeId,
        strength: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Outputs {
    pub albedo: NodeId,
    pub roughness: NodeId,
    pub metallic: NodeId,
    pub height: NodeId,
    pub normal: NodeId,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Graph {
    pub nodes: Vec<Node>,
    pub outputs: Outputs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channel {
    Albedo,
    Roughness,
    Metallic,
    Height,
    Normal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Material {
    pub size: [usize; 2],
    /// Row-major RGBA8 without padding. Alpha is 255 in every map.
    pub albedo: Vec<[u8; 4]>,
    pub roughness: Vec<[u8; 4]>,
    pub metallic: Vec<[u8; 4]>,
    pub height: Vec<[u8; 4]>,
    pub normal: Vec<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    NodeCount,
    Resolution,
    Parameter { at: NodeId },
    Cable { at: NodeId, from: NodeId },
    Type { at: NodeId, from: NodeId },
    Output { channel: Channel, from: NodeId },
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::NodeCount => write!(out, "expected 1–{MAX_NODES} material nodes"),
            Self::Resolution => write!(out, "expected 1–{MAX_EDGE} pixels per axis"),
            Self::Parameter { at } => write!(out, "invalid parameter on material node {at}"),
            Self::Cable { at, from } => write!(out, "material node {at} cannot read node {from}"),
            Self::Type { at, from } => {
                write!(out, "material node {at} rejects type of node {from}")
            }
            Self::Output { channel, from } => {
                write!(out, "invalid {channel:?} output source {from}")
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    Scalar,
    Color,
    Normal,
}

type Pixel = [f32; 3];

fn unit(value: f32) -> bool {
    (0. ..=1.).contains(&value)
}

fn color(value: Pixel) -> bool {
    value.into_iter().all(unit)
}

impl Graph {
    pub fn validate(&self) -> Result<(), Error> {
        self.types().map(|_| ())
    }

    fn types(&self) -> Result<Vec<Signal>, Error> {
        if self.nodes.is_empty() || self.nodes.len() > MAX_NODES {
            return Err(Error::NodeCount);
        }
        let mut types = Vec::with_capacity(self.nodes.len());
        for (at, node) in self.nodes.iter().enumerate() {
            let input = |from| types.get(from).copied().ok_or(Error::Cable { at, from });
            let require = |from, expected| {
                if input(from)? == expected {
                    Ok(())
                } else {
                    Err(Error::Type { at, from })
                }
            };
            let signal = match *node {
                Node::Scalar(value) if unit(value) => Signal::Scalar,
                Node::Color(rgb) if color(rgb) => Signal::Color,
                Node::Checker { cells } | Node::Noise { cells, .. }
                    if cells.into_iter().all(|n| (1..=MAX_CELLS).contains(&n)) =>
                {
                    Signal::Scalar
                }
                Node::Mix { a, b, factor } => {
                    let signal = input(a)?;
                    if signal == Signal::Normal {
                        return Err(Error::Type { at, from: a });
                    }
                    require(b, signal)?;
                    require(factor, Signal::Scalar)?;
                    signal
                }
                Node::Ramp { source, low, high } if color(low) && color(high) => {
                    require(source, Signal::Scalar)?;
                    Signal::Color
                }
                Node::Normal { height, strength } if (0. ..=8.).contains(&strength) => {
                    require(height, Signal::Scalar)?;
                    Signal::Normal
                }
                _ => return Err(Error::Parameter { at }),
            };
            types.push(signal);
        }

        for (channel, from, expected) in [
            (Channel::Albedo, self.outputs.albedo, Signal::Color),
            (Channel::Roughness, self.outputs.roughness, Signal::Scalar),
            (Channel::Metallic, self.outputs.metallic, Signal::Scalar),
            (Channel::Height, self.outputs.height, Signal::Scalar),
            (Channel::Normal, self.outputs.normal, Signal::Normal),
        ] {
            if types.get(from) != Some(&expected) {
                return Err(Error::Output { channel, from });
            }
        }
        Ok(types)
    }

    pub fn bake(&self, size: [usize; 2]) -> Result<Material, Error> {
        if !size.into_iter().all(|n| (1..=MAX_EDGE).contains(&n)) {
            return Err(Error::Resolution);
        }
        self.validate()?;
        let [w, h] = size;
        // The fixed limits bound the temporary working set to 48 MiB of
        // samples and 1.25 MiB of returned maps. Inputs are never copied.
        let mut values: Vec<Vec<Pixel>> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let mut field = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let pixel = match *node {
                        Node::Scalar(value) => [value; 3],
                        Node::Color(rgb) => rgb,
                        Node::Checker { cells } => [checker(x, y, size, cells); 3],
                        Node::Noise { seed, cells } => [noise(x, y, size, cells, seed); 3],
                        Node::Mix { a, b, factor } => {
                            blend(values[a][i], values[b][i], values[factor][i][0])
                        }
                        Node::Ramp { source, low, high } => blend(low, high, values[source][i][0]),
                        Node::Normal { height, strength } => {
                            normal(&values[height], x, y, size, strength)
                        }
                    };
                    field.push(pixel);
                }
            }
            values.push(field);
        }

        let map = |from, encode: fn(f32) -> u8| {
            let field: &Vec<Pixel> = &values[from];
            field
                .iter()
                .map(|&[r, g, b]| [encode(r), encode(g), encode(b), 255])
                .collect()
        };
        Ok(Material {
            size,
            albedo: map(self.outputs.albedo, linear_to_srgb),
            roughness: map(self.outputs.roughness, byte),
            metallic: map(self.outputs.metallic, byte),
            height: map(self.outputs.height, byte),
            normal: map(self.outputs.normal, normal_byte),
        })
    }
}

fn blend(a: Pixel, b: Pixel, factor: f32) -> Pixel {
    std::array::from_fn(|i| lerp(a[i], b[i], factor))
}

fn lerp(a: f32, b: f32, factor: f32) -> f32 {
    a * (1. - factor) + b * factor
}

fn pixel_cell(pixel: usize, size: usize, cells: u8) -> (usize, f32) {
    // Use integer coordinates until the local interpolation. Pixel centers
    // are half a texel from the tile boundary and samples repeat exactly.
    let numerator = (2 * (pixel % size) + 1) * usize::from(cells);
    let denominator = 2 * size;
    (
        numerator / denominator,
        (numerator % denominator) as f32 / denominator as f32,
    )
}

fn checker(x: usize, y: usize, [w, h]: [usize; 2], [cx, cy]: [u8; 2]) -> f32 {
    ((pixel_cell(x, w, cx).0 + pixel_cell(y, h, cy).0) % 2) as f32
}

fn hash(seed: u32, x: usize, y: usize) -> f32 {
    let mut value =
        seed ^ (x as u32).wrapping_mul(0xda94_2043) ^ (y as u32).wrapping_mul(0xb9a7_4d2d);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    (value >> 8) as f32 / 16_777_215.
}

fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn noise(x: usize, y: usize, [w, h]: [usize; 2], [cx, cy]: [u8; 2], seed: u32) -> f32 {
    let (a, tx) = pixel_cell(x, w, cx);
    let (b, ty) = pixel_cell(y, h, cy);
    let nx = (a + 1) % usize::from(cx);
    let ny = (b + 1) % usize::from(cy);
    let x = smooth(tx);
    lerp(
        lerp(hash(seed, a, b), hash(seed, nx, b), x),
        lerp(hash(seed, a, ny), hash(seed, nx, ny), x),
        smooth(ty),
    )
}

fn normal(field: &[Pixel], x: usize, y: usize, [w, h]: [usize; 2], strength: f32) -> Pixel {
    let dx = (field[y * w + (x + 1) % w][0] - field[y * w + (x + w - 1) % w][0]) * w as f32 * 0.5;
    let dy =
        (field[((y + 1) % h) * w + x][0] - field[((y + h - 1) % h) * w + x][0]) * h as f32 * 0.5;
    let nx = -dx * strength;
    let ny = -dy * strength;
    let inv = (1. + nx * nx + ny * ny).sqrt().recip();
    [nx * inv, ny * inv, inv]
}

fn byte(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

fn normal_byte(value: f32) -> u8 {
    byte(value * 0.5 + 0.5)
}

fn linear_to_srgb(value: f32) -> u8 {
    byte(if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixed(seed: u32) -> Graph {
        Graph {
            nodes: vec![
                Node::Noise {
                    seed,
                    cells: [4, 6],
                },
                Node::Checker { cells: [4, 4] },
                Node::Scalar(0.25),
                Node::Mix {
                    a: 0,
                    b: 1,
                    factor: 2,
                },
                Node::Ramp {
                    source: 3,
                    low: [0.07, 0.02, 0.01],
                    high: [0.66, 0.42, 0.24],
                },
                Node::Scalar(0.),
                Node::Normal {
                    height: 3,
                    strength: 0.35,
                },
            ],
            outputs: Outputs {
                albedo: 4,
                roughness: 3,
                metallic: 5,
                height: 3,
                normal: 6,
            },
        }
    }

    #[test]
    fn seeded_graph_bakes_all_channels_and_is_stable() {
        let g = mixed(73);
        g.validate().unwrap();
        let image = g.bake([64, 32]).unwrap();
        assert_eq!(image, g.bake([64, 32]).unwrap());
        assert_ne!(image, mixed(74).bake([64, 32]).unwrap());
        assert_eq!(image.albedo.len(), 2048);
        assert_eq!(image.roughness, image.height);
        assert!(image.metallic.iter().all(|p| *p == [0, 0, 0, 255]));
        assert!(image.normal.iter().any(|p| *p != [128, 128, 255, 255]));
        assert!(image.height.iter().any(|p| *p != image.height[0]));
        assert!(image.albedo.iter().any(|p| p[0] > p[1] && p[1] > p[2]));
        assert!(image.albedo.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn exact_color_scalar_and_flat_normal() {
        let graph = Graph {
            nodes: vec![
                Node::Color([0., 0.5, 1.]),
                Node::Scalar(0.5),
                Node::Normal {
                    height: 1,
                    strength: 8.,
                },
            ],
            outputs: Outputs {
                albedo: 0,
                roughness: 1,
                metallic: 1,
                height: 1,
                normal: 2,
            },
        };
        for size in [[1, 1], [1, 17], [9, 1], [256, 256]] {
            let result = graph.bake(size).unwrap();
            assert!(result.albedo.iter().all(|p| *p == [0, 188, 255, 255]));
            assert!(result.height.iter().all(|p| *p == [128, 128, 128, 255]));
            assert!(result.normal.iter().all(|p| *p == [128, 128, 255, 255]));
        }
    }

    #[test]
    fn noise_and_checker_repeat_and_normal_uses_opposite_edge() {
        let [w, h] = [31, 22];
        for y in 0..h {
            for x in 0..w {
                let v = noise(x, y, [w, h], [4, 9], 763);
                assert_eq!(v, noise(x + w, y + 3 * h, [w, h], [4, 9], 763));
                assert_eq!(
                    checker(x, y, [w, h], [4, 6]),
                    checker(x + 2 * w, y + h, [w, h], [4, 6])
                );
            }
        }
        for y in 0..h {
            // Half-texel neighbors straddle the corresponding wrapped
            // lattice vertex. The wrapped cubic interpolation is continuous.
            let a = noise(0, y, [w, h], [4, 9], 763);
            let b = noise(w - 1, y, [w, h], [4, 9], 763);
            assert!((a - b).abs() <= 0.025);
        }
        let field = [[0.; 3], [0.25; 3], [0.75; 3]];
        let edge = normal(&field, 0, 0, [3, 1], 1.);
        assert!(edge[0] > 0. && edge[1] == 0.);
        assert!((edge.into_iter().map(|n| n * n).sum::<f32>() - 1.).abs() < 1e-6);
    }

    #[test]
    fn invalid_graphs_cannot_allocate_or_read_an_unvalidated_cable() {
        let mut graph = mixed(1);
        assert_eq!(graph.bake([0, 64]), Err(Error::Resolution));
        assert_eq!(graph.bake([64, 257]), Err(Error::Resolution));
        graph.nodes[0] = Node::Mix {
            a: 1,
            b: 0,
            factor: 0,
        };
        assert_eq!(graph.validate(), Err(Error::Cable { at: 0, from: 1 }));
        graph.nodes[0] = Node::Mix {
            a: 0,
            b: 0,
            factor: 0,
        };
        assert_eq!(graph.validate(), Err(Error::Cable { at: 0, from: 0 }));
        graph.nodes[0] = Node::Scalar(f32::NAN);
        assert_eq!(graph.validate(), Err(Error::Parameter { at: 0 }));
        graph.nodes[0] = Node::Checker { cells: [0, 3] };
        assert_eq!(graph.validate(), Err(Error::Parameter { at: 0 }));
        graph.nodes[0] = Node::Color([0.3; 3]);
        assert_eq!(graph.validate(), Err(Error::Type { at: 3, from: 1 }));
        graph = mixed(1);
        graph.outputs.normal = 4;
        assert_eq!(
            graph.validate(),
            Err(Error::Output {
                channel: Channel::Normal,
                from: 4
            })
        );
        graph.nodes.resize(MAX_NODES + 1, Node::Scalar(1.));
        assert_eq!(graph.validate(), Err(Error::NodeCount));
    }
}
