# lowui

A native GUI library for Rust that uses **under 10 MB of RAM**, including a glass (acrylic) window, an image, text input and animation.

lowui draws its widgets on the CPU and lets the operating system do the glass blur. It never loads a browser engine (unlike Electron or Tauri) or a GPU API (unlike Vulkan/OpenGL toolkits), and those two are where most desktop-app memory goes.

> Status: early (0.2). Windows 10/11 only for now. The API will change. Needs Rust 1.85 or newer.

## Measured numbers

The `gallery` example: sidebar, glass panels, text field, a 1280×720 image, slider, button and an animated element in a 1100×720 window. Measured on an Intel Iris Xe laptop with `tools/measure.ps1`. RAM is Task Manager's "Memory" column.

| Display scale | RAM | CPU idle | CPU animating (60 fps) |
|---|---|---|---|
| 100% | **8.3 MB** | 0.0% | 3–6% of one core |
| 125% | 10.0 MB | 0.0% | — |
| 150% | 12.2 MB | 0.0% | 4–7% of one core |
| 200% | 16.0 MB | 0.0% | — |

Program size: 1.6 MB (0.2, measured 2026-12-12).

The same kind of window in other stacks, measured on the same machine:

| Stack | RAM |
|---|---|
| Tauri (WebView2) app, dev mode | ~520 MB |
| Raven (C + Vulkan) examples | 32–41 MB |
| lowui gallery | 8.3 MB |

## How it stays small

- **No GPU driver.** Loading any GPU API costs ~30 MB of driver memory per process. lowui draws with [tiny-skia](https://github.com/RazrFalcon/tiny-skia) on the CPU.
- **Glass from the OS.** Acrylic and Mica come from Windows (DWM), so the blur costs the app nothing.
- **One screen buffer.** Each frame, lowui diffs the draw commands against the previous frame and repaints only the changed areas into a scratch buffer of just that size.
- **Sleeps when nothing changes.** No frame loop: it redraws only on input, or when a widget asks (animation, cursor blink).
- **Lazy fonts.** It uses the system font, and only glyphs actually drawn are rasterised.

## Quick start

```rust
use lowui::*;

fn main() {
    let mut count = 0;
    run(WindowOptions::default(), move |ui: &mut Ui| {
        let mut area = ui.rect().shrink(20.0);
        if ui.button(area.cut_top(40.0).with_size(160.0, 40.0), "Click").clicked {
            count += 1;
        }
        area.cut_top(12.0);
        ui.label(area.cut_top(40.0), &format!("Clicked {count} times"));
    });
}
```

Run the full example: `cargo run --release --example gallery` (add `anim` to start animating).

## What's in 0.1

- Window with Acrylic / Mica / no backdrop, dark title bar, per-monitor DPI.
- Layout by cutting rectangles: `cut_left/right/top/bottom`, `shrink`, `center`.
- Widgets: `panel`, `label`, `text`, `button`, `nav_item`, `slider`, `text_input` (typing, Backspace/Delete, arrows, Home/End, Ctrl+C/V), `image`.
- Drawing: `fill`, `stroke`, `circle`, with rounded corners.
- `Theme` holds every colour and size in one place.

## Not yet

IME composition placement, keyboard focus traversal, screen readers, macOS and Linux.

## Measuring

`powershell -File tools\measure.ps1` builds the release example and prints RAM/CPU at 100–200% scale. `LOWUI_STATS=1` shows frames/s, repainted pixels per frame and frame cost in the title bar.

## Licence

Licensed under either of [MIT](https://github.com/E-verything/lowUI/blob/main/LICENSE-MIT) or [Apache-2.0](https://github.com/E-verything/lowUI/blob/main/LICENSE-APACHE), at your option. Copyright Soumyadip Giri. Keep the [NOTICE](https://github.com/E-verything/lowUI/blob/main/NOTICE) file in redistributions.
