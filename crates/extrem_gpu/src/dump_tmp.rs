#[test]
fn dump() {
    let d = std::env::var("EE_DUMP").unwrap();
    std::fs::write(format!("{d}/forward.wgsl"), crate::mesh_shader::FORWARD).unwrap();
    std::fs::write(format!("{d}/geometry.wgsl"), crate::mesh_shader::GEOMETRY).unwrap();
    std::fs::write(format!("{d}/probe.wgsl"), crate::mesh_shader::probe_source()).unwrap();
    std::fs::write(format!("{d}/imported.wgsl"), crate::imported::shader_source()).unwrap();
}
