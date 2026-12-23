//! Mesh shader sources, kept as separate WGSL modules and assembled in a
//! fixed order. WGSL has no include directive, so modules are concatenated;
//! later modules may use any declaration of an earlier one.
//!
//! | Module | Contents |
//! | --- | --- |
//! | `frame` | Frame uniforms, shared bindings and the vertex interface |
//! | `vertex` | Water displacement, foliage wind, burn front and `vs_main` |
//! | `light` | Material bindings, sun shadow map and cascades, diffuse bounce, visibility |
//! | `local` | Photometric local lights looked up through view clusters |
//! | `occlusion` | Screen-space ambient visibility and reflection outputs |
//! | `pattern` | Procedural surface finishes and relief |
//! | `sky` | Sky, celestial bodies, distant landscape and output encoding |
//! | `fire` | Fire light, flames, smoke, gas and discharges |
//! | `water` | Pool reflection, transmission, ice and rain |
//! | `surface` | Weathering and the shaded surface model |
//! | `forward` | Forward fragment entry point `fs_main` |
//! | `sky/common`, `sky/sample` | Physical sky and aerial perspective lookups |
//! | `ibl/sample` | Image-based lighting: harmonics, prefiltered cubes, probes |
//! | `volumetric/common`, `volumetric/sample` | Fog, clouds and their shadow |
//! | `gi/sample` | Global illumination probe grid lookups |
//! | `gi/capture` | Probe capture and integration, appended only to its own module |
//! | `gbuffer` | Geometry prepass entry points, appended only to its own module |

/// Forward shading source, used by the opaque, reflection and submerged
/// passes and by the sun shadow pass.
pub(crate) const FORWARD: &str = concat!(
    include_str!("shaders/mesh/frame.wgsl"),
    include_str!("shaders/mesh/vertex.wgsl"),
    include_str!("shaders/mesh/light.wgsl"),
    include_str!("shaders/mesh/local.wgsl"),
    include_str!("shaders/mesh/occlusion.wgsl"),
    include_str!("shaders/mesh/pattern.wgsl"),
    include_str!("shaders/mesh/sky.wgsl"),
    include_str!("shaders/mesh/fire.wgsl"),
    include_str!("shaders/mesh/water.wgsl"),
    include_str!("shaders/mesh/surface.wgsl"),
    include_str!("shaders/mesh/forward.wgsl"),
    include_str!("sky/common.wgsl"),
    include_str!("sky/sample.wgsl"),
    include_str!("ibl/sample.wgsl"),
    include_str!("volumetric/common.wgsl"),
    include_str!("volumetric/sample.wgsl"),
    include_str!("gi/sample.wgsl"),
);

/// Geometry prepass source. The forward source is reused unchanged so both
/// modules share every helper; only the prepass entry points are added.
pub(crate) const GEOMETRY: &str = concat!(
    include_str!("shaders/mesh/frame.wgsl"),
    include_str!("shaders/mesh/vertex.wgsl"),
    include_str!("shaders/mesh/light.wgsl"),
    include_str!("shaders/mesh/local.wgsl"),
    include_str!("shaders/mesh/occlusion.wgsl"),
    include_str!("shaders/mesh/pattern.wgsl"),
    include_str!("shaders/mesh/sky.wgsl"),
    include_str!("shaders/mesh/fire.wgsl"),
    include_str!("shaders/mesh/water.wgsl"),
    include_str!("shaders/mesh/surface.wgsl"),
    include_str!("shaders/mesh/forward.wgsl"),
    include_str!("sky/common.wgsl"),
    include_str!("sky/sample.wgsl"),
    include_str!("ibl/sample.wgsl"),
    include_str!("volumetric/common.wgsl"),
    include_str!("volumetric/sample.wgsl"),
    include_str!("gi/sample.wgsl"),
    include_str!("shaders/mesh/gbuffer.wgsl"),
);

