# Changelog

All notable changes to this crate are recorded here. Add an entry under a new version heading in the same commit that bumps `version` in `Cargo.toml`.

## [Unreleased]

## [0.2.0] - 2026-12-12

First release on crates.io.

### Changed
- Text shaping uses `harfrust` instead of the unmaintained `rustybuzz` (RUSTSEC-2026-0206); glyphs, positions and metrics are identical, RAM is lower (8.6 → 8.3 MB for the gallery at 100% scale).
- Rust 2024 edition; minimum supported Rust version is 1.85.
- Non-Windows targets now fail with a clear `compile_error!` instead of a missing-module error.

### Fixed
- Win32 window state is sound when Windows re-enters the window procedure (resize during a DPI change, minimize/maximize): the state lives in a `RefCell` and re-entrant calls run after the borrow ends.

### Added
- Documentation for every public item, and a `# Panics` section on `Ui::image_size`.
- Integration tests for rectangle layout and easing curves.

[Unreleased]: https://github.com/E-verything/lowUI/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/E-verything/lowUI/releases/tag/v0.2.0
