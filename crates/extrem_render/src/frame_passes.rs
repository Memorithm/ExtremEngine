//! Backend-neutral pass plan for one lit mesh frame.
//!
//! A frame is described as a fixed catalogue of passes, each declaring the
//! frame resources it reads and writes. Dependencies are derived from those
//! declarations and ordered by [`RenderGraph`], so a backend only encodes the
//! passes it is handed, in the order it is handed them.
use crate::{RenderGraph, RenderGraphError, RenderPassId};

/// One stage of a lit mesh frame, in canonical catalogue order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FramePass {
    /// Local lights binned into the main camera's view clusters.
    LightClusters,
    /// Depth tiles of the shadowed local lights in one atlas layer.
    LocalShadows,
    /// Depth and reflected flux seen from the directional light.
    SunShadow,
    /// One diffuse bounce gathered from the sun flux.
    LightTransport,
    /// Radiance and distance captured around some probes of the global
    /// illumination grid, then integrated into it.
    IrradianceProbes,
    /// Scene seen from the camera mirrored about a horizontal pool.
    PoolReflection,
    /// Surfaces below a horizontal pool seen from above its bed.
    SubmergedSurfaces,
    /// Main-camera depth, normals, base colour and screen motion.
    GeometryPrepass,
    /// Ambient visibility of the main camera, from the geometry buffer.
    AmbientOcclusion,
    /// Clouds marched for the main camera.
    CloudView,
    /// Fog froxels of the main camera, lit by the sun and the local lights.
    FogVolume,
    /// Main-camera shaded opaque meshes and their layered effects.
    Opaque,
    /// Specular radiance found on screen, replacing the environment's in the
    /// shaded main view, followed by its blended layers.
    ScreenReflections,
    /// Temporal accumulation of jittered scene colour, reprojected by the
    /// geometry buffer's motion, reconstructed at the output resolution.
    TemporalResolve,
    /// Photographic development of the shaded scene (focus, exposure).
    Lens,
    /// Diagnostic annotations drawn after the lens, kept sharp.
    Annotations,
}

impl FramePass {
    /// Every pass in canonical order.
    pub const ALL: [FramePass; 16] = [
        FramePass::LightClusters,
        FramePass::LocalShadows,
        FramePass::SunShadow,
        FramePass::LightTransport,
        FramePass::IrradianceProbes,
        FramePass::PoolReflection,
        FramePass::SubmergedSurfaces,
        FramePass::GeometryPrepass,
        FramePass::AmbientOcclusion,
        FramePass::CloudView,
        FramePass::FogVolume,
        FramePass::Opaque,
        FramePass::ScreenReflections,
        FramePass::TemporalResolve,
        FramePass::Lens,
        FramePass::Annotations,
    ];