/// DIAGNOSTIC: `EE_EDIT` holds `from=>to` edits separated by `@@`.
pub(crate) fn diag_forward() -> String {
    let mut source = FORWARD.to_string();
    for edit in std::env::var("EE_EDIT").unwrap_or_default().split("@@") {
        if let Some((from, to)) = edit.split_once("=>") {
            assert!(source.contains(from), "edit not found: {from}");
            source = source.replacen(from, to, 1);
        }
    }
    source
}

/// Bindings of the forward pipelines, one entry per declaration in the
/// modules above. Explicit so the plain and the reflective main pipelines
/// accept the same bind groups: a new forward binding must be added here.
pub(crate) fn forward_layout(device: &wgpu::Device) -> wgpu::PipelineLayout {
    use wgpu::{BufferBindingType, SamplerBindingType, TextureSampleType, TextureViewDimension};
    let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let buffer = |ty| wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let uniform = buffer(BufferBindingType::Uniform);
    let storage = buffer(BufferBindingType::Storage { read_only: true });
    let sampler = wgpu::BindingType::Sampler;
    let texture = |view_dimension| wgpu::BindingType::Texture {
        sample_type: TextureSampleType::Float { filterable: true },
        view_dimension,
        multisampled: false,
    };
    let depth = |view_dimension| wgpu::BindingType::Texture {
        sample_type: TextureSampleType::Depth,
        view_dimension,
        multisampled: false,
    };
    use TextureViewDimension::{CubeArray, D2, D2Array, D3};
    let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        })
    };
    let filtering = sampler(SamplerBindingType::Filtering);
    let frame = group(
        "Mesh frame",
        &[
            entry(0, both, uniform),
            entry(2, fragment, uniform),
            entry(3, fragment, storage),
            entry(4, fragment, storage),
            entry(5, fragment, storage),
            entry(20, fragment, storage),
            entry(21, fragment, uniform),
            entry(22, fragment, storage),
        ],
    );
    let maps = group(
        "Mesh surface maps",
        &[
            entry(0, fragment, depth(D2)),
            entry(1, fragment, texture(D2)),
            entry(2, both, filtering),
            entry(3, both, texture(D2)),
            entry(4, fragment, texture(D2)),
            entry(5, fragment, texture(D2)),
            entry(6, fragment, texture(D2Array)),
            entry(7, fragment, texture(D2)),
            entry(8, fragment, texture(D2)),
            entry(9, fragment, texture(D3)),
            entry(10, fragment, uniform),
            entry(11, fragment, filtering),
            entry(12, fragment, uniform),
            entry(13, fragment, depth(D2Array)),
            entry(14, fragment, sampler(SamplerBindingType::Comparison)),
            entry(15, fragment, storage),
            entry(16, fragment, uniform),
            entry(17, fragment, uniform),
            entry(20, fragment, uniform),
            entry(21, fragment, texture(CubeArray)),
            entry(22, fragment, filtering),
            entry(23, fragment, storage),
        ],
    );
    let mirror = group(
        "Mesh reflection inputs",
        &[
            entry(0, fragment, texture(D2)),
            entry(1, fragment, filtering),
            entry(2, fragment, texture(D3)),
            entry(3, fragment, storage),
            entry(4, fragment, texture(D3)),
        ],
    );
    let bed = group(
        "Mesh pool bed inputs",
        &[
            entry(0, fragment, texture(D2)),
            entry(1, fragment, depth(D2)),
        ],
    );
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ExtremEngine forward meshes"),
        bind_group_layouts: &[Some(&frame), Some(&maps), Some(&mirror), Some(&bed)],
        immediate_size: 0,
    })
}

