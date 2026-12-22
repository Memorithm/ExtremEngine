//! Opt-in cascaded sun shadows.
//!
//! The view range up to [`ShadowCascades::distance`] is split into at most
//! four slices. Each slice is enclosed in a sphere whose radius depends only
//! on the slice shape, so turning the camera never resizes a cascade, and the
//! sphere centre is snapped to whole shadow texels in light space, so moving
//! the camera never shifts shadow texels by a fraction. The fragment shader
//! picks a cascade by view depth, cross-fades into the next one near each
//! split, estimates the penumbra from the average blocker depth and the
//! angular radius of the light, and optionally marches a short ray through
//! the geometry prepass depth for contact shadows.
//!
//! The legacy scene-fitted sun map is still rendered: it feeds the diffuse
//! bounce, the light shafts, and receivers beyond the last cascade.
use crate::mesh_data::MeshError;
use crate::surface_light::LightFrame;

/// Largest number of cascades.
pub const MAX_SHADOW_CASCADES: usize = 4;
pub(crate) const UNIFORM_BYTES: usize = 368;
/// Byte stride between caster matrices, the minimum uniform offset alignment.
const CASTER_STRIDE: u64 = 256;
/// Local light shadow views rendered into the shared atlas layer.
pub const MAX_LOCAL_SHADOW_VIEWS: usize = 64;
/// Header (layer, view count, atlas side) and one 96-byte slot per view.
pub(crate) const LOCAL_SHADOW_UNIFORM_BYTES: usize = 16 + 96 * MAX_LOCAL_SHADOW_VIEWS;
/// Side of the atlas layer when no cascades fix the layer size.
pub(crate) const LOCAL_ATLAS_SIDE: u32 = 2048;
pub(crate) const CASCADE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Screen-space contact shadows: a short ray towards the sun is marched
/// through the main-camera depth of the geometry prepass, catching small
/// occluders that the cascades cannot resolve. They need
/// [`crate::MeshRenderer::set_geometry_buffers`]; without the prepass the
/// setting is kept but has no effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactShadows {
    /// World length of the marched ray, in metres, `0.01..=10`.
    pub length: f32,
    /// Depth a surface is assumed to occupy behind its front face, in
    /// metres, `0.001..=10`. Larger values connect thin occluders, smaller
    /// values stop distant silhouettes from shadowing what lies behind them.
    pub thickness: f32,
    /// Ray samples, `4..=32`.
    pub steps: u32,
}

impl Default for ContactShadows {
    fn default() -> Self {
        Self {
            length: 0.35,
            thickness: 0.08,
            steps: 12,
        }
    }
}

/// Cascaded shadow settings for the sun (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowCascades {
    /// Number of cascades, `1..=4`.
    pub count: u32,
    /// Side of each cascade's square depth layer in texels, an even value in
    /// `256..=4096`.
    pub resolution: u32,
    /// View depth covered by the cascades, in metres, `1..=100000`. Receivers
    /// beyond it use the scene-fitted sun map.
    pub distance: f32,
    /// Split placement between uniform (0) and logarithmic (1), `0..=1`.
    pub split_balance: f32,
    /// Fraction of each cascade cross-faded into the next one, `0..=0.5`.
    pub blend: f32,
    /// Angular radius of the light in radians, `0..=0.05`. The sun subtends
    /// about 0.00465. Zero gives hard shadows with a one-texel filter.
    pub light_radius: f32,
    /// Largest blocker distance, in metres, considered by the penumbra
    /// estimate, `0.01..=1000`. It bounds the blocker search area.
    pub penumbra_reach: f32,
    /// Optional screen-space contact shadows.
    pub contact: Option<ContactShadows>,
}

impl Default for ShadowCascades {
    fn default() -> Self {
        Self {
            count: 4,
            resolution: 2048,
            distance: 120.0,
            split_balance: 0.75,
            blend: 0.12,
            light_radius: 0.004_65,
            penumbra_reach: 6.0,
            contact: Some(ContactShadows::default()),
        }
    }
}

