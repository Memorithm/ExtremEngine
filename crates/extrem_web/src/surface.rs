use crate::WebGpuBootstrapOptions;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebVisibility {
    Visible,
    Hidden,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebLifecycle {
    pub visibility: WebVisibility,
    pub focused: bool,
}

impl WebLifecycle {
    /// Loss of focus alone does not stop a visible visualization.
    pub fn can_present(self, paused: bool) -> bool {
        !paused && self.visibility == WebVisibility::Visible
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSurfaceError {
    Unsupported,
    MissingCanvas,
    InvalidExtent,
    MissingClock,
    Gpu(String),
}

impl fmt::Display for WebSurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "browser surface error: {self:?}")
    }
}

impl std::error::Error for WebSurfaceError {}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WebSurfaceConfig {
    /// None selects the browser's current device pixel ratio.
    pub pixel_ratio: Option<f64>,
    pub options: WebGpuBootstrapOptions,
}

impl WebSurfaceConfig {
    /// Returns None for a suspended canvas. A hidden tab must not cause a
    /// configuration of a zero-sized surface or a fabricated 1x1 frame.
    pub fn extent(
        self,
        css: (u32, u32),
        browser_ratio: f64,
    ) -> Result<Option<(u32, u32)>, WebSurfaceError> {
        let ratio = self.pixel_ratio.unwrap_or(browser_ratio);
        if !ratio.is_finite() || ratio <= 0.0 {
            return Err(WebSurfaceError::InvalidExtent);
        }
        if css.0 == 0 || css.1 == 0 {
            return Ok(None);
        }
        let dimension = |size| {
            let pixels = (f64::from(size) * ratio).round().max(1.0);
            if pixels > 4096.0 {
                Err(WebSurfaceError::InvalidExtent)
            } else {
                Ok(pixels as u32)
            }
        };
        let (width, height) = (dimension(css.0)?, dimension(css.1)?);
        if u64::from(width) * u64::from(height) > 8_388_608 {
            return Err(WebSurfaceError::InvalidExtent);
        }
        Ok(Some((width, height)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizing_tracks_dpr_without_clamping_bad_requests_into_valid_frames() {
        let config = WebSurfaceConfig::default();
        assert_eq!(config.extent((0, 100), 2.0), Ok(None));
        assert_eq!(config.extent((801, 600), 1.5), Ok(Some((1202, 900))));
        for dpr in [0.0, -0.5, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(config.extent((100, 100), dpr).is_err());
        }
        assert!(config.extent((4096, 4096), 1.0).is_err());
        assert!(config.extent((4097, 1), 1.0).is_err());
        let fixed = WebSurfaceConfig {
            pixel_ratio: Some(1.0),
            ..config
        };
        assert_eq!(fixed.extent((360, 720), 3.0), Ok(Some((360, 720))));
    }

    #[test]
    fn hidden_unknown_and_paused_pages_do_not_present() {
        let mut state = WebLifecycle::default();
        assert!(!state.can_present(false));
        state.visibility = WebVisibility::Hidden;
        assert!(!state.can_present(false));
        state.visibility = WebVisibility::Visible;
        assert!(!state.can_present(true));
        assert!(state.can_present(false));
    }
}