/// Probe capture and integration source: the forward source, then the
/// probe entry points.
pub(crate) fn probe_source() -> String {
    format!("{FORWARD}{}", include_str!("gi/capture.wgsl"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_forward_and_caster_shader_validates() {
        use wgpu::naga;
        let module = naga::front::wgsl::parse_str(super::FORWARD)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(super::FORWARD)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(super::FORWARD)));
    }

    #[test]
    fn probe_module_validates() {
        use wgpu::naga;
        let source = super::probe_source();
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    }

    #[test]
    fn geometry_module_extends_the_forward_source_verbatim() {
        assert!(super::GEOMETRY.starts_with(super::FORWARD));
        for entry in ["fn vs_main(", "fn fs_main(", "fn vs_sun(", "fn fs_sun("] {
            assert_eq!(super::FORWARD.matches(entry).count(), 1, "{entry}");
        }
        assert!(!super::FORWARD.contains("fn fs_geometry("));
        assert!(super::GEOMETRY.contains("fn fs_geometry("));
    }

    /// Sampled textures and storage buffers that each entry point binds, every
    /// opt-in feature included: the portable limits are 16 and 8 per stage.
    fn stage_resources(source: &str) -> Vec<(String, usize, usize)> {
        use wgpu::naga;
        let module = naga::front::wgsl::parse_str(source).expect("parse");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("validate");
        module
            .entry_points
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let uses = info.get_entry_point(index);
                let (mut textures, mut buffers) = (0, 0);
                for (handle, global) in module.global_variables.iter() {
                    if uses[handle].is_empty() {
                        continue;
                    }
                    match module.types[global.ty].inner {
                        naga::TypeInner::Image { class, .. }
                            if !matches!(class, naga::ImageClass::Storage { .. }) =>
                        {
                            textures += 1
                        }
                        _ if global.space
                            == (naga::AddressSpace::Storage {
                                access: naga::StorageAccess::LOAD,
                            }) =>
                        {
                            buffers += 1
                        }
                        _ => {}
                    }
                }
                (entry.name.clone(), textures, buffers)
            })
            .collect()
    }

    #[test]
    fn every_entry_point_fits_the_portable_binding_limits() {
        let sources = [
            super::FORWARD.to_string(),
            super::GEOMETRY.to_string(),
            crate::imported::shader_source(),
        ];
        for source in &sources {
            let resources = stage_resources(source);
            assert!(resources.iter().any(|(name, ..)| name == "fs_main"));
            for (name, textures, buffers) in resources {
                assert!(textures <= 16, "{name} samples {textures} textures");
                assert!(buffers <= 8, "{name} reads {buffers} storage buffers");
            }
        }
    }

    /// Expressions of `function` once every call is expanded in place, as
    /// shader compilers for some targets do.
    fn expanded(module: &wgpu::naga::Module, function: &wgpu::naga::Function) -> usize {
        use wgpu::naga::{Block, Statement};
        fn calls(module: &wgpu::naga::Module, block: &Block) -> usize {
            block
                .iter()
                .map(|statement| match statement {
                    Statement::Call { function, .. } => {
                        expanded(module, &module.functions[*function])
                    }
                    Statement::Block(block) => calls(module, block),
                    Statement::If { accept, reject, .. } => {
                        calls(module, accept) + calls(module, reject)
                    }
                    Statement::Switch { cases, .. } => {
                        cases.iter().map(|case| calls(module, &case.body)).sum()
                    }
                    Statement::Loop {
                        body, continuing, ..
                    } => calls(module, body) + calls(module, continuing),
                    _ => 0,
                })
                .sum()
        }
        function.expressions.len() + calls(module, &function.body)
    }

    /// The software Direct3D 12 adapter keeps at most 8192 values alive across
    /// the blocks of one shader and corrupts its memory beyond. Each call to a
    /// large function counts in full: share one call between branches.
    #[test]
    fn every_entry_point_stays_within_the_expansion_budget() {
        const BUDGET: usize = 1_000_000;
        for source in [
            super::GEOMETRY.to_string(),
            super::probe_source(),
            crate::imported::shader_source(),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&source).expect("parse");
            for entry in &module.entry_points {
                let size = expanded(&module, &entry.function);
                println!("{} {size}", entry.name);
                assert!(size <= BUDGET, "{} expands to {size} expressions", entry.name);
            }
        }
    }
}