impl ShadowCascades {
    /// Rejects out-of-range or non-finite settings.
    pub fn validate(&self) -> Result<(), MeshError> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
        let contact_ok = self.contact.is_none_or(|c| {
            within(c.length, 0.01, 10.0)
                && within(c.thickness, 0.001, 10.0)
                && (4..=32).contains(&c.steps)
        });
        let valid = (1..=MAX_SHADOW_CASCADES as u32).contains(&self.count)
            && (256..=4096).contains(&self.resolution)
            && self.resolution.is_multiple_of(2)
            && within(self.distance, 1.0, 100_000.0)
            && within(self.split_balance, 0.0, 1.0)
            && within(self.blend, 0.0, 0.5)
            && within(self.light_radius, 0.0, 0.05)
            && within(self.penumbra_reach, 0.01, 1000.0)
            && contact_ok;
        if valid {
            Ok(())
        } else {
            Err(MeshError::InvalidLight)
        }
    }
}

/// Cascades fitted to one frame, as encoded by the last submitted frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CascadeFrame {
    /// Cascades in use.
    pub count: usize,
    /// World to shadow clip matrices (column-major), X and Y in `[-1, 1]`
    /// and depth in `[0, 1]`, decreasing towards the light.
    pub matrices: [[f32; 16]; MAX_SHADOW_CASCADES],
    /// Far view depth of each cascade, in metres from the eye along the view
    /// direction.
    pub splits: [f32; MAX_SHADOW_CASCADES],
    /// World size of one shadow texel in each cascade.
    pub texel: [f32; MAX_SHADOW_CASCADES],
    /// Light-space X and Y of each cascade centre, whole multiples of its texel.
    pub centres: [[f32; 2]; MAX_SHADOW_CASCADES],
    /// Unit view direction used for cascade selection.
    pub forward: [f32; 3],
    /// View depth of the near plane.
    pub near: f32,
    /// World extent of the shadow depth range.
    pub depth_span: f32,
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn lerp(a: V3, b: V3, t: f64) -> V3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Inverse of a column-major 4×4 matrix by Gauss-Jordan elimination.
pub(crate) fn inverse(m: &[f32; 16]) -> Option<[f64; 16]> {
    let mut a = [[0.0f64; 8]; 4];
    for (r, row) in a.iter_mut().enumerate() {
        for c in 0..4 {
            row[c] = f64::from(m[c * 4 + r]);
        }
        row[4 + r] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let p = a[col][col];
        for v in a[col].iter_mut() {
            *v /= p;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    let pivot_row = a[col];
                    for (v, p) in a[r].iter_mut().zip(pivot_row) {
                        *v -= f * p;
                    }
                }
            }
        }
    }
    let mut out = [0.0; 16];
    for (r, row) in a.iter().enumerate() {
        for c in 0..4 {
            out[c * 4 + r] = row[4 + c];
        }
    }
    Some(out)
}

fn unproject(inv: &[f64; 16], x: f64, y: f64, z: f64) -> Option<V3> {
    let p = [x, y, z, 1.0];
    let mut o = [0.0; 4];
    for (r, out) in o.iter_mut().enumerate() {
        *out = (0..4).map(|c| inv[c * 4 + r] * p[c]).sum();
    }
    if o[3].abs() < 1e-12 {
        return None;
    }
    let v = [o[0] / o[3], o[1] / o[3], o[2] / o[3]];
    v.iter().all(|c| c.is_finite()).then_some(v)
}

/// Near and far frustum corners, in the order (-1,-1), (1,-1), (1,1), (-1,1).
/// An infinite far plane is replaced by a plane just in front of it.
fn frustum(camera: &[f32; 16]) -> Option<([V3; 4], [V3; 4])> {
    let inv = inverse(camera)?;
    let xy = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut near = [[0.0; 3]; 4];
    for (k, &(x, y)) in xy.iter().enumerate() {
        near[k] = unproject(&inv, x, y, 0.0)?;
    }
    for z in [1.0, 1.0 - 1e-4, 1.0 - 1e-3, 0.99] {
        let mut far = [[0.0; 3]; 4];
        let mut ok = true;
        for (k, &(x, y)) in xy.iter().enumerate() {
            match unproject(&inv, x, y, z) {
                Some(p) if p.iter().all(|c| c.abs() < 1e12) => far[k] = p,
                _ => ok = false,
            }
        }
        if ok {
            return Some((near, far));
        }
    }
    None
}

