//! Opt-in GGX materials and orthographic shadow projection.
use crate::{MeshDraw, MeshError, TextureColorSpace, TextureData};
use std::sync::Arc;
#[path = "radiosity.rs"]
mod radiosity;
#[path = "scans.rs"]
pub(crate) mod scans;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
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
            self.pattern as u8 as f32,
        ]
    }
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
    light: [f32; 3],
) -> Result<[f32; 16], MeshError> {
    let LightFrame { axes, lo, hi } = light_frame(draws, materials, light)?;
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

/// Light-space basis (X, Y, towards the light) and the extent of every
/// shadow-casting draw along each axis.
pub(crate) struct LightFrame {
    pub axes: [[f32; 3]; 3],
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

pub(crate) fn light_frame(
    draws: &[MeshDraw],
    materials: &[Option<PbrMaterial>],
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
    for (draw, mat) in draws.iter().zip(materials) {
        if mat.is_none_or(|m| m.pattern == SurfacePattern::Sky) {
            continue;
        }
        let b = crate::frustum::animated_bounds(draw, *mat)?;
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

    #[allow(clippy::too_many_arguments)]
    pub fn create(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &wgpu::RenderPipeline,
        inputs: (
            &wgpu::Buffer,
            &wgpu::TextureView,
            &crate::sky::gpu::SkyTables,
        ),
        source: Option<Arc<TextureData>>,
        detail: Option<Arc<TextureData>>,
        shadows: bool,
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
        let (width, height, rgba, space) = source
            .as_ref()
            .map_or((1, 1, &[255u8; 4][..], TextureColorSpace::Linear), |t| {
                (t.width(), t.height(), t.rgba8(), t.color_space())
            });
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let image = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Surface albedo"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: match space {
                TextureColorSpace::Linear => wgpu::TextureFormat::Rgba8Unorm,
                TextureColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            },
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        queue.write_texture(
            image.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            size,
        );
        let (w, h, bytes) = detail
            .as_ref()
            .map_or((1, 1, &[128u8, 128, 255, 255][..]), |t| {
                (t.width(), t.height(), t.rgba8())
            });
        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let relief = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Linear normal XY and roughness"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        queue.write_texture(
            relief.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            extent,
        );
        let relief_view = relief.create_view(&Default::default());
        let view = image.create_view(&Default::default());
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
            size: wgpu::Extent3d {
                width: 128,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let water_view = water.create_view(&Default::default());
        let transport = radiosity::Transport::new(device, inputs.0, &depth, &flux, side);
        let parts = Parts {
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
            shadows,
        }
    }
}

/// Resources of the shared material bind group, kept to rebuild it.
struct Parts {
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
                entry(12, cascades.uniforms.as_entire_binding()),
                entry(13, TextureView(&cascades.array)),
                entry(14, Sampler(&cascades.compare)),
                entry(15, cascades.contact.as_entire_binding()),
            ],
        })
    }
}
