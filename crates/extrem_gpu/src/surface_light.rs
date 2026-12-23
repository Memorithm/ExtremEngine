//! Opt-in GGX materials and orthographic shadow projection.
use crate::{MeshDraw, MeshError, TextureColorSpace, TextureData};
use std::sync::Arc;
#[path = "radiosity.rs"]
mod radiosity;
#[path = "scans.rs"]
pub(crate) mod scans;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfacePattern {
    Plain,
    Wood,
    Tile,
    Stone,
    Water,
    Image,
    Pool,
    Sky,
    Foliage,
    Procedural(u8),
}

pub const PROCEDURAL_SLOTS: usize = 8;
pub const PROCEDURAL_EDGE: u32 = 128;

#[derive(Clone)]
pub struct ProceduralMaps {
    pub albedo: Arc<TextureData>,
    /// Linear tangent normal XY, roughness and metallic.
    pub detail: Arc<TextureData>,
}

impl SurfacePattern {
    fn code(self) -> f32 {
        match self {
            Self::Plain => 0.,
            Self::Wood => 1.,
            Self::Tile => 2.,
            Self::Stone => 3.,
            Self::Water => 4.,
            Self::Image => 5.,
            Self::Pool => 6.,
            Self::Sky => 7.,
            Self::Foliage => 8.,
            Self::Procedural(index) => 9. + f32::from(index),
        }
    }
}

impl ProceduralMaps {
    fn validate(&self) -> Result<(), MeshError> {
        if self.albedo.color_space() != TextureColorSpace::Srgb
            || self.detail.color_space() != TextureColorSpace::Linear
            || [&self.albedo, &self.detail]
                .iter()
                .any(|map| map.width() != PROCEDURAL_EDGE || map.height() != PROCEDURAL_EDGE)
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PbrMaterial {
    pub roughness: f32,
    pub metallic: f32,
    pub repeat: f32,
    pub pattern: SurfacePattern,
}

impl PbrMaterial {
    pub fn validate(self) -> Result<(), MeshError> {
        if !(0.08..=1.0).contains(&self.roughness)
            || !(0.0..=1.0).contains(&self.metallic)
            || !(0.1..=12.0).contains(&self.repeat)
            || matches!(self.pattern, SurfacePattern::Procedural(slot) if usize::from(slot) >= PROCEDURAL_SLOTS)
        {
            return Err(MeshError::InvalidColor);
        }
        Ok(())
    }
    pub(crate) fn packed(self) -> [f32; 4] {
        [
            self.repeat,
            self.roughness,
            self.metallic,
            self.pattern.code(),
        ]
    }
}

const TILE: u32 = PROCEDURAL_EDGE + 2;

#[derive(Clone, Copy)]
struct Atlas<'a> {
    legacy: Option<&'a TextureData>,
    lanes: &'a [Option<ProceduralMaps>; PROCEDURAL_SLOTS],
}

impl Atlas<'_> {
    fn legacy_size(self) -> [u32; 2] {
        self.legacy
            .map_or([1; 2], |map| [map.width(), map.height()])
    }

    fn extent(self) -> Result<[u32; 2], MeshError> {
        let [w, h] = self.legacy_size();
        if self.lanes.iter().all(Option::is_none) {
            return Ok([w, h]);
        }
        let width = w.checked_add(2).ok_or(MeshError::InvalidColor)?;
        let height = h.checked_add(2 + TILE).ok_or(MeshError::InvalidColor)?;
        Ok([width.max(TILE * PROCEDURAL_SLOTS as u32), height])
    }