/// Split depths between `near` and `far`, mixing uniform and logarithmic
/// placement; the last entry is `far`.
pub(crate) fn split_depths(near: f32, far: f32, count: usize, balance: f32) -> [f32; 4] {
    let mut splits = [far; MAX_SHADOW_CASCADES];
    let log_near = near.max(far * 1e-3).max(1e-3);
    for (i, split) in splits.iter_mut().enumerate().take(count) {
        let t = (i + 1) as f32 / count as f32;
        let uniform = near + (far - near) * t;
        let log = log_near * (far / log_near).powf(t);
        *split = balance * log + (1.0 - balance) * uniform;
    }
    splits[count - 1] = far;
    splits
}

/// Fits the cascades to a camera. `None` when the camera cannot be inverted,
/// the covered range is empty or nothing casts a shadow.
pub(crate) fn fit(
    settings: &ShadowCascades,
    camera: &[f32; 16],
    eye: [f32; 3],
    light: &LightFrame,
) -> Option<CascadeFrame> {
    if !(light.lo[2].is_finite() && light.hi[2].is_finite()) {
        return None;
    }
    let (near_corners, far_corners) = frustum(camera)?;
    let eye = eye.map(f64::from);
    let mut forward = cross(
        sub(near_corners[1], near_corners[0]),
        sub(near_corners[3], near_corners[0]),
    );
    let length = dot(forward, forward).sqrt();
    if length.is_nan() || length <= 1e-12 {
        return None;
    }
    forward = forward.map(|c| c / length);
    if dot(sub(far_corners[0], near_corners[0]), forward) < 0.0 {
        forward = forward.map(|c| -c);
    }
    let depth = |p: V3| dot(sub(p, eye), forward);
    let near = near_corners
        .iter()
        .map(|&p| depth(p))
        .fold(f64::INFINITY, f64::min);
    let far_plane = far_corners
        .iter()
        .map(|&p| depth(p))
        .fold(f64::NEG_INFINITY, f64::max);
    let far = far_plane.min(f64::from(settings.distance));
    if far.is_nan() || far <= near + 1e-4 {
        return None;
    }
    let count = settings.count as usize;
    let splits = split_depths(near as f32, far as f32, count, settings.split_balance);
    let axes = light.axes.map(|a| a.map(f64::from));
    let lo = f64::from(light.lo[2]);
    let hi = f64::from(light.hi[2]);
    let span = (hi - lo).max(0.1) * 1.04;
    let mid = (lo + hi) * 0.5;
    let res = f64::from(settings.resolution);
    let mut frame = CascadeFrame {
        count,
        matrices: [[0.0; 16]; MAX_SHADOW_CASCADES],
        splits,
        texel: [0.0; MAX_SHADOW_CASCADES],
        centres: [[0.0; 2]; MAX_SHADOW_CASCADES],
        forward: forward.map(|c| c as f32),
        near: near as f32,
        depth_span: span as f32,
    };
    let mut start = near;
    for (i, &split) in splits.iter().enumerate().take(count) {
        let end = f64::from(split);
        let mut corners = [[0.0; 3]; 8];
        for k in 0..4 {
            let (a, b) = (near_corners[k], far_corners[k]);
            let (da, db) = (depth(a), depth(b));
            let at = |s: f64| lerp(a, b, ((s - da) / (db - da)).clamp(0.0, 1.0));
            corners[k] = at(start);
            corners[4 + k] = at(end);
        }
        let mut centre = [0.0; 3];
        for c in &corners {
            for j in 0..3 {
                centre[j] += c[j] / 8.0;
            }
        }
        let radius = corners
            .iter()
            .map(|&c| dot(sub(c, centre), sub(c, centre)).sqrt())
            .fold(0.0, f64::max)
            .max(1e-3);
        // Quantize so rounding noise never resizes the cascade.
        let radius = (radius * 64.0).ceil() / 64.0;
        let texel = 2.0 * radius / res;
        let cx = (dot(axes[0], centre) / texel).round() * texel;
        let cy = (dot(axes[1], centre) / texel).round() * texel;
        let mut m = [0.0f32; 16];
        for j in 0..3 {
            m[j * 4] = (axes[0][j] / radius) as f32;
            m[j * 4 + 1] = (axes[1][j] / radius) as f32;
            m[j * 4 + 2] = (-axes[2][j] / span) as f32;
        }
        m[12] = (-cx / radius) as f32;
        m[13] = (-cy / radius) as f32;
        m[14] = (0.5 + mid / span) as f32;
        m[15] = 1.0;
        if crate::validate_matrix(&m).is_err() {
            return None;
        }
        frame.matrices[i] = m;
        frame.texel[i] = texel as f32;
        frame.centres[i] = [cx as f32, cy as f32];
        // The next cascade also covers this one's cross-fade band.
        start = end - f64::from(settings.blend) * (end - start);
    }
    Some(frame)
}

