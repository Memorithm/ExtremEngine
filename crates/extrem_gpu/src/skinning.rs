//! Skeletal skinning on the GPU: linear blend and dual quaternion.
//!
//! [`GpuSkin`] owns a mesh's rest vertices (position, normal, four joint
//! indices and weights), a joint palette and an output buffer usable both as
//! storage and as a vertex buffer. Each frame the caller uploads a palette,
//! either skinning matrices (`model × inverse bind`, column-major) or unit
//! dual quaternions (`[real.xyzw, dual.xyzw]`), then encodes the pass. The
//! output holds two `vec4` per vertex: position (w = 1) and normal (w = 0).
//!
//! All inputs are validated before any upload; nothing partial is published.
//! [`skin_cpu`] runs the same arithmetic on the CPU for parity checks and for
//! hosts without a GPU.

use std::sync::atomic::{AtomicBool, Ordering};

/// Largest joint palette accepted.
pub const MAX_SKIN_JOINTS: usize = 1024;
/// Largest vertex count accepted (keeps the input under 64 MiB).
pub const MAX_SKINNED_VERTICES: usize = 1 << 20;
/// Bytes of one rest vertex in the input buffer.
pub const SKIN_VERTEX_BYTES: usize = 64;
/// Bytes of one skinned vertex in the output buffer.
pub const SKINNED_VERTEX_BYTES: usize = 32;

const WORKGROUP: u32 = 64;
/// Relative determinant below which a blended linear map has no normal transform.
const SINGULAR_EPSILON: f32 = 1e-6;
const MAX_GROUPS_X: u32 = 65_535;

/// Blending method of a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinningMethod {
    Linear,
    DualQuaternion,
}

/// Largest number of morph targets.
pub const MAX_MORPH_TARGETS: usize = 256;
/// Largest total of morph deltas over all targets.
pub const MAX_MORPH_DELTAS: usize = 1 << 22;
/// Bytes of one morph delta in the GPU buffer.
const MORPH_DELTA_BYTES: usize = 32;

