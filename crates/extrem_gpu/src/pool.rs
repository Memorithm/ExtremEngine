//! One overhead colour and depth map of the solids beneath a horizontal pool.
//! It is independent of the screen and also sees objects outside the main frustum.
use super::{DEPTH_FORMAT, FRAME_UNIFORM_BYTES};

#[derive(Clone, Copy)]
pub(super) struct Projection {
    pub matrix: [f32; 16],
    pub size: (u32, u32),
    pub bounds: [f32; 4],
}
impl Projection {
    pub fn from_model(m: &[f32; 16]) -> Option<Self> {
        // Studio supplies an unrotated unit XZ grid, centred at model translation.
        let (w, h) = (m[0], m[10]);
        if ![w, h].iter().all(|n| (0.25..=100.).contains(n))
            || [m[1], m[2], m[8], m[9]].iter().any(|&v| v != 0.)
        {
            return None;
        }
        let (x, z) = (m[12], m[14]);
        // Depth zero is 10 cm above the mean, allowing all 9 cm wave crests.
        // Screen Y increases downwards, as does texture V along world +Z.
        let matrix = [
            2. / w,
            0.,
            0.,
            0.,
            0.,
            0.,
            -1. / 16.,
            0.,
            0.,
            -2. / h,
            0.,
            0.,
            -2. * x / w,
            2. * z / h,
            (m[13] + 0.1) / 16.,
            1.,
        ];
        let pixels = |n: f32| (n * 128.).ceil().clamp(64., 1024.) as u32;
        Some(Self {
            matrix,
            size: (pixels(w), pixels(h)),
            bounds: [x, z, 1. / w, 1. / h],
        })
    }
}

pub(super) struct Map {
    size: (u32, u32),
    pub color: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub group: wgpu::BindGroup,
}
impl Map {
    fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Self {
        let attachment = |format, label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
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
                .create_view(&Default::default())
        };
        let color = attachment(format, "Submerged colour");
        let depth = attachment(DEPTH_FORMAT, "Submerged depth");
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Pool bed"),
            layout: &pipeline.get_bind_group_layout(3),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth),
                },
            ],
        });
        Self {
            size,
            color,
            depth,
            group,
        }
    }
}
pub(super) struct Optics {
    pub camera: wgpu::Buffer,
    pub bind: wgpu::BindGroup,
    pub blank: Map,
    pub current: Option<Map>,
    pub enabled: bool,
    pub foam: bool,
    pub turbidity: f32,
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
        label: Some("Pool bed frame"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &crate::light_clusters::frame_group(camera, clusters, media, visibility),
    })
}
impl Optics {
    pub fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        format: wgpu::TextureFormat,
        clusters: &crate::light_clusters::Clusters,
        media: &crate::volumetric::gpu::MediaResources,
        visibility: &wgpu::Buffer,
    ) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Pool bed camera"),
            size: FRAME_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = frame_bind(device, pipeline, &camera, clusters, media, visibility);
        Self {
            camera,
            bind,
            blank: Map::new(device, pipeline, format, (1, 1)),
            current: None,
            enabled: true,
            foam: true,
            turbidity: 0.2,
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
        projection: Projection,
    ) {
        if self
            .current
            .as_ref()
            .is_none_or(|t| t.size != projection.size)
        {
            self.current = Some(Map::new(device, pipeline, format, projection.size));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_pool_uv_depth_and_bounded_allocation() {
        let mut m = super::super::IDENTITY;
        m[0] = 100.;
        m[10] = 0.25;
        m[12] = -2.;
        m[13] = 3.;
        m[14] = 2.;
        let p = Projection::from_model(&m).unwrap();
        assert_eq!(p.size, (1024, 64));
        assert_eq!(p.bounds, [-2., 2., 0.01, 4.]);
        let a = p.matrix;
        for (x, z, target) in [(-52., 1.875, [-1., 1.]), (48., 2.125, [1., -1.])] {
            assert!((a[0] * x + a[12] - target[0]).abs() < 1e-6);
            assert!((a[9] * z + a[13] - target[1]).abs() < 1e-6);
        }
        assert!(((a[6] * 2.5 + a[14]) * 16. - 0.1 - 0.5).abs() < 1e-5);
        m[0] = f32::NAN;
        assert!(Projection::from_model(&m).is_none());
        m[0] = 1.;
        m[1] = 0.1;
        assert!(Projection::from_model(&m).is_none());
    }
}
