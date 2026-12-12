//! lowui — tiny-RAM native GUI: CPU-drawn widgets, OS-composited glass, no GPU driver, no web view.
//!
//! ```no_run
//! use lowui::*;
//! let mut count = 0;
//! run(WindowOptions::default(), move |ui: &mut Ui| {
//!     if ui.button(Rect::new(20.0, 20.0, 160.0, 40.0), "Click").clicked {
//!         count += 1;
//!     }
//!     ui.label(Rect::new(200.0, 20.0, 200.0, 40.0), &format!("Clicked {count} times"));
//! });
//! ```

mod anim;
mod font;
mod geom;
mod paint;
mod render;
mod textarea;
mod theme;
mod ui;

#[cfg(windows)]
#[path = "platform/windows.rs"]
mod platform;

#[cfg(not(windows))]
compile_error!("lowui currently supports only Windows 10/11");

pub use anim::{Ease, cubic_bezier};
pub use font::{FontId, TextStyle};
pub use geom::{Rect, Rgba};
pub use paint::{Brush, Filter, Shadow};
pub use textarea::TextAreaStyle;
pub use theme::Theme;
pub use ui::{Blend, FieldResponse, FieldStyle, ImageId, Response, Ui, Waker};

/// Your application: describe the whole window every time `view` is called.
pub trait App {
    /// Draws the whole window for one frame. Any `FnMut(&mut Ui)` closure implements this.
    fn view(&mut self, ui: &mut Ui);
}

impl<F: FnMut(&mut Ui)> App for F {
    fn view(&mut self, ui: &mut Ui) {
        self(ui);
    }
}

/// Window background material, composited by the OS at no RAM cost to the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    /// No material; the window background is opaque.
    None,
    /// Windows 11 Mica: a subtle tint of the desktop wallpaper.
    Mica,
    /// Windows 11 Acrylic: blurred see-through glass.
    #[default]
    Acrylic,
}

/// How the window is created; start from `WindowOptions::default()`.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    /// Window title.
    pub title: String,
    /// Client width in logical pixels.
    pub width: f32,
    /// Client height in logical pixels.
    pub height: f32,
    /// Background material.
    pub backdrop: Backdrop,
    /// false = no OS title bar; draw your own and mark it with [`Ui::drag_area`].
    pub decorations: bool,
    /// Smallest width the user can resize to, in logical pixels.
    pub min_width: f32,
    /// Smallest height the user can resize to, in logical pixels.
    pub min_height: f32,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "lowui".into(),
            width: 800.0,
            height: 600.0,
            backdrop: Backdrop::Acrylic,
            decorations: true,
            min_width: 200.0,
            min_height: 150.0,
        }
    }
}

/// Opens the window and runs until it is closed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "public signature kept stable; changing it is a breaking release"
)]
pub fn run(opts: WindowOptions, app: impl App + 'static) {
    platform::run(&opts, Box::new(app));
}