    fn create(self, device: &wgpu::Device, queue: &wgpu::Queue, detail: bool) -> wgpu::TextureView {
        let [width, height] = self.extent().expect("checked texture dimensions");
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Surface material atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if detail
                || self
                    .legacy
                    .is_some_and(|map| map.color_space() == TextureColorSpace::Linear)
            {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                wgpu::TextureFormat::Rgba8UnormSrgb
            },
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let write = |x, y, width, height, bytes: &[u8]| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        };
        let [w, h] = self.legacy_size();
        let fallback = if detail { [128, 128, 255, 0] } else { [255; 4] };
        let legacy = self.legacy.map_or(fallback.as_slice(), TextureData::rgba8);
        if self.lanes.iter().all(Option::is_none) {
            write(0, 0, w, h, legacy);
        } else {
            // A wrapped one-texel border preserves the old linear Repeat sampler
            // and keeps filtering out of adjacent materials at every seam.
            write(0, 0, w + 2, h + 2, &wrapped_border(legacy, w, h));
            for (index, slot) in self.lanes.iter().enumerate() {
                let neutral;
                let rgba = match slot {
                    Some(slot) if detail => slot.detail.rgba8(),
                    Some(slot) => slot.albedo.rgba8(),
                    None => {
                        neutral = fallback.repeat((PROCEDURAL_EDGE * PROCEDURAL_EDGE) as usize);
                        &neutral
                    }
                };
                write(
                    index as u32 * TILE,
                    h + 2,
                    TILE,
                    TILE,
                    &wrapped_border(rgba, PROCEDURAL_EDGE, PROCEDURAL_EDGE),
                );
            }
        }
        texture.create_view(&Default::default())
    }
}

fn wrapped_border(bytes: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut tile = Vec::with_capacity(((w + 2) * (h + 2) * 4) as usize);
    for row in 0..h + 2 {
        let y = (row + h - 1) % h;
        let source = &bytes[(4 * y * w) as usize..(4 * (y + 1) * w) as usize];
        tile.extend_from_slice(&source[source.len() - 4..]);
        tile.extend_from_slice(source);
        tile.extend_from_slice(&source[..4]);
    }
    tile
}

