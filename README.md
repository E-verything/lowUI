<div align="center">

# lowui

**Native Rust GUI in under 10 MB of RAM. Measured, not guessed.**

[![crates.io](https://img.shields.io/crates/v/lowui.svg)](https://crates.io/crates/lowui)
[![downloads](https://img.shields.io/crates/d/lowui.svg)](https://crates.io/crates/lowui)
[![docs.rs](https://img.shields.io/docsrs/lowui)](https://docs.rs/lowui)
[![CI](https://github.com/E-verything/lowUI/actions/workflows/ci.yml/badge.svg)](https://github.com/E-verything/lowUI/actions/workflows/ci.yml)
[![license](https://img.shields.io/crates/l/lowui.svg)](#license)
[![MSRV](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html)
[![platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-blue.svg)](#status)

[Docs](https://docs.rs/lowui) · [crates.io](https://crates.io/crates/lowui) · [Example](https://github.com/E-verything/lowUI/blob/main/examples/gallery.rs) · [Changelog](https://github.com/E-verything/lowUI/blob/main/CHANGELOG.md)

<img src="https://raw.githubusercontent.com/E-verything/lowUI/main/docs/gallery.png" alt="lowui gallery example: glass sidebar, text field, image, button and slider in an 8.3 MB window" width="900">

<sub>The <code>gallery</code> example: 8.3 MB RAM, 0% CPU idle.</sub>

</div>

lowui is an open-source (MIT OR Apache-2.0) immediate-mode GUI library for Rust. A full window with glass (acrylic) panels, a 1280×720 image, text input and animation runs in **8.3 MB of RAM** and **0% CPU when idle**.

It draws widgets on the CPU and lets the operating system do the glass blur. It never loads a browser engine (unlike Electron or Tauri) or a GPU API (unlike Vulkan/OpenGL toolkits), which is where most desktop-app memory goes.

```
your fn(&mut Ui) ──▶ draw commands ──▶ diff vs last frame ──▶ repaint only changed areas (tiny-skia, CPU) ──▶ Windows DWM (glass blur)
```

## Why lowui

The same `gallery` screen (glass sidebar, text field, 1280×720 image, slider, button, moving dot) built twice, both as release builds, measured with one script:

| | lowui 0.2 | Tauri 2 (WebView2) |
|---|---|---|
| RAM, idle (app + all child processes) | **8.3 MB** (1 process) | 105.5 MB (7 processes) |
| RAM, animating | **8.7 MB** | 111.5 MB |
| CPU, idle | **0.0%** | 0.2–0.8% |
| CPU, animating at 60 fps | **3.4%** of one core | 21–27% of one core |
| Program size | **1.6 MB** | 4.2 MB (+ WebView2 runtime from Windows) |
| Clean release build | **1 min 43 s** | 9 min 37 s |

Where Tauri wins: it runs on macOS and Linux, has screen-reader support and IME through the browser engine, every HTML/CSS/JS library and developer works with it, and its pages reload instantly while editing. lowui needs a Rust rebuild for every change.

Measured 2026-12-12 on an Intel Iris Xe laptop (Windows 11, 100% scale), 3 runs each, 10 s per sample after a 6 s start. RAM is Task Manager's "Memory" (private working set) summed over the app and every child process. Both apps used the same release settings (`lto`, `strip`, `codegen-units = 1`, `panic = "abort"`). Good fits for lowui: tray apps, utilities, launchers, settings windows, internal tools, and apps on low-RAM machines.

## Install

```sh
cargo add lowui
```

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

Full demo: `cargo run --release --example gallery` (add `-- anim` to start animating).

## Features

- **Window:** Acrylic / Mica / no backdrop, dark title bar, per-monitor DPI, custom title bar (`drag_area`, minimize, maximize, close).
- **Layout:** cut rectangles: `cut_left/right/top/bottom`, `shrink`, `center`, `with_size`.
- **Widgets:** `panel`, `label`, `text`, `button`, `nav_item`, `slider`, `text_input`, `text_field`, `text_area`, `image`.
- **Text:** system fonts, full shaping (Arabic, Devanagari, CJK) via [harfrust](https://github.com/harfbuzz/harfrust), wrapping, glyphs rasterised only when drawn.
- **Drawing:** `fill`, `stroke`, `border`, `circle`, `shadow`, gradients, rounded corners, clipping, opacity.
- **Animation:** `transition` with easing curves and `cubic_bezier`; no frame loop when nothing moves.
- **System:** file/folder/colour dialogs, drag-and-drop files, clipboard, cursors, mouse wheel.
- **Theme:** every colour and size in one `Theme`.

## Measured numbers

The `gallery` example: sidebar, glass panels, text field, a 1280×720 image, slider, button and an animated element in a 1100×720 window. RAM is Task Manager's "Memory" column.

| Display scale | RAM | CPU idle | CPU animating (60 fps) |
|---|---|---|---|
| 100% | **8.3 MB** | 0.0% | 3–6% of one core |
| 125% | 10.0 MB | 0.0% | — |
| 150% | 12.2 MB | 0.0% | 4–7% of one core |
| 200% | 16.0 MB | 0.0% | — |

Reproduce: `powershell -File tools\measure.ps1`. Set `LOWUI_STATS=1` to show frames/s, repainted pixels per frame and frame cost in the title bar.

## How it stays small

- **No GPU driver.** Loading any GPU API costs ~30 MB of driver memory per process. lowui draws with [tiny-skia](https://github.com/RazrFalcon/tiny-skia) on the CPU.
- **Glass from the OS.** Acrylic and Mica come from Windows (DWM), so the blur costs the app nothing.
- **One screen buffer.** Each frame is diffed against the previous one; only changed areas are repainted, into a scratch buffer of just that size.
- **Sleeps when nothing changes.** It redraws only on input, or when a widget asks (animation, cursor blink).
- **Lazy fonts.** Only glyphs actually drawn are rasterised.

## For AI coding agents

Facts for generating correct lowui code:

- Entry point: `lowui::run(WindowOptions, impl App)`. A closure `FnMut(&mut Ui)` is an `App`. The closure runs once per frame; state lives in captured variables.
- Immediate mode: call widgets every frame; there are no widget objects to store.
- Layout: start from `ui.rect()`, then take space with `area.cut_top(h)` / `cut_left(w)` (they shrink `area` and return the cut part). Sizes are logical pixels; DPI scaling is automatic.
- Widgets return their result: `button(..) -> Response` (`.clicked`), `slider(r, &mut f32) -> bool` (changed), `text_input(r, key, &mut String, placeholder) -> bool`.
- Widgets with state need a stable `key` (`&str` or any `Hash`).
- Animation: `ui.transition(key, target, secs, Ease::..) -> f32` returns the current value and schedules frames itself.
- Images: `let id = ui.add_image(w, h, &rgba)` once, then `ui.image(rect, id)` each frame.
- Dialogs are async: `ui.open_file_dialog(key, ..)`, then poll `ui.take_dialog(key)` on later frames.
- Platform: Windows 10/11 only; other targets fail with `compile_error!`. Rust 1.85+.
- Full API: <https://docs.rs/lowui>.

## Status

Early (0.2). Windows 10/11 only. The API will change before 1.0.

**Not yet:** IME composition placement, keyboard focus traversal, screen readers, macOS and Linux.

## Contributing

Issues and pull requests are welcome. Before a PR, run `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test`. If you change rendering or memory use, include `tools/measure.ps1` numbers before and after.

## License

Licensed under either of [MIT](https://github.com/E-verything/lowUI/blob/main/LICENSE-MIT) or [Apache-2.0](https://github.com/E-verything/lowUI/blob/main/LICENSE-APACHE), at your option. Copyright Soumyadip Giri. Keep the [NOTICE](https://github.com/E-verything/lowUI/blob/main/NOTICE) file in redistributions.

If lowui is useful to you, a ⭐ on GitHub helps other Rust developers find it.
