use extrem_ecs::Entity;
use extrem_math::{Mat4, Vec3};
use std::fmt;
use std::sync::Arc;

mod frame_passes;
mod preparation;
pub use frame_passes::{FramePass, FramePassPlan, FramePassRequest, FrameResource};
pub use preparation::{RenderPlanPreparation, RenderPlanPreparationStats};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    pub index: u64,
    pub delta_seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderCommand {
    SetCamera {
        entity: Entity,
        view_projection: Mat4,
        /// World-space camera origin for specular view vectors.
        world_position: Vec3,
    },
    Transform {
        entity: Entity,
        translation: Vec3,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RenderPassId(usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderGraphError {
    MissingPass(RenderPassId),
    Cycle(RenderPassId),
}

impl fmt::Display for RenderGraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPass(id) => {
                write!(formatter, "render graph references missing pass {id:?}")
            }
            Self::Cycle(id) => write!(formatter, "render graph contains a cycle at pass {id:?}"),
        }
    }
}

impl std::error::Error for RenderGraphError {}

#[derive(Clone, Debug)]
struct RenderPass {
    name: String,
    dependencies: Vec<RenderPassId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledRenderGraph {
    pub version: u64,
    pub execution_order: Vec<RenderPassId>,
}

/// Backend-neutral deterministic dependency graph with topology-versioned plan caching.
#[derive(Clone, Debug, Default)]
pub struct RenderGraph {
    passes: Vec<RenderPass>,
    version: u64,
    cached_plan: Option<Arc<CompiledRenderGraph>>,
}

impl RenderGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn add_pass(&mut self, name: impl Into<String>) -> RenderPassId {
        let id = RenderPassId(self.passes.len());
        self.passes.push(RenderPass {
            name: name.into(),
            dependencies: Vec::new(),
        });
        self.invalidate();
        id
    }

    pub fn add_dependency(
        &mut self,
        pass: RenderPassId,
        dependency: RenderPassId,
    ) -> Result<(), RenderGraphError> {
        if self.passes.get(pass.0).is_none() {
            return Err(RenderGraphError::MissingPass(pass));
        }
        if self.passes.get(dependency.0).is_none() {
            return Err(RenderGraphError::MissingPass(dependency));
        }
        if !self.passes[pass.0].dependencies.contains(&dependency) {
            self.passes[pass.0].dependencies.push(dependency);
            self.passes[pass.0].dependencies.sort_unstable();
            self.invalidate();
        }
        Ok(())
    }