fn atlas_bindings(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: Option<&TextureData>,
    detail: Option<&TextureData>,
    lanes: &[Option<ProceduralMaps>; PROCEDURAL_SLOTS],
) -> (wgpu::TextureView, wgpu::TextureView, wgpu::Buffer) {
    use wgpu::util::DeviceExt;
    let albedo = Atlas {
        legacy: source,
        lanes,
    };
    let relief = Atlas {
        legacy: detail,
        lanes,
    };
    let [aw, ah] = albedo.legacy_size();
    let [rw, rh] = relief.legacy_size();
    let bytes: Vec<u8> = [
        aw,
        ah,
        rw,
        rh,
        u32::from(lanes.iter().any(Option::is_some)),
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let layout = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Surface atlas dimensions"),
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    (
        albedo.create(device, queue, false),
        relief.create(device, queue, true),
        layout,
    )
}

pub(crate) fn validate_atlas(
    device: &wgpu::Device,
    source: Option<&TextureData>,
    detail: Option<&TextureData>,
    lanes: &[Option<ProceduralMaps>; PROCEDURAL_SLOTS],
) -> Result<(), MeshError> {
    if source.is_some_and(|map| map.color_space() == TextureColorSpace::Linear)
        && lanes.iter().any(Option::is_some)
    {
        return Err(MeshError::InvalidColor);
    }
    for map in lanes.iter().flatten() {
        map.validate()?;
    }
    let limit = device.limits().max_texture_dimension_2d;
    for legacy in [source, detail] {
        let [w, h] = (Atlas { legacy, lanes }).extent()?;
        crate::mesh_data::validate_extent(w, h, limit)?;
    }
    Ok(())
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = dot(v, v).sqrt();
    v.map(|c| c / n)
}

// Fit in light space, independent of the camera. Include off-screen casters.
pub(crate) fn projection(
    draws: &[MeshDraw],
    materials: &[Option<PbrMaterial>],
    extra: Option<crate::frustum::Aabb>,
    light: [f32; 3],
) -> Result<[f32; 16], MeshError> {
    let LightFrame { axes, lo, hi } = light_frame(draws, materials, extra, light)?;
    let mut m = [0.; 16];
    for i in 0..3 {
        let span = (hi[i] - lo[i]).max(0.1) * 1.04;
        let scale = if i == 2 { -1. / span } else { 2. / span };
        for j in 0..3 {
            m[j * 4 + i] = axes[i][j] * scale;
        }
        m[12 + i] = (if i == 2 { 0.5 } else { 0.0 }) - (lo[i] + hi[i]) * 0.5 * scale;
    }
    m[15] = 1.;
    crate::validate_matrix(&m)?;
    Ok(m)
}

/// Extent of the water displacement map.
pub(crate) const WATER_EXTENT: wgpu::Extent3d = wgpu::Extent3d {
    width: 128,
    height: 64,
    depth_or_array_layers: 1,
};

/// Light-space basis (X, Y, towards the light) and the extent of every
/// shadow-casting draw, and of `extra` bounds (heightmap terrain), along each axis.
pub(crate) struct LightFrame {
    pub axes: [[f32; 3]; 3],
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

pub(crate) fn light_frame(
    draws: &[MeshDraw],
    materials: &[Option<PbrMaterial>],
    extra: Option<crate::frustum::Aabb>,
    light: [f32; 3],
) -> Result<LightFrame, MeshError> {
    let z = unit(light);
    let up = if z[1].abs() > 0.95 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let x = unit(cross(up, z));
    let axes = [x, cross(z, x), z];
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let drawn = draws
        .iter()
        .zip(materials)
        .filter(|(_, mat)| !mat.is_none_or(|m| m.pattern == SurfacePattern::Sky))
        .map(|(draw, mat)| crate::frustum::animated_bounds(draw, *mat));
    for b in drawn.chain(extra.map(Ok)) {
        let b = b?;
        for (i, &axis) in axes.iter().enumerate() {
            let lower = std::array::from_fn(|j| if axis[j] < 0.0 { b.max[j] } else { b.min[j] });
            let upper = std::array::from_fn(|j| if axis[j] < 0.0 { b.min[j] } else { b.max[j] });
            lo[i] = lo[i].min(dot(axis, lower));
            hi[i] = hi[i].max(dot(axis, upper));
        }
    }
    Ok(LightFrame { axes, lo, hi })
}

pub(crate) struct Maps {
    pub transport: radiosity::Transport,
    parts: Parts,
    pub group: wgpu::BindGroup,
    pub depth: wgpu::TextureView,
    pub flux: wgpu::TextureView,
    pub detail: Option<Arc<TextureData>>,
    pub water: wgpu::Texture,
    pub source: Option<Arc<TextureData>>,
    pub procedural: [Option<ProceduralMaps>; PROCEDURAL_SLOTS],
    pub shadows: bool,
}
impl Maps {
    /// Rebuilds the bind group after the cascade resources changed.
    pub fn rebind(
        &mut self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        cascades: &crate::cascades::CascadeMaps,
    ) {
        self.group = self.parts.bind(device, pipeline, cascades);
    }

    /// Binds another probe grid; the caller rebuilds the group with `rebind`.
    pub fn set_probe_grid(&mut self, storage: &wgpu::Buffer) {
        self.parts.probe_grid = storage.clone();
    }

    /// Group 1 entries of the probe capture pass.
    pub fn capture_entries<'a>(
        &'a self,
        cascades: &'a crate::cascades::CascadeMaps,
    ) -> [wgpu::BindGroupEntry<'a>; 11] {
        use wgpu::BindingResource::{Sampler, TextureView};
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let p = &self.parts;
        [
            entry(0, TextureView(&p.depth)),
            entry(1, TextureView(&p.albedo)),
            entry(2, Sampler(&p.sampler)),
            entry(3, TextureView(&p.water)),
            entry(6, TextureView(&p.measured)),
            entry(13, TextureView(&cascades.array)),
            entry(14, Sampler(&cascades.compare)),
            entry(16, cascades.local_uniform.as_entire_binding()),
            entry(17, p.atlas_layout.as_entire_binding()),
            entry(20, p.ibl_uniforms.as_entire_binding()),
            entry(23, p.probe_grid.as_entire_binding()),
        ]
    }

    /// Group 1 entries of the imported surfaces: shadows, environment, probes.
    pub fn imported_entries<'a>(
        &'a self,
        cascades: &'a crate::cascades::CascadeMaps,
    ) -> [wgpu::BindGroupEntry<'a>; 10] {
        use wgpu::BindingResource::{Sampler, TextureView};
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let p = &self.parts;
        [
            entry(0, TextureView(&p.depth)),
            entry(12, cascades.uniforms.as_entire_binding()),
            entry(13, TextureView(&cascades.array)),
            entry(14, Sampler(&cascades.compare)),
            entry(15, cascades.contact.as_entire_binding()),
            entry(16, cascades.local_uniform.as_entire_binding()),
            entry(20, p.ibl_uniforms.as_entire_binding()),
            entry(21, TextureView(&p.ibl_cube)),
            entry(22, Sampler(&p.ibl_sampler)),
            entry(23, p.probe_grid.as_entire_binding()),
        ]
    }

    /// Group 1 entries of the probe integration pass.
    pub fn sky_entries(&self) -> [wgpu::BindGroupEntry<'_>; 6] {
        use wgpu::BindingResource::{Sampler, TextureView};
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let p = &self.parts;
        [
            entry(8, TextureView(&p.sky_view)),
            entry(10, p.sky_uniforms.as_entire_binding()),
            entry(11, Sampler(&p.sky_sampler)),
            entry(20, p.ibl_uniforms.as_entire_binding()),
            entry(21, TextureView(&p.ibl_cube)),
            entry(22, Sampler(&p.ibl_sampler)),
        ]
    }

    pub fn set_procedural(
        &mut self,
        context: &crate::GpuContext,
        maps: &[Option<ProceduralMaps>; PROCEDURAL_SLOTS],
        pipeline: &wgpu::RenderPipeline,
        cascades: &crate::cascades::CascadeMaps,
    ) -> Result<(), MeshError> {
        let device = context.device();
        validate_atlas(device, self.source.as_deref(), self.detail.as_deref(), maps)?;
        let scope = crate::mesh_safety::GpuScopes::new(device);
        let mut parts = self.parts.clone();
        (parts.albedo, parts.relief, parts.atlas_layout) = atlas_bindings(
            device,
            context.queue(),
            self.source.as_deref(),
            self.detail.as_deref(),
            maps,
        );
        let group = parts.bind(device, pipeline, cascades);
        scope.check()?;
        self.parts = parts;
        self.group = group;
        self.procedural = maps.clone();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &wgpu::RenderPipeline,
        inputs: (
            &wgpu::Buffer,
            &wgpu::TextureView,
            &crate::sky::gpu::SkyTables,
            &crate::ibl::gpu::IblResources,
            &wgpu::Buffer,
        ),
        source: Option<Arc<TextureData>>,
        detail: Option<Arc<TextureData>>,
        shadows: bool,
        procedural: [Option<ProceduralMaps>; PROCEDURAL_SLOTS],
        cascades: &crate::cascades::CascadeMaps,
    ) -> Self {
        let side = if shadows { 1536 } else { 1 };
        let depth = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Sun depth"),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let flux = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Sun diffuse radiance and compressed normal"),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let (view, relief_view, atlas_layout) = atlas_bindings(
            device,
            queue,
            source.as_deref(),
            detail.as_deref(),
            &procedural,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let water = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Water displacement and slope"),
            size: WATER_EXTENT,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            // Copied out as the previous heights of the geometry prepass.
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let water_view = water.create_view(&Default::default());
        let transport = radiosity::Transport::new(device, inputs.0, &depth, &flux, side);
        let parts = Parts {
            atlas_layout,
            measured: inputs.1.clone(),
            transport: transport.view.clone(),
            flux: flux.clone(),
            relief: relief_view,
            water: water_view,
            depth: depth.clone(),
            albedo: view,
            sampler,
            sky_view: inputs.2.view.clone(),
            sky_aerial: inputs.2.aerial.clone(),
            sky_uniforms: inputs.2.uniforms.clone(),
            sky_sampler: inputs.2.sampler.clone(),
            ibl_uniforms: inputs.3.uniforms.clone(),
            ibl_cube: inputs.3.cube.clone(),
            ibl_sampler: inputs.3.sampler.clone(),
            probe_grid: inputs.4.clone(),
        };
        let group = parts.bind(device, pipeline, cascades);
        Self {
            transport,
            parts,
            depth,
            flux,
            detail,
            group,
            water,
            source,
            procedural,
            shadows,
        }
    }
}

