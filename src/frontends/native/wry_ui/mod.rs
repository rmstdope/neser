//! nr-b65j spike: a wry webview showing toasts for the winit game window.
//! Only UI state (toast strings as JSON) crosses the bridge, never frames.
//! macOS: transparent child webview over the game window.
//! Linux: a separate GTK window beside the game (wry cannot child a winit window on Wayland).
use raw_window_handle::HasWindowHandle;
use wry::WebView;

fn page() -> String {
    include_str!("index.html").replace("/*TOAST_JS*/", include_str!("toast_overlay.js"))
}

pub struct WryUi {
    webview: WebView,
    #[cfg(target_os = "linux")]
    _window: gtk::Window,
}

#[cfg(not(target_os = "linux"))]
impl WryUi {
    pub fn new<W: HasWindowHandle>(window: &W, w: u32, h: u32) -> Result<Self, String> {
        use wry::{
            Rect, WebViewBuilder,
            dpi::{LogicalPosition, LogicalSize},
        };
        let webview = WebViewBuilder::new()
            .with_transparent(true)
            .with_html(page())
            .with_bounds(Rect {
                position: LogicalPosition::new(0, 0).into(),
                size: LogicalSize::new(w, h).into(),
            })
            .build_as_child(window)
            .map_err(|e| format!("wry: {e}"))?;
        Ok(Self { webview })
    }
    pub fn resize(&self, w: u32, h: u32) {
        use wry::{
            Rect,
            dpi::{LogicalPosition, LogicalSize},
        };
        let _ = self.webview.set_bounds(Rect {
            position: LogicalPosition::new(0, 0).into(),
            size: LogicalSize::new(w, h).into(),
        });
    }
    pub fn pump(&self) {}
}

#[cfg(target_os = "linux")]
impl WryUi {
    pub fn new<W: HasWindowHandle>(_window: &W, _w: u32, _h: u32) -> Result<Self, String> {
        use gtk::prelude::*;
        use wry::{WebViewBuilder, WebViewBuilderExtUnix};
        gtk::init().map_err(|e| format!("gtk init: {e}"))?;
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("NESER UI (wry spike)");
        window.set_default_size(480, 160);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        let webview = WebViewBuilder::new()
            .with_html(page())
            .build_gtk(&fixed)
            .map_err(|e| format!("wry: {e}"))?;
        window.show_all();
        Ok(Self {
            webview,
            _window: window,
        })
    }
    pub fn resize(&self, _w: u32, _h: u32) {}
    /// GTK has no loop of its own here: drain its events from winit's about_to_wait.
    pub fn pump(&self) {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
}

impl WryUi {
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
