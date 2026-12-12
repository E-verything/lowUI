//! Every built-in widget in a photo-tool layout; also the RAM/CPU benchmark scene.
#![windows_subsystem = "windows"]
use lowui::{App, Backdrop, ImageId, Rect, Rgba, TextStyle, Ui, WindowOptions, run};

const NAV: [&str; 5] = ["Resize", "Convert", "Compress", "Adjust", "Export"];
const DOT_RADIUS: f32 = 28.0;

struct Gallery {
    selected: usize,
    name: String,
    brightness: f32,
    animate: bool,
    photo: Option<ImageId>,
}

/// 1280×720 checkerboard gradient standing in for a loaded photo.
fn sample_photo() -> Vec<u8> {
    let (w, h) = (1280u32, 720u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = (((x / 40) + (y / 40)) % 2) as u8 * 30;
            px.extend_from_slice(&[
                (x * 255 / w) as u8 / 2 + v,
                (y * 255 / h) as u8 / 2 + 60,
                150 + v,
                255,
            ]);
        }
    }
    px
}

impl App for Gallery {
    fn view(&mut self, ui: &mut Ui) {
        let photo = *self
            .photo
            .get_or_insert_with(|| ui.add_image(1280, 720, &sample_photo()));
        let t = ui.theme();
        let mut win = ui.rect().shrink(10.0);

        let mut side = win.cut_left(200.0);
        ui.panel(side);
        ui.text(
            side.x + 18.0,
            side.y + 38.0,
            "Photo Tools",
            &TextStyle::new(t.font, 22.0, t.text),
        );
        side.cut_top(60.0);
        for (i, label) in NAV.iter().enumerate() {
            let r = side.cut_top(48.0).shrink(4.0);
            let r = Rect::new(side.x + 10.0, r.y, 180.0, 40.0);
            if ui.nav_item(r, label, i == self.selected).clicked {
                self.selected = i;
            }
        }

        win.cut_left(15.0);
        let mut bar = win.cut_bottom(70.0);
        ui.panel(win);
        let mut main = win.shrink(16.0);
        let field = main.cut_top(38.0).with_size(380.0, 38.0);
        ui.text_input(field, "file-name", &mut self.name, "File name...");
        main.cut_top(16.0);
        let shown = ui.image(main, photo);
        let b = ((self.brightness - 0.5) * 240.0) as i32;
        if b != 0 {
            let tint = if b > 0 {
                Rgba(255, 255, 255, b as u8)
            } else {
                Rgba(0, 0, 0, (-b) as u8)
            };
            ui.fill(shown, 0.0, tint);
        }
        if self.animate {
            let s = ui.time();
            let (cx, cy) = (
                shown.x + shown.w / 2.0 + (s * 2.0).cos() * shown.w * 0.3,
                shown.y + shown.h / 2.0 + (s * 3.0).sin() * shown.h * 0.3,
            );
            ui.circle(cx, cy, DOT_RADIUS, Rgba(120, 180, 255, 200));
            ui.request_frame();
        }

        bar.cut_top(14.0);
        let button = bar.cut_left(150.0).with_size(150.0, 40.0);
        if ui
            .button(button, if self.animate { "Stop" } else { "Animate" })
            .clicked
        {
            self.animate = !self.animate;
        }
        bar.cut_left(30.0);
        let slider = bar.cut_left(320.0);
        ui.slider(slider.center(320.0, 12.0), &mut self.brightness);
        bar.cut_left(24.0);
        ui.label(
            bar.with_size(200.0, 40.0),
            &format!("Brightness {}%", (self.brightness * 100.0).round()),
        );
    }
}

fn main() {
    let app = Gallery {
        selected: 0,
        name: String::new(),
        brightness: 0.5,
        animate: std::env::args().any(|a| a == "anim"),
        photo: None,
    };
    run(
        WindowOptions {
            title: "lowui gallery".into(),
            width: 1100.0,
            height: 720.0,
            backdrop: Backdrop::Acrylic,
            ..WindowOptions::default()
        },
        app,
    );
}