    /// Stable label for diagnostics.
    pub fn name(self) -> &'static str {
        match self {
            FramePass::LightClusters => "light clusters",
            FramePass::SunShadow => "sun shadow",
            FramePass::LocalShadows => "local shadows",
            FramePass::LightTransport => "light transport",
            FramePass::IrradianceProbes => "irradiance probes",
            FramePass::PoolReflection => "pool reflection",
            FramePass::SubmergedSurfaces => "submerged surfaces",
            FramePass::GeometryPrepass => "geometry prepass",
            FramePass::AmbientOcclusion => "ambient occlusion",
            FramePass::CloudView => "cloud view",
            FramePass::FogVolume => "fog volume",
            FramePass::Opaque => "opaque",
            FramePass::ScreenReflections => "screen reflections",
            FramePass::TemporalResolve => "temporal resolve",
            FramePass::Lens => "lens",
            FramePass::Annotations => "annotations",
        }
    }

    /// Frame resources sampled or loaded by this pass.
    pub fn reads(self) -> &'static [FrameResource] {
        use FrameResource as R;
        match self {
            FramePass::LightClusters
            | FramePass::LocalShadows
            | FramePass::SunShadow
            | FramePass::CloudView
            | FramePass::GeometryPrepass => &[],
            FramePass::FogVolume => &[R::LightClusters, R::LocalShadowAtlas, R::SunDepth],
            FramePass::LightTransport => &[R::SunDepth, R::SunFlux],
            FramePass::IrradianceProbes => &[R::LightClusters, R::LocalShadowAtlas, R::SunDepth],
            FramePass::PoolReflection | FramePass::SubmergedSurfaces => &[
                R::LightClusters,
                R::LocalShadowAtlas,
                R::SunDepth,
                R::SunFlux,
                R::Bounce,
                R::ProbeGrid,
            ],
            FramePass::AmbientOcclusion => &[R::GeometryBuffer],
            FramePass::Opaque => &[
                R::Occlusion,
                R::LightClusters,
                R::LocalShadowAtlas,
                R::SunDepth,
                R::SunFlux,
                R::Bounce,
                R::ProbeGrid,
                R::Reflection,
                R::Submerged,
                R::CloudView,
                R::FogVolume,
            ],
            FramePass::ScreenReflections => &[R::GeometryBuffer, R::SceneColor, R::SceneDepth],
            FramePass::TemporalResolve => &[R::SceneColor, R::GeometryBuffer],
            FramePass::Lens => &[R::SceneColor, R::SceneDepth],
            FramePass::Annotations => &[R::Output],
        }
    }

    /// Frame resources produced by this pass.
    pub fn writes(self) -> &'static [FrameResource] {
        use FrameResource as R;
        match self {
            FramePass::LightClusters => &[R::LightClusters],
            FramePass::LocalShadows => &[R::LocalShadowAtlas],
            FramePass::SunShadow => &[R::SunDepth, R::SunFlux],
            FramePass::LightTransport => &[R::Bounce],
            FramePass::IrradianceProbes => &[R::ProbeGrid],
            FramePass::PoolReflection => &[R::Reflection],
            FramePass::SubmergedSurfaces => &[R::Submerged],
            FramePass::GeometryPrepass => &[R::GeometryBuffer],
            FramePass::AmbientOcclusion => &[R::Occlusion],
            FramePass::CloudView => &[R::CloudView],
            FramePass::FogVolume => &[R::FogVolume],
            FramePass::Opaque => &[R::SceneColor, R::SceneDepth],
            FramePass::ScreenReflections => &[R::SceneColor],
            FramePass::TemporalResolve => &[R::SceneColor],
            FramePass::Lens | FramePass::Annotations => &[R::Output],
        }
    }
}

/// Named frame resources exchanged between passes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FrameResource {
    /// Per-cluster local light lists of the main camera.
    LightClusters,
    /// Shadow depth tiles of local lights.
    LocalShadowAtlas,
    SunDepth,
    SunFlux,
    Bounce,
    /// Persistent global illumination probes, refreshed in part each frame.
    ProbeGrid,
    Reflection,
    Submerged,
    /// Prepass depth, normal, base colour and motion planes.
    GeometryBuffer,
    /// Ambient visibility per main-camera pixel.
    Occlusion,
    /// Cloud radiance, transmittance and distance.
    CloudView,
    /// Fog radiance and transmittance integrated from the eye.
    FogVolume,
    /// Shaded main view. Without a lens it is also the presented output.
    SceneColor,
    SceneDepth,
    /// Developed image after the lens.
    Output,
}

/// Which optional passes a frame needs. `Default` is a single opaque pass.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct FramePassRequest {
    /// Bins local lights into view clusters before any shaded pass.
    pub light_clusters: bool,
    pub sun_shadow: bool,
    /// Renders the shadow atlas tiles of local lights.
    pub local_shadows: bool,
    /// Ignored without `sun_shadow`, which produces its input.
    pub light_transport: bool,
    /// Refreshes a batch of global illumination probes.
    pub irradiance_probes: bool,
    pub pool_reflection: bool,
    pub submerged_surfaces: bool,
    /// Keeps the geometry buffer as an observable frame product.
    pub geometry_prepass: bool,
    /// Scales ambient light by screen-space visibility. Implies the geometry
    /// prepass it reads.
    pub ambient_occlusion: bool,
    /// Adds screen-space reflections after the opaque pass. Implies the
    /// geometry prepass it reads.
    pub screen_reflections: bool,
    /// Marches the clouds of the main view.
    pub cloud_view: bool,
    /// Lights and integrates the main view's fog froxels.
    pub fog_volume: bool,
    /// Accumulates jittered frames before the lens. Implies the geometry
    /// prepass, whose motion and depth it reads, and is ignored without a lens.
    pub temporal_resolve: bool,
    pub lens: bool,
    /// A separate pass only after a lens. Without a lens, annotations
    /// belong to the end of the opaque pass.
    pub annotations: bool,
}

