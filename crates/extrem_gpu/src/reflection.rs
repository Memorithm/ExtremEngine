//! Retained planar reflection and volume resources. The reflection pass
//! binds a separate placeholder so it can never sample its own attachment.
use super::{DEPTH_FORMAT, FRAME_UNIFORM_BYTES, target};
pub(super) const FILM: wgpu::Extent3d = wgpu::Extent3d {
    width: 128,
    height: 128,
    depth_or_array_layers: 1,
};
pub(super) const REACTOR: wgpu::Extent3d = wgpu::Extent3d {
    width: 36,
    height: 52,
    depth_or_array_layers: 36,
};
pub(super) const VOLUME: wgpu::Extent3d = wgpu::Extent3d {
    width: 96,
    height: 80,
    depth_or_array_layers: 64,
};

pub(super) struct Target {
    pub size: (u32, u32),
    pub view: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub group: wgpu::BindGroup,
}
pub(super) struct Mirror {
    pub camera: wgpu::Buffer,
    pub bind: wgpu::BindGroup,
    pub blank: Target,
    pub current: Option<Target>,
    pub reactor: wgpu::Texture,
    pub volume: wgpu::Texture,
    pub film: wgpu::Buffer,
    pub mapping: Option<[f32; 3]>,
    pub active: bool,
    pub wet: f32,
    pub enabled: bool,
}
impl Target {
    fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        volume: &wgpu::Texture,
        film: &wgpu::Buffer,
        reactor: &wgpu::Texture,
    ) -> Self {
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Pool reflection"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let depth =
            target(device, size.0, size.1, DEPTH_FORMAT, false).create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let field = volume.create_view(&Default::default());
        let reaction = reactor.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Environment textures"),
            layout: &pipeline.get_bind_group_layout(2),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&field),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: film.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&reaction),
                },
            ],
        });
        Self {
            size,
            view,
            depth,
            group,
        }
    }
}
fn frame_bind(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    camera: &wgpu::Buffer,
    clusters: &crate::light_clusters::Clusters,
    media: &crate::volumetric::gpu::MediaResources,
    visibility: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Reflected frame"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &crate::light_clusters::frame_group(camera, clusters, media, visibility),
    })
}
impl Mirror {
    pub fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        format: wgpu::TextureFormat,
        clusters: &crate::light_clusters::Clusters,
        media: &crate::volumetric::gpu::MediaResources,
        visibility: &wgpu::Buffer,
    ) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Reflected camera"),
            size: FRAME_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = frame_bind(device, pipeline, &camera, clusters, media, visibility);
        let volume = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gas density and heat"),
            size: VOLUME,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // RGBA8 texels packed in words: read with exact loads, never filtered.
        let film = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Rain height, film depth and ripple age"),
            size: u64::from(FILM.width * FILM.height * 4),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let reactor = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gas heat, reaction, solid heat, vapour"),
            size: REACTOR,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let blank = Target::new(device, pipeline, format, (1, 1), &volume, &film, &reactor);
        Self {
            camera,
            bind,
            blank,
            reactor,
            current: None,
            volume,
            film,
            mapping: None,
            active: false,
            wet: 0.,
            enabled: true,
        }
    }
    /// Rebuilds the frame group after the participating media changed.
    pub fn rebind(
        &mut self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        clusters: &crate::light_clusters::Clusters,
        media: &crate::volumetric::gpu::MediaResources,
        visibility: &wgpu::Buffer,
    ) {
        self.bind = frame_bind(device, pipeline, &self.camera, clusters, media, visibility);
    }
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        format: wgpu::TextureFormat,
        extent: (u32, u32),
    ) {
        let size = (extent.0.div_ceil(2), extent.1.div_ceil(2));
        if self.current.as_ref().is_none_or(|t| t.size != size) {
            self.current = Some(Target::new(
                device,
                pipeline,
                format,
                size,
                &self.volume,
                &self.film,
                &self.reactor,
            ));
        }
    }
}

/// Postmultiply a column-major view-projection by y' = 2h - y.
pub(super) fn reflect(mut vp: [f32; 16], h: f32) -> [f32; 16] {
    for i in 0..4 {
        vp[12 + i] += 2. * h * vp[4 + i];
        vp[4 + i] = -vp[4 + i];
    }
    vp
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plane_fixed_and_reflection_involutive() {
        let m = std::array::from_fn(|i| i as f32 - 5.);
        let h = 2.5;
        let r = reflect(m, h);
        for i in 0..4 {
            assert_eq!(r[12 + i] + h * r[4 + i], m[12 + i] + h * m[4 + i]);
            assert_eq!(
                r[12 + i] + (h + 1.) * r[4 + i],
                m[12 + i] + (h - 1.) * m[4 + i]
            );
        }
        assert_eq!(reflect(r, h), m);
    }
}