    /// Removes one dependency, allowing an invalid graph to be repaired in place.
    ///
    /// Returns false when both passes exist but the edge does not. Only an actual
    /// removal invalidates the cached plan and advances the topology version.
    ///
    /// # Errors
    /// Returns `MissingPass` without mutation if either ID is outside this graph.
    /// IDs are graph-local indices; an equal in-range ID from another graph is not
    /// distinguishable. Use IDs obtained from the graph being edited.
    ///
    /// # Examples
    /// ```
    /// use extrem_render::{RenderGraph, RenderGraphError};
    /// let mut graph = RenderGraph::new();
    /// let a = graph.add_pass("a");
    /// graph.add_dependency(a, a)?;
    /// assert!(matches!(graph.compile(), Err(RenderGraphError::Cycle(_))));
    /// assert!(graph.remove_dependency(a, a)?);
    /// assert_eq!(graph.compile()?.execution_order, vec![a]);
    /// assert!(!graph.remove_dependency(a, a)?);
    /// # Ok::<(), RenderGraphError>(())
    /// ```
    pub fn remove_dependency(
        &mut self,
        pass: RenderPassId,
        dependency: RenderPassId,
    ) -> Result<bool, RenderGraphError> {
        if self.passes.get(pass.0).is_none() {
            return Err(RenderGraphError::MissingPass(pass));
        }
        if self.passes.get(dependency.0).is_none() {
            return Err(RenderGraphError::MissingPass(dependency));
        }
        match self.passes[pass.0].dependencies.binary_search(&dependency) {
            Ok(index) => {
                self.passes[pass.0].dependencies.remove(index);
                self.invalidate();
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }

    pub fn pass_name(&self, pass: RenderPassId) -> Option<&str> {
        self.passes.get(pass.0).map(|pass| pass.name.as_str())
    }

    pub fn cached_plan(&self) -> Option<&CompiledRenderGraph> {
        self.cached_plan.as_deref()
    }

    /// Returns an independently owned plan, preserving the original API.
    ///
    /// The execution-order vector is copied even on a cache hit. Use
    /// `compile_shared` when retaining an immutable snapshot is sufficient.
    ///
    /// # Errors
    /// Propagates the same cycle/missing-pass errors as `compile_shared`.
    pub fn compile(&mut self) -> Result<CompiledRenderGraph, RenderGraphError> {
        self.compile_shared().map(|plan| (*plan).clone())
    }

    /// Compiles iteratively and returns a shared immutable plan snapshot.
    ///
    /// Cache hits clone an Arc, not the execution-order vector. Every actual
    /// topology mutation invalidates the cache, including version wrap. Old
    /// snapshots remain readable and do not validate a subsequently edited graph.
    /// Graph clones can share a plan until either graph is changed. Returned
    /// snapshots cannot mutate the cached plan: Arc::make_mut detaches a copy.
    ///
    /// # Errors
    /// Returns the first Cycle or MissingPass in the existing DFS traversal order.
    /// No partial plan is cached. Allocation failure is not intercepted.
    ///
    /// # Examples
    /// ```
    /// use extrem_render::{RenderGraph, RenderGraphError};
    /// use std::sync::Arc;
    /// let mut graph = RenderGraph::new();
    /// let a = graph.add_pass("a");
    /// let first = graph.compile_shared()?;
    /// assert!(Arc::ptr_eq(&first, &graph.compile_shared()?));
    /// graph.add_pass("b");
    /// assert_eq!(first.execution_order, vec![a]);
    /// assert!(!Arc::ptr_eq(&first, &graph.compile_shared()?));
    /// # Ok::<(), RenderGraphError>(())
    /// ```
    pub fn compile_shared(&mut self) -> Result<Arc<CompiledRenderGraph>, RenderGraphError> {
        if let Some(plan) = &self.cached_plan {
            if plan.version == self.version {
                return Ok(Arc::clone(plan));
            }
        }
        // A stale internal cache is not a fallback if compilation fails.
        self.cached_plan = None;
        let mut states = vec![0_u8; self.passes.len()];
        let mut order = Vec::with_capacity(self.passes.len());
        let mut pending = Vec::new();
        for index in 0..self.passes.len() {
            if states[index] != 0 {
                continue;
            }
            states[index] = 1;
            pending.push((index, 0));
            while let Some((current, next_dependency)) = pending.pop() {
                let next = self.passes[current].dependencies.get(next_dependency);
                if let Some(&dependency) = next {
                    pending.push((current, next_dependency + 1));
                    match states.get(dependency.0) {
                        None => return Err(RenderGraphError::MissingPass(dependency)),
                        Some(1) => return Err(RenderGraphError::Cycle(dependency)),
                        Some(2) => {}
                        Some(_) => {
                            states[dependency.0] = 1;
                            pending.push((dependency.0, 0));
                        }
                    }
                } else {
                    states[current] = 2;
                    order.push(RenderPassId(current));
                }
            }
        }
        let plan = Arc::new(CompiledRenderGraph {
            version: self.version,
            execution_order: order,
        });
        self.cached_plan = Some(Arc::clone(&plan));
        Ok(plan)
    }

    /// Selects the requested passes and their transitive prerequisites in plan order.
    ///
    /// The caller must include all observable effects (presentation, readback,
    /// history updates, etc.) as roots. Only explicit dependencies are followed.
    /// Empty roots select nothing. Duplicate roots and their order do not matter.
    /// The returned snapshot neither changes the cached full plan nor submits work.
    ///
    /// # Errors
    /// Validates the entire graph, even discarded branches, before checking roots.
    /// A missing root returns `MissingPass`. Use IDs from this graph only, since
    /// equal indices from different graphs cannot be distinguished.
    ///
    /// # Examples
    /// ```
    /// use extrem_render::{RenderGraph, RenderGraphError};
    /// let mut graph = RenderGraph::new();
    /// let depth = graph.add_pass("depth");
    /// let screen = graph.add_pass("screen");
    /// let capture = graph.add_pass("depth readback");
    /// graph.add_dependency(screen, depth)?;
    /// graph.add_dependency(capture, depth)?;
    /// assert_eq!(graph.required_passes(&[capture])?, [depth, capture]);
    /// assert_eq!(graph.required_passes(&[screen])?, [depth, screen]);
    /// # Ok::<(), RenderGraphError>(())
    /// ```
    pub fn required_passes(
        &mut self,
        outputs: &[RenderPassId],
    ) -> Result<Vec<RenderPassId>, RenderGraphError> {
        let plan = self.compile_shared()?;
        let mut live = vec![false; self.passes.len()];
        for &root in outputs {
            let Some(flag) = live.get_mut(root.0) else {
                return Err(RenderGraphError::MissingPass(root));
            };
            *flag = true;
        }

        // Every consumer precedes its dependencies in reverse plan order.
        let mut selected = Vec::new();
        for &id in plan.execution_order.iter().rev() {
            if live[id.0] {
                selected.push(id);
                for dependency in &self.passes[id.0].dependencies {
                    live[dependency.0] = true;
                }
            }
        }
        selected.reverse();
        Ok(selected)
    }

    fn invalidate(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.cached_plan = None;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub submitted_commands: usize,
    pub drawn_pixels: usize,
}

pub trait RenderBackend {
    fn begin_frame(&mut self, info: FrameInfo);
    fn submit(&mut self, command: RenderCommand);
    fn end_frame(&mut self) -> FrameStats;
}

#[derive(Clone, Debug, Default)]
pub struct NullRenderer {
    frame: Option<FrameInfo>,
    submitted_commands: usize,
    last_stats: FrameStats,
}

impl NullRenderer {
    pub fn last_stats(&self) -> FrameStats {
        self.last_stats
    }
}

impl RenderBackend for NullRenderer {
    fn begin_frame(&mut self, info: FrameInfo) {
        self.frame = Some(info);
        self.submitted_commands = 0;
    }

    fn submit(&mut self, _command: RenderCommand) {
        self.submitted_commands = self.submitted_commands.saturating_add(1);
    }

    fn end_frame(&mut self) -> FrameStats {
        let stats = FrameStats {
            submitted_commands: self.submitted_commands,
            drawn_pixels: 0,
        };
        self.last_stats = stats;
        self.frame = None;
        stats
    }
}

#[derive(Clone, Debug)]
pub struct CpuRenderer {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    submitted_commands: usize,
    drawn_pixels: usize,
    last_stats: FrameStats,
}

impl CpuRenderer {
    pub fn new(width: u32, height: u32) -> Self {
        let pixel_count = width.saturating_mul(height).saturating_mul(3) as usize;
        Self {
            width,
            height,
            pixels: vec![0; pixel_count],
            submitted_commands: 0,
            drawn_pixels: 0,
            last_stats: FrameStats::default(),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn framebuffer(&self) -> &[u8] {
        &self.pixels
    }

    pub fn last_stats(&self) -> FrameStats {
        self.last_stats
    }

    pub fn save_ppm(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let mut output = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        output.extend_from_slice(&self.pixels);
        std::fs::write(path, output)
    }

    fn clear(&mut self) {
        for pixel in self.pixels.chunks_exact_mut(3) {
            pixel.copy_from_slice(&[18, 22, 30]);
        }
    }

    fn draw_marker(&mut self, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let center_x = ((x * 0.05 + 0.5) * self.width as f32) as i32;
        let center_y = ((0.5 - y * 0.05) * self.height as f32) as i32;
        for offset_y in -3..=3 {
            for offset_x in -3..=3 {
                let pixel_x = center_x + offset_x;
                let pixel_y = center_y + offset_y;
                if pixel_x < 0
                    || pixel_y < 0
                    || pixel_x >= self.width as i32
                    || pixel_y >= self.height as i32
                {
                    continue;
                }
                let index = ((pixel_y as u32 * self.width + pixel_x as u32) * 3) as usize;
                self.pixels[index..index + 3].copy_from_slice(&[92, 201, 255]);
                self.drawn_pixels = self.drawn_pixels.saturating_add(1);
            }
        }
    }
}

impl Default for CpuRenderer {
    fn default() -> Self {
        Self::new(640, 360)
    }
}

impl RenderBackend for CpuRenderer {
    fn begin_frame(&mut self, _info: FrameInfo) {
        self.clear();
        self.submitted_commands = 0;
        self.drawn_pixels = 0;
    }

    fn submit(&mut self, command: RenderCommand) {
        self.submitted_commands = self.submitted_commands.saturating_add(1);
        if let RenderCommand::Transform { translation, .. } = command {
            self.draw_marker(translation.x, translation.y);
        }
    }

    fn end_frame(&mut self) -> FrameStats {
        self.last_stats = FrameStats {
            submitted_commands: self.submitted_commands,
            drawn_pixels: self.drawn_pixels,
        };
        self.last_stats
    }
}

#[cfg(test)]
mod graph_tests;

#[cfg(test)]
mod tests {
    use super::{
        CpuRenderer, FrameInfo, RenderBackend, RenderCommand, RenderGraph, RenderGraphError,
    };
    use extrem_ecs::Entity;
    use extrem_math::Vec3;

    #[test]
    fn graph_compiles_dependencies_before_consumers_and_reuses_cache() {
        let mut graph = RenderGraph::new();
        let clear = graph.add_pass("clear");
        let opaque = graph.add_pass("opaque");
        let ui = graph.add_pass("ui");
        graph.add_dependency(opaque, clear).expect("dependency");
        graph.add_dependency(ui, opaque).expect("dependency");
        let compiled = graph.compile().expect("acyclic graph");
        assert_eq!(compiled.execution_order, vec![clear, opaque, ui]);
        assert_eq!(graph.cached_plan(), Some(&compiled));
        assert_eq!(graph.compile().expect("cached graph"), compiled);
    }

    #[test]
    fn duplicate_dependency_does_not_invalidate_cache() {
        let mut graph = RenderGraph::new();
        let a = graph.add_pass("a");
        let b = graph.add_pass("b");
        graph.add_dependency(b, a).expect("dependency");
        let compiled = graph.compile().expect("compile");
        graph.add_dependency(b, a).expect("duplicate dependency");
        assert_eq!(graph.cached_plan(), Some(&compiled));
    }

    #[test]
    fn graph_rejects_cycles() {
        let mut graph = RenderGraph::new();
        let a = graph.add_pass("a");
        let b = graph.add_pass("b");
        graph.add_dependency(a, b).expect("dependency");
        graph.add_dependency(b, a).expect("dependency");
        assert!(matches!(graph.compile(), Err(RenderGraphError::Cycle(_))));
    }

    #[test]
    fn cpu_renderer_draws_transform_markers() {
        let mut renderer = CpuRenderer::new(32, 32);
        renderer.begin_frame(FrameInfo {
            index: 1,
            delta_seconds: 1.0 / 60.0,
        });
        renderer.submit(RenderCommand::Transform {
            entity: Entity::from_raw(1),
            translation: Vec3::ZERO,
        });
        let stats = renderer.end_frame();
        assert_eq!(stats.submitted_commands, 1);
        assert!(stats.drawn_pixels > 0);
    }
}