/// Ordered passes of one frame, derived from a [`FramePassRequest`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FramePassPlan {
    request: FramePassRequest,
    passes: Vec<FramePass>,
}

impl FramePassPlan {
    /// Builds the dependency graph and keeps the passes needed by the
    /// presented output and, when requested, by the geometry buffer.
    ///
    /// # Errors
    /// Only an internally inconsistent catalogue can fail; the error is the
    /// graph's own cycle or missing-pass report.
    ///
    /// # Examples
    /// ```
    /// use extrem_render::{FramePass, FramePassPlan, FramePassRequest};
    /// let plan = FramePassPlan::new(FramePassRequest {
    ///     sun_shadow: true,
    ///     geometry_prepass: true,
    ///     ..FramePassRequest::default()
    /// })?;
    /// assert_eq!(
    ///     plan.passes(),
    ///     [FramePass::SunShadow, FramePass::GeometryPrepass, FramePass::Opaque]
    /// );
    /// # Ok::<(), extrem_render::RenderGraphError>(())
    /// ```
    pub fn new(request: FramePassRequest) -> Result<Self, RenderGraphError> {
        let enabled = |pass: FramePass| match pass {
            FramePass::LightClusters => request.light_clusters,
            FramePass::SunShadow => request.sun_shadow,
            FramePass::LocalShadows => request.local_shadows,
            FramePass::LightTransport => request.sun_shadow && request.light_transport,
            FramePass::IrradianceProbes => request.irradiance_probes,
            FramePass::PoolReflection => request.pool_reflection,
            FramePass::SubmergedSurfaces => request.submerged_surfaces,
            FramePass::CloudView => request.cloud_view,
            FramePass::FogVolume => request.fog_volume,
            FramePass::GeometryPrepass => {
                request.geometry_prepass
                    || request.ambient_occlusion
                    || request.screen_reflections
                    || (request.lens && request.temporal_resolve)
            }
            FramePass::AmbientOcclusion => request.ambient_occlusion,
            FramePass::ScreenReflections => request.screen_reflections,
            FramePass::Opaque => true,
            FramePass::TemporalResolve => request.lens && request.temporal_resolve,
            FramePass::Lens => request.lens,
            FramePass::Annotations => request.lens && request.annotations,
        };
        let mut graph = RenderGraph::new();
        let mut nodes: Vec<(FramePass, RenderPassId)> = Vec::new();
        for pass in FramePass::ALL.into_iter().filter(|&pass| enabled(pass)) {
            let id = graph.add_pass(pass.name());
            // Each read depends on the latest earlier writer of that resource.
            for resource in pass.reads() {
                if let Some(&(_, writer)) = nodes
                    .iter()
                    .rev()
                    .find(|(earlier, _)| earlier.writes().contains(resource))
                {
                    graph.add_dependency(id, writer)?;
                }
            }
            nodes.push((pass, id));
        }
        let mut roots = Vec::new();
        // The last writer of the presented image is the frame's output.
        let presented = if request.lens {
            FrameResource::Output
        } else {
            FrameResource::SceneColor
        };
        if let Some(&(_, id)) = nodes
            .iter()
            .rev()
            .find(|(pass, _)| pass.writes().contains(&presented))
        {
            roots.push(id);
        }
        if let Some(&(_, id)) = nodes
            .iter()
            .find(|(pass, _)| *pass == FramePass::GeometryPrepass)
            .filter(|_| request.geometry_prepass)
        {
            roots.push(id);
        }
        let order = graph.required_passes(&roots)?;
        let passes = order
            .into_iter()
            .filter_map(|id| nodes.iter().find(|(_, node)| *node == id).map(|n| n.0))
            .collect();
        Ok(Self { request, passes })
    }

    pub fn request(&self) -> FramePassRequest {
        self.request
    }

    pub fn passes(&self) -> &[FramePass] {
        &self.passes
    }

    pub fn contains(&self, pass: FramePass) -> bool {
        self.passes.contains(&pass)
    }
}

