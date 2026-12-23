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
}