/// Sparse morph target: offsets of some vertices at weight 1.
#[derive(Clone, Debug, PartialEq)]
pub struct MorphTargetData {
    /// Strictly increasing vertex indices.
    pub vertices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

/// One rest vertex with up to four influences. Zero weights mark unused slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinVertexData {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}

/// Reason skinning input is refused.
#[derive(Clone, Debug, PartialEq)]
pub enum SkinningError {
    Empty,
    TooManyVertices(usize),
    TooManyJoints(usize),
    /// Vertex index and cause.
    Vertex(usize, &'static str),
    /// Palette entry index and cause.
    Palette(usize, &'static str),
    PaletteLength {
        expected: usize,
        actual: usize,
    },
    /// Morph target index and cause.
    Morph(usize, &'static str),
    /// Morph weights differ in count from the targets.
    MorphWeightCount {
        expected: usize,
        actual: usize,
    },
    /// Replacement rest vertices differ in count from the originals.
    VertexCount {
        expected: usize,
        actual: usize,
    },
    Gpu(String),
}

impl std::fmt::Display for SkinningError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SkinningError {}

fn validate_vertices(vertices: &[SkinVertexData], joints: usize) -> Result<(), SkinningError> {
    if vertices.is_empty() {
        return Err(SkinningError::Empty);
    }
    if vertices.len() > MAX_SKINNED_VERTICES {
        return Err(SkinningError::TooManyVertices(vertices.len()));
    }
    if joints == 0 || joints > MAX_SKIN_JOINTS {
        return Err(SkinningError::TooManyJoints(joints));
    }
    for (i, v) in vertices.iter().enumerate() {
        if v.position.iter().chain(&v.normal).any(|x| !x.is_finite()) {
            return Err(SkinningError::Vertex(i, "non-finite position or normal"));
        }
        if v.normal.iter().map(|x| x * x).sum::<f32>() <= 1e-12 {
            return Err(SkinningError::Vertex(i, "zero normal"));
        }
        let mut sum = 0.;
        for (j, w) in v.joints.iter().zip(v.weights) {
            if !(0.0..=1.0).contains(&w) {
                return Err(SkinningError::Vertex(i, "weight outside [0, 1]"));
            }
            if w > 0. && *j as usize >= joints {
                return Err(SkinningError::Vertex(i, "joint outside the palette"));
            }
            sum += w;
        }
        if (sum - 1.0f32).abs() > 1e-4 {
            return Err(SkinningError::Vertex(i, "weights do not sum to one"));
        }
    }
    Ok(())
}

fn validate_morphs(targets: &[MorphTargetData], vertices: usize) -> Result<usize, SkinningError> {
    if targets.len() > MAX_MORPH_TARGETS {
        return Err(SkinningError::Morph(targets.len(), "too many targets"));
    }
    let mut total = 0usize;
    for (i, t) in targets.iter().enumerate() {
        if t.positions.len() != t.vertices.len() || t.normals.len() != t.vertices.len() {
            return Err(SkinningError::Morph(i, "lists differ in length"));
        }
        if t.vertices.windows(2).any(|w| w[0] >= w[1]) {
            return Err(SkinningError::Morph(i, "vertices not strictly increasing"));
        }
        if t.vertices.last().is_some_and(|&v| v as usize >= vertices) {
            return Err(SkinningError::Morph(i, "vertex outside the mesh"));
        }
        if t.positions
            .iter()
            .chain(&t.normals)
            .flatten()
            .any(|x| !x.is_finite())
        {
            return Err(SkinningError::Morph(i, "non-finite offset"));
        }
        total += t.vertices.len();
    }
    if total > MAX_MORPH_DELTAS {
        return Err(SkinningError::Morph(0, "too many offsets"));
    }
    Ok(total)
}

fn validate_morph_weights(weights: &[f32], targets: usize) -> Result<(), SkinningError> {
    if weights.len() != targets {
        return Err(SkinningError::MorphWeightCount {
            expected: targets,
            actual: weights.len(),
        });
    }
    if let Some(i) = weights.iter().position(|w| !w.is_finite()) {
        return Err(SkinningError::Morph(i, "non-finite weight"));
    }
    Ok(())
}

/// Per-vertex lists of `(target, position offset, normal offset)`, as the
/// GPU reads them: a `(start, count)` pair per vertex and the offsets in
/// vertex order.
fn morph_tables(targets: &[MorphTargetData], vertices: usize) -> (Vec<u8>, Vec<u8>) {
    let mut counts = vec![0u32; vertices];
    for t in targets {
        for &v in &t.vertices {
            counts[v as usize] += 1;
        }
    }
    let mut starts = Vec::with_capacity(vertices);
    let mut running = 0u32;
    for c in &counts {
        starts.push(running);
        running += c;
    }
    let mut cursor = starts.clone();
    let mut deltas = vec![0u8; running as usize * MORPH_DELTA_BYTES];
    // Targets in order, so each vertex's list is sorted by target.
    for (target, t) in targets.iter().enumerate() {
        for ((&v, p), n) in t.vertices.iter().zip(&t.positions).zip(&t.normals) {
            let at = cursor[v as usize] as usize * MORPH_DELTA_BYTES;
            cursor[v as usize] += 1;
            let words: [u32; 8] = [
                p[0].to_bits(),
                p[1].to_bits(),
                p[2].to_bits(),
                target as u32,
                n[0].to_bits(),
                n[1].to_bits(),
                n[2].to_bits(),
                0,
            ];
            for (k, w) in words.iter().enumerate() {
                deltas[at + k * 4..at + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
    }
    let mut table = Vec::with_capacity(vertices * 8);
    for (s, c) in starts.iter().zip(&counts) {
        table.extend_from_slice(&s.to_le_bytes());
        table.extend_from_slice(&c.to_le_bytes());
    }
    (table, deltas)
}

/// CPU evaluation of the morph stage of the GPU pass: weighted offsets are
/// added in target order; a normal moved by a non-zero weight is
/// renormalised, or keeps its rest value if the sum vanishes.
pub fn morph_cpu(
    vertices: &[SkinVertexData],
    targets: &[MorphTargetData],
    weights: &[f32],
) -> Result<Vec<SkinVertexData>, SkinningError> {
    validate_morphs(targets, vertices.len())?;
    validate_morph_weights(weights, targets.len())?;
    let mut out = vertices.to_vec();
    let mut touched = vec![false; vertices.len()];
    for (t, &w) in targets.iter().zip(weights) {
        if w == 0. {
            continue;
        }
        for ((&v, p), n) in t.vertices.iter().zip(&t.positions).zip(&t.normals) {
            let o = &mut out[v as usize];
            o.position = add(o.position, mul(*p, w));
            o.normal = add(o.normal, mul(*n, w));
            touched[v as usize] = true;
        }
    }
    for ((o, rest), t) in out.iter_mut().zip(vertices).zip(touched) {
        if t {
            o.normal = if dot(o.normal, o.normal) > 1e-12 {
                normalize(o.normal)
            } else {
                rest.normal
            };
        }
    }
    Ok(out)
}

fn validate_matrices(matrices: &[[f32; 16]], joints: usize) -> Result<(), SkinningError> {
    if matrices.len() != joints {
        return Err(SkinningError::PaletteLength {
            expected: joints,
            actual: matrices.len(),
        });
    }
    for (i, m) in matrices.iter().enumerate() {
        if m.iter().any(|v| !v.is_finite()) {
            return Err(SkinningError::Palette(i, "non-finite matrix"));
        }
        if [m[3], m[7], m[11], m[15]] != [0., 0., 0., 1.] {
            return Err(SkinningError::Palette(i, "not affine"));
        }
    }
    Ok(())
}

fn validate_dual_quaternions(palette: &[[f32; 8]], joints: usize) -> Result<(), SkinningError> {
    if palette.len() != joints {
        return Err(SkinningError::PaletteLength {
            expected: joints,
            actual: palette.len(),
        });
    }
    for (i, q) in palette.iter().enumerate() {
        if q.iter().any(|v| !v.is_finite()) {
            return Err(SkinningError::Palette(i, "non-finite dual quaternion"));
        }
        let real = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
        if (real - 1.).abs() > 1e-3 {
            return Err(SkinningError::Palette(i, "real part is not unit"));
        }
        let orth = q[0] * q[4] + q[1] * q[5] + q[2] * q[6] + q[3] * q[7];
        if orth.abs() > 1e-3 * (1. + q[4..].iter().map(|v| v.abs()).sum::<f32>()) {
            return Err(SkinningError::Palette(
                i,
                "dual part is not orthogonal to the real part",
            ));
        }
    }
    Ok(())
}

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normalize(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0. { mul(a, 1. / l) } else { a }
}
fn rotate(q: [f32; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = mul(cross(u, v), 2.);
    add(add(v, mul(t, q[3])), cross(u, t))
}

/// Palette of one frame.
#[derive(Clone, Copy, Debug)]
pub enum SkinPalette<'a> {
    Matrices(&'a [[f32; 16]]),
    DualQuaternions(&'a [[f32; 8]]),
}

/// CPU evaluation of the GPU arithmetic. Inputs are validated identically.
pub fn skin_cpu(
    vertices: &[SkinVertexData],
    joints: usize,
    palette: SkinPalette<'_>,
) -> Result<Vec<(V3, V3)>, SkinningError> {
    validate_vertices(vertices, joints)?;
    match palette {
        SkinPalette::Matrices(m) => validate_matrices(m, joints)?,
        SkinPalette::DualQuaternions(q) => validate_dual_quaternions(q, joints)?,
    }
    let mut out = Vec::with_capacity(vertices.len());
    for (index, v) in vertices.iter().enumerate() {
        let (p, n) = (v.position, v.normal);
        let result = match palette {
            SkinPalette::Matrices(m) => {
                let (mut c0, mut c1, mut c2, mut t) = ([0.; 3], [0.; 3], [0.; 3], [0.; 3]);
                for (j, w) in v.joints.iter().zip(v.weights) {
                    if w > 0. {
                        let m = &m[*j as usize];
                        c0 = add(c0, mul([m[0], m[1], m[2]], w));
                        c1 = add(c1, mul([m[4], m[5], m[6]], w));
                        c2 = add(c2, mul([m[8], m[9], m[10]], w));
                        t = add(t, mul([m[12], m[13], m[14]], w));
                    }
                }
                let position = add(add(add(mul(c0, p[0]), mul(c1, p[1])), mul(c2, p[2])), t);
                let bc = cross(c1, c2);
                let det = dot(c0, bc);
                let scale = dot(c0, c0).sqrt() * dot(c1, c1).sqrt() * dot(c2, c2).sqrt();
                if !det.is_finite() || det.abs() <= SINGULAR_EPSILON * scale.max(f32::MIN_POSITIVE)
                {
                    return Err(SkinningError::Vertex(index, "singular blended matrix"));
                }
                let normal = normalize(mul(
                    add(
                        add(mul(bc, n[0]), mul(cross(c2, c0), n[1])),
                        mul(cross(c0, c1), n[2]),
                    ),
                    1. / det,
                ));
                (position, normal)
            }
            SkinPalette::DualQuaternions(q) => {
                let (mut real, mut dual) = ([0f32; 4], [0f32; 4]);
                let mut pivot: Option<[f32; 4]> = None;
                for (j, w) in v.joints.iter().zip(v.weights) {
                    if w > 0. {
                        let e = &q[*j as usize];
                        let r = [e[0], e[1], e[2], e[3]];
                        let pv = *pivot.get_or_insert(r);
                        let d = pv[0] * r[0] + pv[1] * r[1] + pv[2] * r[2] + pv[3] * r[3];
                        let s = if d < 0. { -w } else { w };
                        for k in 0..4 {
                            real[k] += e[k] * s;
                            dual[k] += e[4 + k] * s;
                        }
                    }
                }
                let len = real.iter().map(|x| x * x).sum::<f32>().sqrt();
                if len <= 1e-6 {
                    return Err(SkinningError::Vertex(index, "opposite influences cancel"));
                }
                for k in 0..4 {
                    real[k] /= len;
                    dual[k] /= len;
                }
                let (rv, dv) = ([real[0], real[1], real[2]], [dual[0], dual[1], dual[2]]);
                let t = mul(
                    add(add(mul(dv, real[3]), mul(rv, -dual[3])), cross(rv, dv)),
                    2.,
                );
                (add(rotate(real, p), t), normalize(rotate(real, n)))
            }
        };
        out.push(result);
    }
    Ok(out)
}

/// GPU resources of one skinned mesh.
pub struct GpuSkin {
    params: wgpu::Buffer,
    input: wgpu::Buffer,
    palette: wgpu::Buffer,
    output: wgpu::Buffer,
    previous: wgpu::Buffer,
    /// Whether `output` holds a result yet.
    primed: AtomicBool,
    status: wgpu::Buffer,
    morph_table: wgpu::Buffer,
    morph_deltas: wgpu::Buffer,
    morph_weights: wgpu::Buffer,
    morph_targets: usize,
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    count: u32,
    joints: usize,
    method: Option<SkinningMethod>,
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn bind_group(
    device: &wgpu::Device,
    pipeline: &wgpu::ComputePipeline,
    buffers: [&wgpu::Buffer; 8],
) -> wgpu::BindGroup {
    let entries: Vec<_> = buffers
        .iter()
        .enumerate()
        .map(|(i, b)| entry(i as u32, b))
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Skinning"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn storage(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as u64,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

fn filled(
    device: &wgpu::Device,
    label: &str,
    bytes: &[u8],
    writable: bool,
) -> Result<wgpu::Buffer, SkinningError> {
    let mut usage = wgpu::BufferUsages::STORAGE;
    if writable {
        usage |= wgpu::BufferUsages::COPY_DST;
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage,
        mapped_at_creation: true,
    });
    buffer
        .slice(..)
        .get_mapped_range_mut()
        .map_err(|e| SkinningError::Gpu(e.to_string()))?
        .copy_from_slice(bytes);
    buffer.unmap();
    Ok(buffer)
}

fn dispatch_size(count: u32) -> (u32, u32) {
    let groups = count.div_ceil(WORKGROUP).max(1);
    let x = groups.min(MAX_GROUPS_X);
    (x, groups.div_ceil(x))
}

impl GpuSkin {
    /// Validates and uploads the rest vertices for a palette of `joints` entries.
    pub fn new(
        device: &wgpu::Device,
        vertices: &[SkinVertexData],
        joints: usize,
    ) -> Result<Self, SkinningError> {
        validate_vertices(vertices, joints)?;
        let bytes = rest_bytes(vertices);
        let input = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin rest vertices"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        input
            .slice(..)
            .get_mapped_range_mut()
            .map_err(|e| SkinningError::Gpu(e.to_string()))?
            .copy_from_slice(&bytes);
        input.unmap();
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin parameters"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let palette = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin palette"),
            size: (joints * 64) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skinned vertices"),
            size: (vertices.len() * SKINNED_VERTEX_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let previous = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skinned vertices, previous frame"),
            size: (vertices.len() * SKINNED_VERTEX_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let status = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skinning status"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Skinning"),
            source: wgpu::ShaderSource::Wgsl(include_str!("skinning.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Skinning"),
            layout: None,
            module: &module,
            entry_point: Some("skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        let morph_table = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin morph table"),
            size: (vertices.len() * 8) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let morph_deltas = storage(device, "Skin morph offsets", MORPH_DELTA_BYTES);
        let morph_weights = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin morph weights"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = bind_group(
            device,
            &pipeline,
            [
                &params,
                &input,
                &palette,
                &output,
                &status,
                &morph_table,
                &morph_deltas,
                &morph_weights,
            ],
        );
        Ok(Self {
            params,
            input,
            palette,
            output,
            previous,
            primed: AtomicBool::new(false),
            status,
            morph_table,
            morph_deltas,
            morph_weights,
            morph_targets: 0,
            pipeline,
            bind,
            count: vertices.len() as u32,
            joints,
            method: None,
        })
    }

    pub fn vertex_count(&self) -> u32 {
        self.count
    }

    /// Method of the last uploaded palette, if any.
    pub fn method(&self) -> Option<SkinningMethod> {
        self.method
    }

    /// Skinned positions and normals, two `vec4` per vertex.
    pub fn output(&self) -> &wgpu::Buffer {
        &self.output
    }

    /// The output of the previous pass, same layout as [`GpuSkin::output`],
    /// for motion vectors. After the first pass it equals the output, so a
    /// mesh that just appeared has no motion.
    pub fn previous_output(&self) -> &wgpu::Buffer {
        &self.previous
    }

    /// Uploads sparse morph targets, applied to the rest vertices before
    /// skinning in the same pass. All weights start at zero. On refusal the
    /// previous targets stay.
    pub fn set_morph_targets(
        &mut self,
        device: &wgpu::Device,
        targets: &[MorphTargetData],
    ) -> Result<(), SkinningError> {
        validate_morphs(targets, self.count as usize)?;
        let (table, deltas) = morph_tables(targets, self.count as usize);
        let morph_table = filled(device, "Skin morph table", &table, false)?;
        let morph_deltas = if deltas.is_empty() {
            storage(device, "Skin morph offsets", MORPH_DELTA_BYTES)
        } else {
            filled(device, "Skin morph offsets", &deltas, false)?
        };
        let morph_weights = filled(
            device,
            "Skin morph weights",
            &vec![0u8; (targets.len() * 4).max(16)],
            true,
        )?;
        self.morph_table = morph_table;
        self.morph_deltas = morph_deltas;
        self.morph_weights = morph_weights;
        self.morph_targets = targets.len();
        self.bind = bind_group(
            device,
            &self.pipeline,
            [
                &self.params,
                &self.input,
                &self.palette,
                &self.output,
                &self.status,
                &self.morph_table,
                &self.morph_deltas,
                &self.morph_weights,
            ],
        );
        Ok(())
    }

    /// Number of uploaded morph targets.
    pub fn morph_target_count(&self) -> usize {
        self.morph_targets
    }

    /// Uploads one weight per morph target; any finite value is accepted
    /// (negative weights give corrective shapes). On refusal the previous
    /// weights stay.
    pub fn set_morph_weights(
        &mut self,
        queue: &wgpu::Queue,
        weights: &[f32],
    ) -> Result<(), SkinningError> {
        validate_morph_weights(weights, self.morph_targets)?;
        if !weights.is_empty() {
            let bytes: Vec<u8> = weights.iter().flat_map(|w| w.to_le_bytes()).collect();
            queue.write_buffer(&self.morph_weights, 0, &bytes);
        }
        Ok(())
    }

    /// Replaces the rest vertices, for instance after applying morph
    /// targets. The count and joint range must stay the same; on refusal
    /// the previous rest vertices stay.
    pub fn update_rest(
        &mut self,
        queue: &wgpu::Queue,
        vertices: &[SkinVertexData],
    ) -> Result<(), SkinningError> {
        validate_vertices(vertices, self.joints)?;
        if vertices.len() != self.count as usize {
            return Err(SkinningError::VertexCount {
                expected: self.count as usize,
                actual: vertices.len(),
            });
        }
        queue.write_buffer(&self.input, 0, &rest_bytes(vertices));
        Ok(())
    }

    /// Validates and uploads a palette. On refusal the previous palette stays.
    pub fn upload(
        &mut self,
        queue: &wgpu::Queue,
        palette: SkinPalette<'_>,
    ) -> Result<(), SkinningError> {
        let mut bytes = Vec::with_capacity(self.joints * 64);
        let method = match palette {
            SkinPalette::Matrices(m) => {
                validate_matrices(m, self.joints)?;
                for f in m.iter().flatten() {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
                SkinningMethod::Linear
            }
            SkinPalette::DualQuaternions(q) => {
                validate_dual_quaternions(q, self.joints)?;
                for f in q.iter().flatten() {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
                SkinningMethod::DualQuaternion
            }
        };
        let (x, _) = dispatch_size(self.count);
        let words = [
            self.count,
            u32::from(method == SkinningMethod::DualQuaternion),
            self.joints as u32,
            x * WORKGROUP,
        ];
        let mut params = Vec::with_capacity(16);
        for w in words {
            params.extend_from_slice(&w.to_le_bytes());
        }
        queue.write_buffer(&self.palette, 0, &bytes);
        queue.write_buffer(&self.params, 0, &params);
        self.method = Some(method);
        Ok(())
    }

    /// Records the skinning pass. Does nothing before the first palette.
    /// Vertices whose blend has no defined result (a singular linear map, or
    /// opposite dual quaternions that cancel) keep their rest position and
    /// normal and are counted; see [`GpuSkin::read_rejected`].
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.method.is_none() {
            return;
        }
        let primed = self.primed.swap(true, Ordering::Relaxed);
        if primed {
            encoder.copy_buffer_to_buffer(&self.output, 0, &self.previous, 0, self.output.size());
        }
        encoder.clear_buffer(&self.status, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Skinning"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            let (x, y) = dispatch_size(self.count);
            pass.dispatch_workgroups(x, y, 1);
        }
        if !primed {
            encoder.copy_buffer_to_buffer(&self.output, 0, &self.previous, 0, self.output.size());
        }
    }

    /// Reads back the previous-frame output (for tests and tools).
    pub fn read_previous(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<(V3, V3)>, SkinningError> {
        decode_output(&read_buffer(device, queue, &self.previous)?)
    }

    /// Number of vertices rejected by the last pass (blocking readback).
    pub fn read_rejected(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<u32, SkinningError> {
        let bytes = read_buffer(device, queue, &self.status)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Reads back the output (for tests and tools).
    pub fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<(V3, V3)>, SkinningError> {
        decode_output(&read_buffer(device, queue, &self.output)?)
    }
}

fn decode_output(mapped: &[u8]) -> Result<Vec<(V3, V3)>, SkinningError> {
    let floats: Vec<f32> = mapped
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(floats
        .chunks_exact(8)
        .map(|c| ([c[0], c[1], c[2]], [c[4], c[5], c[6]]))
        .collect())
}

fn rest_bytes(vertices: &[SkinVertexData]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vertices.len() * SKIN_VERTEX_BYTES);
    for v in vertices {
        for f in [
            v.position[0],
            v.position[1],
            v.position[2],
            1.,
            v.normal[0],
            v.normal[1],
            v.normal[2],
            0.,
        ] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        for j in v.joints {
            bytes.extend_from_slice(&j.to_le_bytes());
        }
        for w in v.weights {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
    }
    bytes
}

fn read_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
) -> Result<Vec<u8>, SkinningError> {
    {
        let size = source.size();
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skinned readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &staging, 0, size);
        let submission = queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|e| SkinningError::Gpu(e.to_string()))?;
        receive
            .recv()
            .map_err(|e| SkinningError::Gpu(e.to_string()))?
            .map_err(|e| SkinningError::Gpu(e.to_string()))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| SkinningError::Gpu(e.to_string()))?;
        let bytes = mapped.to_vec();
        drop(mapped);
        staging.unmap();
        Ok(bytes)
    }
}