#[cfg(test)]
mod tests {
    use super::{FramePass as P, FramePassPlan, FramePassRequest};

    fn plan(request: FramePassRequest) -> Vec<P> {
        FramePassPlan::new(request).expect("plan").passes().to_vec()
    }

    #[test]
    fn default_frame_is_a_single_opaque_pass() {
        assert_eq!(plan(FramePassRequest::default()), [P::Opaque]);
    }

    #[test]
    fn full_frame_keeps_the_established_encoding_order() {
        let all = FramePassRequest {
            light_clusters: true,
            sun_shadow: true,
            local_shadows: true,
            light_transport: true,
            irradiance_probes: true,
            pool_reflection: true,
            submerged_surfaces: true,
            geometry_prepass: true,
            ambient_occlusion: true,
            screen_reflections: true,
            cloud_view: true,
            fog_volume: true,
            temporal_resolve: true,
            lens: true,
            annotations: true,
        };
        assert_eq!(plan(all), P::ALL);
    }

    #[test]
    fn transport_requires_the_shadow_that_feeds_it() {
        let request = FramePassRequest {
            light_transport: true,
            ..FramePassRequest::default()
        };
        assert_eq!(plan(request), [P::Opaque]);
    }

    #[test]
    fn annotations_are_a_pass_only_after_a_lens() {
        let overlay = FramePassRequest {
            annotations: true,
            ..FramePassRequest::default()
        };
        assert_eq!(plan(overlay), [P::Opaque]);
        let lens = FramePassRequest {
            lens: true,
            ..overlay
        };
        assert_eq!(plan(lens), [P::Opaque, P::Lens, P::Annotations]);
    }

    #[test]
    fn every_read_follows_its_writer() {
        let all = FramePassRequest {
            light_clusters: true,
            sun_shadow: true,
            local_shadows: true,
            light_transport: true,
            irradiance_probes: true,
            pool_reflection: true,
            submerged_surfaces: true,
            geometry_prepass: true,
            ambient_occlusion: true,
            screen_reflections: true,
            cloud_view: true,
            fog_volume: true,
            temporal_resolve: true,
            lens: true,
            annotations: true,
        };
        let order = plan(all);
        for (index, pass) in order.iter().enumerate() {
            for resource in pass.reads() {
                if let Some(writer) = order.iter().position(|p| p.writes().contains(resource)) {
                    assert!(writer < index, "{pass:?} reads {resource:?} too early");
                }
            }
        }
    }

    #[test]
    fn prepass_is_kept_as_an_independent_product() {
        let request = FramePassRequest {
            geometry_prepass: true,
            pool_reflection: true,
            ..FramePassRequest::default()
        };
        assert_eq!(
            plan(request),
            [P::PoolReflection, P::GeometryPrepass, P::Opaque]
        );
    }

    #[test]
    fn screen_space_effects_bring_their_prepass() {
        let occlusion = FramePassRequest {
            ambient_occlusion: true,
            ..FramePassRequest::default()
        };
        assert_eq!(
            plan(occlusion),
            [P::GeometryPrepass, P::AmbientOcclusion, P::Opaque]
        );
        let reflections = FramePassRequest {
            screen_reflections: true,
            lens: true,
            ..FramePassRequest::default()
        };
        assert_eq!(
            plan(reflections),
            [P::GeometryPrepass, P::Opaque, P::ScreenReflections, P::Lens]
        );
    }

    #[test]
    fn light_clusters_precede_every_shaded_view() {
        let request = FramePassRequest {
            light_clusters: true,
            pool_reflection: true,
            lens: true,
            ..FramePassRequest::default()
        };
        assert_eq!(
            plan(request),
            [P::LightClusters, P::PoolReflection, P::Opaque, P::Lens]
        );
    }

    #[test]
    fn temporal_resolve_needs_a_lens_and_brings_its_prepass() {
        let temporal = FramePassRequest {
            temporal_resolve: true,
            ..FramePassRequest::default()
        };
        assert_eq!(plan(temporal), [P::Opaque]);
        let lens = FramePassRequest {
            lens: true,
            ..temporal
        };
        assert_eq!(
            plan(lens),
            [P::GeometryPrepass, P::Opaque, P::TemporalResolve, P::Lens]
        );
    }
}