/// Resources of the shared material bind group, kept to rebuild it.
#[derive(Clone)]
struct Parts {
    atlas_layout: wgpu::Buffer,
    measured: wgpu::TextureView,
    transport: wgpu::TextureView,
    flux: wgpu::TextureView,
    relief: wgpu::TextureView,
    water: wgpu::TextureView,
    depth: wgpu::TextureView,
    albedo: wgpu::TextureView,
    sampler: wgpu::Sampler,
    sky_view: wgpu::TextureView,
    sky_aerial: wgpu::TextureView,
    sky_uniforms: wgpu::Buffer,
    sky_sampler: wgpu::Sampler,
    ibl_uniforms: wgpu::Buffer,
    ibl_cube: wgpu::TextureView,
    ibl_sampler: wgpu::Sampler,
    probe_grid: wgpu::Buffer,
}

impl Parts {
    fn bind(
        &self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        cascades: &crate::cascades::CascadeMaps,
    ) -> wgpu::BindGroup {
        use wgpu::BindingResource::{Sampler, TextureView};
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Surface maps"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                entry(6, TextureView(&self.measured)),
                entry(7, TextureView(&self.transport)),
                entry(4, TextureView(&self.flux)),
                entry(5, TextureView(&self.relief)),
                entry(3, TextureView(&self.water)),
                entry(0, TextureView(&self.depth)),
                entry(1, TextureView(&self.albedo)),
                entry(2, Sampler(&self.sampler)),
                entry(8, TextureView(&self.sky_view)),
                entry(9, TextureView(&self.sky_aerial)),
                entry(10, self.sky_uniforms.as_entire_binding()),
                entry(11, Sampler(&self.sky_sampler)),
                entry(20, self.ibl_uniforms.as_entire_binding()),
                entry(21, TextureView(&self.ibl_cube)),
                entry(22, Sampler(&self.ibl_sampler)),
                entry(23, self.probe_grid.as_entire_binding()),
                entry(12, cascades.uniforms.as_entire_binding()),
                entry(13, TextureView(&cascades.array)),
                entry(14, Sampler(&cascades.compare)),
                entry(15, cascades.contact.as_entire_binding()),
                entry(16, cascades.local_uniform.as_entire_binding()),
                entry(17, self.atlas_layout.as_entire_binding()),
            ],
        })
    }
}

#[cfg(test)]
mod atlas_tests {
    use super::*;

    #[test]
    fn procedural_atlas_gutters_repeat_both_axes_without_adjacent_materials() {
        let rgba = [[11; 4], [22; 4], [33; 4], [44; 4]];
        let bordered = wrapped_border(rgba.as_flattened(), 2, 2);
        let check: Vec<_> = bordered.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(
            check,
            [
                44, 33, 44, 33, 22, 11, 22, 11, 44, 33, 44, 33, 22, 11, 22, 11
            ]
        );
        let neutral = std::array::from_fn(|_| None);
        assert_eq!(
            Atlas {
                legacy: None,
                lanes: &neutral
            }
            .extent()
            .unwrap(),
            [1, 1]
        );
    }
}
