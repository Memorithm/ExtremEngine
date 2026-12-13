fn main() {
    match extrem_web::probe_web_runtime() {
        Ok(caps) => println!("WebGPU eligible: {}", caps.can_initialize_webgpu()),
        Err(error) => println!("No browser capability result: {error}"),
    }
}