/// Uniform block read by `light.wgsl` (struct `Cascades`).
pub(crate) fn uniform_bytes(
    settings: Option<&ShadowCascades>,
    frame: Option<&CascadeFrame>,
    eye: [f32; 3],
    screen: (u32, u32, u32, bool),
) -> [u8; UNIFORM_BYTES] {
    let mut out = [0u8; UNIFORM_BYTES];
    let (Some(s), Some(f)) = (settings, frame) else {
        return out;
    };
    let pitch = if screen.3 { screen.2 } else { 0 };
    let mut values = Vec::with_capacity(UNIFORM_BYTES / 4);
    for m in &f.matrices {
        values.extend_from_slice(m);
    }
    values.extend_from_slice(&f.splits);
    values.extend_from_slice(&f.texel);
    values.extend_from_slice(&[eye[0], eye[1], eye[2], f.count as f32]);
    values.extend_from_slice(&[f.forward[0], f.forward[1], f.forward[2], s.blend]);
    values.extend_from_slice(&[
        s.light_radius.tan(),
        f.depth_span,
        s.resolution as f32,
        s.penumbra_reach,
    ]);
    let contact = s.contact.filter(|_| screen.3);
    values.extend_from_slice(&match contact {
        Some(c) => [c.length, c.thickness, c.steps as f32, 1.0],
        None => [0.0; 4],
    });
    values.extend_from_slice(&[screen.0 as f32, screen.1 as f32, pitch as f32, 0.0]);
    for (dst, v) in out.chunks_exact_mut(4).zip(values) {
        dst.copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// GPU resources of the cascades. Always present: when disabled it holds
/// one-texel placeholders so the shared material bind group stays complete.
pub(crate) struct CascadeMaps {
    pub settings: Option<ShadowCascades>,
    pub array: wgpu::TextureView,
    layers: Vec<wgpu::TextureView>,
    pub compare: wgpu::Sampler,
    pub uniforms: wgpu::Buffer,
    casters: wgpu::Buffer,
    caster_binds: Vec<wgpu::BindGroup>,
    pipeline: Option<wgpu::RenderPipeline>,
    /// Main-camera depth copied from the geometry prepass for contact shadows.
    pub contact: wgpu::Buffer,
    /// Extent and row pitch, in values, of `contact`; zero when unallocated.
    pub contact_layout: (u32, u32, u32),
    pub last: Option<CascadeFrame>,
    /// Layer holding the local light shadow atlas, when requested.
    local_view: Option<wgpu::TextureView>,
    local_side: u32,
    pub local_uniform: wgpu::Buffer,
    local_casters: wgpu::Buffer,
    local_caster: Option<(wgpu::RenderPipeline, Vec<wgpu::BindGroup>)>,
}

fn depth_array(device: &wgpu::Device, side: u32, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Sun and local light shadow layers"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CASCADE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn views(texture: &wgpu::Texture, layers: u32) -> (wgpu::TextureView, Vec<wgpu::TextureView>) {
    let array = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let layers = (0..layers)
        .map(|layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    (array, layers)
}

fn contact_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Contact shadow depth"),
        size: bytes.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl CascadeMaps {
    pub fn disabled(device: &wgpu::Device) -> Self {
        // Two layers keep the view an array on every backend.
        let texture = depth_array(device, 1, 2);
        let (array, _) = views(&texture, 2);
        Self {
            settings: None,
            array,
            layers: Vec::new(),
            compare: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Cascade comparison"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            }),
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Cascade uniforms"),
                size: UNIFORM_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            casters: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Cascade caster matrices"),
                size: CASTER_STRIDE * MAX_SHADOW_CASCADES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            caster_binds: Vec::new(),
            pipeline: None,
            contact: contact_buffer(device, 16),
            contact_layout: (0, 0, 0),
            last: None,
            local_view: None,
            local_side: 0,
            local_uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Local light shadow views"),
                size: LOCAL_SHADOW_UNIFORM_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            local_casters: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Local light shadow casters"),
                size: CASTER_STRIDE * MAX_LOCAL_SHADOW_VIEWS as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            local_caster: None,
        }
    }

    /// Allocates the local light shadow atlas layer only when requested.
    /// Returns true when the sampled array changed.
    pub fn configure_local(
        &mut self,
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        enabled: bool,
    ) -> bool {
        if enabled == self.local_caster.is_some() {
            return false;
        }
        self.local_caster = enabled.then(|| {
            let pipeline = caster_pipeline(device);
            let binds = (0..MAX_LOCAL_SHADOW_VIEWS as u64)
                .map(|i| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Local light shadow caster"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: frame.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 15,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &self.local_casters,
                                    offset: i * CASTER_STRIDE,
                                    size: wgpu::BufferSize::new(64),
                                }),
                            },
                        ],
                    })
                })
                .collect();
            (pipeline, binds)
        });
        self.allocate_layers(device, self.settings);
        true
    }

    /// Array layer of the local light shadow atlas.
    pub fn local_layer(&self) -> u32 {
        self.settings.map_or(0, |s| s.count)
    }

    /// Side of the atlas layer in texels; zero when no atlas is allocated.
    pub fn local_side(&self) -> u32 {
        self.local_side
    }

    fn allocate_layers(&mut self, device: &wgpu::Device, settings: Option<ShadowCascades>) {
        // The directions share one sampled texture binding. Distinct render
        // attachment views prevent their draws from overwriting one another.
        let local = self.local_caster.is_some();
        let cascades = settings.map_or(0, |s| s.count);
        let side = settings.map_or(if local { LOCAL_ATLAS_SIDE } else { 1 }, |s| s.resolution);
        let texture = depth_array(device, side, (cascades + u32::from(local)).max(2));
        let (array, mut layers) = views(&texture, cascades + u32::from(local));
        self.array = array;
        self.local_view = if local { layers.pop() } else { None };
        self.local_side = if local { side } else { 0 };
        self.layers = layers;
    }

    /// Writes the caster matrix of every planned view.
    pub fn write_local_casters(&self, queue: &wgpu::Queue, matrices: &[[f32; 16]]) {
        let mut bytes = vec![0u8; (CASTER_STRIDE as usize) * matrices.len().max(1)];
        for (i, m) in matrices.iter().enumerate().take(MAX_LOCAL_SHADOW_VIEWS) {
            let at = i * CASTER_STRIDE as usize;
            for (dst, v) in bytes[at..at + 64].chunks_exact_mut(4).zip(m) {
                dst.copy_from_slice(&v.to_le_bytes());
            }
        }
        queue.write_buffer(&self.local_casters, 0, &bytes);
    }

    /// Renders every caster into each planned atlas tile, one viewport per view.
    pub fn encode_local(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        instances: &wgpu::Buffer,
        tiles: &[crate::AtlasTile],
        mut draw: impl FnMut(&mut wgpu::RenderPass<'_>),
    ) {
        let (Some((pipeline, binds)), Some(view)) = (&self.local_caster, &self.local_view) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Local light shadow atlas"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(1, instances.slice(..));
        for (tile, bind) in tiles.iter().zip(binds) {
            if tile.x + tile.size > self.local_side || tile.y + tile.size > self.local_side {
                continue;
            }
            let (x, y, size) = (tile.x as f32, tile.y as f32, tile.size as f32);
            pass.set_viewport(x, y, size, size, 0.0, 1.0);
            pass.set_scissor_rect(tile.x, tile.y, tile.size, tile.size);
            pass.set_bind_group(0, bind, &[]);
            draw(&mut pass);
        }
    }

    /// Allocates (or releases) the cascade layers and the caster pipeline.
    pub fn configure(
        &mut self,
        device: &wgpu::Device,
        frame: &wgpu::Buffer,
        settings: Option<ShadowCascades>,
    ) {
        let layout = |s: &ShadowCascades| (s.count, s.resolution);
        if settings.as_ref().map(layout) != self.settings.as_ref().map(layout) {
            self.allocate_layers(device, settings);
        }
        if settings.is_some() && self.pipeline.is_none() {
            let pipeline = caster_pipeline(device);
            self.caster_binds = (0..MAX_SHADOW_CASCADES as u64)
                .map(|i| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Cascade caster binding"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: frame.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 15,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &self.casters,
                                    offset: i * CASTER_STRIDE,
                                    size: wgpu::BufferSize::new(64),
                                }),
                            },
                        ],
                    })
                })
                .collect();
            self.pipeline = Some(pipeline);
        }
        if settings.is_none() {
            self.pipeline = None;
            self.caster_binds.clear();
            self.last = None;
        }
        self.settings = settings;
    }

    /// Reallocates the contact depth copy for a viewport. Returns true when
    /// the buffer changed and bind groups referencing it must be rebuilt.
    pub fn ensure_contact(&mut self, device: &wgpu::Device, extent: Option<(u32, u32)>) -> bool {
        let layout = extent.map_or((0, 0, 0), |(w, h)| {
            let pitch = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            (w, h, pitch / 4)
        });
        if layout == self.contact_layout {
            return false;
        }
        let bytes = u64::from(layout.2) * u64::from(layout.1) * 4;
        self.contact = contact_buffer(device, bytes);
        self.contact_layout = layout;
        true
    }

    pub fn write_casters(&self, queue: &wgpu::Queue, frame: &CascadeFrame) {
        let mut bytes = vec![0u8; (CASTER_STRIDE as usize) * MAX_SHADOW_CASCADES];
        for (i, m) in frame.matrices.iter().enumerate().take(frame.count) {
            let at = i * CASTER_STRIDE as usize;
            for (dst, v) in bytes[at..at + 64].chunks_exact_mut(4).zip(m) {
                dst.copy_from_slice(&v.to_le_bytes());
            }
        }
        queue.write_buffer(&self.casters, 0, &bytes);
    }

    /// Renders every caster into each cascade layer.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        count: usize,
        instances: &wgpu::Buffer,
        mut draw: impl FnMut(&mut wgpu::RenderPass<'_>),
    ) {
        let Some(pipeline) = &self.pipeline else {
            return;
        };
        for (layer, bind) in self.layers.iter().zip(&self.caster_binds).take(count) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Sun shadow cascade"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.set_vertex_buffer(1, instances.slice(..));
            draw(&mut pass);
        }
    }
}

