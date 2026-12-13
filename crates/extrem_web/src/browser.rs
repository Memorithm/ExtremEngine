use crate::{
    PowerPreference, WebGpuBootstrapPlan, WebLifecycle, WebSurfaceConfig, WebSurfaceError,
    WebVisibility, probe_web_runtime,
};
use extrem_gpu::{GpuContext, GpuContextOptions, SurfaceFrameStatus, WgpuPresenter};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlCanvasElement, Performance, VisibilityState, Window};

/// A browser canvas with an asynchronously acquired WebGPU validation presenter.
/// An indexed mesh renderer is not constructed on this path.
#[wasm_bindgen]
pub struct WebRuntime {
    window: Window,
    document: Document,
    canvas: HtmlCanvasElement,
    config: WebSurfaceConfig,
    presenter: WgpuPresenter,
    performance: Performance,
    origin: f64,
    paused: bool,
}

fn extent(
    window: &Window,
    canvas: &HtmlCanvasElement,
    config: WebSurfaceConfig,
) -> Result<Option<(u32, u32)>, WebSurfaceError> {
    let width = canvas.client_width().max(0) as u32;
    let height = canvas.client_height().max(0) as u32;
    config.extent((width, height), window.device_pixel_ratio())
}

impl WebRuntime {
    /// Await this on a visible canvas with a CSS size independent of its pixel buffer.
    pub async fn new(id: &str, config: WebSurfaceConfig) -> Result<Self, WebSurfaceError> {
        let caps = probe_web_runtime().map_err(|_| WebSurfaceError::Unsupported)?;
        let plan = WebGpuBootstrapPlan::from_capabilities(caps, config.options)
            .map_err(|_| WebSurfaceError::Unsupported)?;
        let window = web_sys::window().ok_or(WebSurfaceError::Unsupported)?;
        let document = window.document().ok_or(WebSurfaceError::MissingCanvas)?;
        let canvas = document
            .get_element_by_id(id)
            .and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or(WebSurfaceError::MissingCanvas)?;
        let performance = window.performance().ok_or(WebSurfaceError::MissingClock)?;
        let (width, height) =
            extent(&window, &canvas, config)?.ok_or(WebSurfaceError::InvalidExtent)?;
        let power_preference = match plan.options.power_preference {
            PowerPreference::LowPower => wgpu::PowerPreference::LowPower,
            PowerPreference::HighPerformance => wgpu::PowerPreference::HighPerformance,
        };
        let (context, surface) = GpuContext::for_surface_async(
            wgpu::SurfaceTarget::Canvas(canvas.clone()),
            width,
            height,
            GpuContextOptions { power_preference },
            plan.options.require_fallback_adapter,
        )
        .await
        .map_err(|error| WebSurfaceError::Gpu(error.to_string()))?;
        Ok(Self {
            window,
            document,
            canvas,
            config,
            presenter: WgpuPresenter::new(context, surface),
            origin: performance.now(),
            performance,
            paused: false,
        })
    }

    pub fn elapsed(&self) -> f64 {
        (self.performance.now() - self.origin) / 1000.0
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn lifecycle(&self) -> WebLifecycle {
        let visibility = match self.document.visibility_state() {
            VisibilityState::Visible => WebVisibility::Visible,
            VisibilityState::Hidden => WebVisibility::Hidden,
            _ => WebVisibility::Unknown,
        };
        WebLifecycle {
            visibility,
            focused: self.document.has_focus().unwrap_or(false),
        }
    }

    pub fn adapter_name(&self) -> String {
        self.presenter.adapter_name()
    }

    /// The caller drives requestAnimationFrame. None means no surface acquisition.
    pub fn present(&mut self) -> Result<Option<SurfaceFrameStatus>, WebSurfaceError> {
        if !self.lifecycle().can_present(self.paused) {
            return Ok(None);
        }
        let Some((width, height)) = extent(&self.window, &self.canvas, self.config)? else {
            return Ok(None);
        };
        self.presenter.resize(width, height);
        Ok(Some(self.presenter.render_validation_frame()))
    }
}

/// A WebGL2 constructor is a hint only. Do not lock the target canvas to a
/// WebGL context before selecting the renderer.
#[wasm_bindgen(js_name = webGl2Exposed)]
pub fn webgl2_exposed() -> bool {
    web_sys::window()
        .and_then(|window| {
            js_sys::Reflect::get(&window, &JsValue::from_str("WebGL2RenderingContext")).ok()
        })
        .is_some_and(|constructor| constructor.is_function())
}

#[wasm_bindgen]
impl WebRuntime {
    pub async fn connect(id: String) -> Result<WebRuntime, JsValue> {
        Self::new(&id, WebSurfaceConfig::default())
            .await
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn pause(&mut self, paused: bool) {
        self.set_paused(paused);
    }

    pub fn frame(&mut self) -> Result<String, JsValue> {
        match self.present() {
            Ok(Some(status)) => Ok(format!("{status:?}")),
            Ok(None) => Ok("Suspended".into()),
            Err(error) => Err(JsValue::from_str(&error.to_string())),
        }
    }
}
