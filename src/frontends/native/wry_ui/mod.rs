//! nr-b65j spike: a transparent wry webview child over the winit game window.
//! Only UI state (toast strings as JSON) crosses the bridge, never frames.
use raw_window_handle::HasWindowHandle;
use wry::{
    Rect, WebView, WebViewBuilder,
    dpi::{LogicalPosition, LogicalSize},
};

pub struct WryUi {
    webview: WebView,
}

impl WryUi {
    pub fn new<W: HasWindowHandle>(window: &W, w: u32, h: u32) -> Result<Self, String> {
        let html =
            include_str!("index.html").replace("/*TOAST_JS*/", include_str!("toast_overlay.js"));
        let webview = WebViewBuilder::new()
            .with_transparent(true)
            .with_html(html)
            .with_bounds(Rect {
                position: LogicalPosition::new(0, 0).into(),
                size: LogicalSize::new(w, h).into(),
            })
            .build_as_child(window)
            .map_err(|e| format!("wry: {e}"))?;
        Ok(Self { webview })
    }
    pub fn resize(&self, w: u32, h: u32) {
        let _ = self.webview.set_bounds(Rect {
            position: LogicalPosition::new(0, 0).into(),
            size: LogicalSize::new(w, h).into(),
        });
    }
    pub fn push_toasts(&self, toasts: &[String]) {
        if toasts.is_empty() {
            return;
        }
        let json = serde_json::to_string(toasts).unwrap();
        let _ = self
            .webview
            .evaluate_script(&format!("window.neserToasts({json})"));
    }
}