fn caster_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ExtremEngine cascade caster shader"),
        source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(crate::mesh_shader::FORWARD)),
    });
    let vertices = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
    let instances = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
        6 => Float32x4, 7 => Float32x4, 8 => Float32x4
    ];
    let buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: 36,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertices,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: crate::mesh_renderer::INSTANCE_STRIDE as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &instances,
        }),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Sun shadow cascade depth"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_cascade"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: CASCADE_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 1.5,
                clamp: 0.0,
            },
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_cascade"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Mat = [f32; 16];

    fn mul(a: &Mat, b: &Mat) -> Mat {
        let mut out = [0.0; 16];
        for c in 0..4 {
            for r in 0..4 {
                out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
            }
        }
        out
    }

    /// Perspective camera at `eye` turned by `yaw` about +Y, looking down -Z.
    fn camera(eye: [f32; 3], yaw: f32, pitch: f32) -> Mat {
        let (near, far, focal, aspect) = (0.1f32, 1000.0f32, 1.5f32, 1.5f32);
        let projection = [
            focal / aspect,
            0.,
            0.,
            0.,
            0.,
            focal,
            0.,
            0.,
            0.,
            0.,
            far / (near - far),
            -1.,
            0.,
            0.,
            near * far / (near - far),
            0.,
        ];
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let ry = [
            cy, 0., sy, 0., 0., 1., 0., 0., -sy, 0., cy, 0., 0., 0., 0., 1.,
        ];
        let rx = [
            1., 0., 0., 0., 0., cp, sp, 0., 0., -sp, cp, 0., 0., 0., 0., 1.,
        ];
        let t = [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -eye[0], -eye[1], -eye[2], 1.,
        ];
        mul(&projection, &mul(&rx, &mul(&ry, &t)))
    }

    fn light() -> LightFrame {
        let z = [0.4f32, 0.8, 0.45];
        let n = (z[0] * z[0] + z[1] * z[1] + z[2] * z[2]).sqrt();
        let z = z.map(|c| c / n);
        let x = {
            let v = [z[2], 0.0, -z[0]];
            let n = (v[0] * v[0] + v[2] * v[2]).sqrt();
            v.map(|c| c / n)
        };
        let y = [
            z[1] * x[2] - z[2] * x[1],
            z[2] * x[0] - z[0] * x[2],
            z[0] * x[1] - z[1] * x[0],
        ];
        LightFrame {
            axes: [x, y, z],
            lo: [-500.0; 3],
            hi: [500.0; 3],
        }
    }

    fn apply(m: &Mat, p: [f32; 3]) -> [f32; 3] {
        let v = [p[0], p[1], p[2], 1.0];
        std::array::from_fn(|r| (0..4).map(|c| m[c * 4 + r] * v[c]).sum())
    }

    #[test]
    fn defaults_validate_and_out_of_range_settings_fail_closed() {
        ShadowCascades::default().validate().unwrap();
        let bad = [
            ShadowCascades {
                count: 0,
                ..Default::default()
            },
            ShadowCascades {
                count: 5,
                ..Default::default()
            },
            ShadowCascades {
                resolution: 257,
                ..Default::default()
            },
            ShadowCascades {
                distance: f32::NAN,
                ..Default::default()
            },
            ShadowCascades {
                blend: 0.6,
                ..Default::default()
            },
            ShadowCascades {
                light_radius: -0.1,
                ..Default::default()
            },
            ShadowCascades {
                contact: Some(ContactShadows {
                    steps: 2,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];
        for s in bad {
            assert_eq!(s.validate(), Err(MeshError::InvalidLight), "{s:?}");
        }
    }

    #[test]
    fn splits_increase_and_end_at_the_covered_distance() {
        for balance in [0.0, 0.5, 1.0] {
            let s = split_depths(0.1, 120.0, 4, balance);
            assert!(s.windows(2).all(|w| w[0] < w[1]), "{s:?}");
            assert_eq!(s[3], 120.0);
        }
        let uniform = split_depths(0.0, 100.0, 4, 0.0);
        assert_eq!(uniform, [25.0, 50.0, 75.0, 100.0]);
        let log = split_depths(1.0, 1000.0, 3, 1.0);
        assert!((log[0] - 10.0).abs() < 1e-3 && (log[1] - 100.0).abs() < 1e-2);
    }

    #[test]
    fn every_slice_lies_inside_its_cascade() {
        let settings = ShadowCascades::default();
        let cam = camera([3.0, 2.0, 7.0], 0.7, -0.3);
        let eye = [3.0, 2.0, 7.0];
        let f = fit(&settings, &cam, eye, &light()).unwrap();
        assert_eq!(f.count, 4);
        let (n, fa) = frustum(&cam).unwrap();
        let fwd = f.forward.map(f64::from);
        let e = eye.map(f64::from);
        let mut start = f64::from(f.near);
        for i in 0..4 {
            let end = f64::from(f.splits[i]);
            for k in 0..4 {
                let (da, db) = (dot(sub(n[k], e), fwd), dot(sub(fa[k], e), fwd));
                for s in [start, end] {
                    let p = lerp(n[k], fa[k], (s - da) / (db - da)).map(|c| c as f32);
                    let q = apply(&f.matrices[i], p);
                    assert!(q[0].abs() <= 1.0 && q[1].abs() <= 1.0, "{i} {q:?}");
                    assert!((0.0..=1.0).contains(&q[2]), "{i} {q:?}");
                }
            }
            start = end - f64::from(settings.blend) * (end - start);
        }
        // Earlier cascades are finer.
        assert!(f.texel.windows(2).all(|w| w[0] < w[1]), "{:?}", f.texel);
    }

    #[test]
    fn turning_the_camera_never_resizes_a_cascade() {
        let settings = ShadowCascades::default();
        let eye = [1.0, 1.7, -4.0];
        let reference = fit(&settings, &camera(eye, 0.0, -0.2), eye, &light()).unwrap();
        for step in 1..24 {
            let yaw = step as f32 * 0.261;
            let f = fit(&settings, &camera(eye, yaw, -0.2), eye, &light()).unwrap();
            assert_eq!(f.texel, reference.texel, "yaw {yaw}");
        }
    }

    #[test]
    fn moving_the_camera_shifts_cascades_by_whole_texels() {
        let settings = ShadowCascades::default();
        let base = [0.0f32, 1.7, 0.0];
        let reference = fit(&settings, &camera(base, 0.3, -0.25), base, &light()).unwrap();
        for step in 0..40 {
            let eye = [
                base[0] + step as f32 * 0.0137,
                1.7,
                base[2] - step as f32 * 0.009,
            ];
            let f = fit(&settings, &camera(eye, 0.3, -0.25), eye, &light()).unwrap();
            for i in 0..f.count {
                assert_eq!(f.texel[i], reference.texel[i]);
                for axis in 0..2 {
                    let texels = f.centres[i][axis] / f.texel[i];
                    assert!((texels - texels.round()).abs() < 1e-3, "{i} {texels}");
                }
                // The world point mapped to the cascade origin moves only by
                // whole texels, so every texel keeps covering the same area.
                let shift = (f.matrices[i][12] - reference.matrices[i][12])
                    * settings.resolution as f32
                    * 0.5;
                assert!((shift - shift.round()).abs() < 2e-2, "{i} {shift}");
            }
        }
    }

    #[test]
    fn degenerate_inputs_produce_no_cascades() {
        let settings = ShadowCascades::default();
        let eye = [0.0, 1.0, 0.0];
        assert!(fit(&settings, &[0.0; 16], eye, &light()).is_none());
        let mut empty = light();
        empty.lo = [f32::INFINITY; 3];
        empty.hi = [f32::NEG_INFINITY; 3];
        assert!(fit(&settings, &camera(eye, 0.0, 0.0), eye, &empty).is_none());
        let bytes = uniform_bytes(None, None, eye, (0, 0, 0, false));
        assert!(bytes.iter().all(|&b| b == 0));
    }

    #[test]
    fn uniform_layout_matches_the_shader_block() {
        let settings = ShadowCascades::default();
        let eye = [0.0, 1.0, 0.0];
        let f = fit(&settings, &camera(eye, 0.0, 0.0), eye, &light()).unwrap();
        let bytes = uniform_bytes(Some(&settings), Some(&f), eye, (640, 480, 640, true));
        let at = |offset: usize| f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        assert_eq!(at(0), f.matrices[0][0]);
        assert_eq!(at(256), f.splits[0]);
        assert_eq!(at(272), f.texel[0]);
        assert_eq!(at(300), 4.0);
        assert_eq!(at(316), settings.blend);
        assert_eq!(at(328), 2048.0);
        assert_eq!(at(348), 1.0);
        assert_eq!(at(352), 640.0);
        let src = include_str!("shaders/mesh/light.wgsl");
        assert!(src.contains("struct Cascades"));
    }
}
