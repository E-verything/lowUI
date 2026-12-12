use crate::{FontId, Rgba};

/// Every colour and size the built-in widgets use, in one place.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Window background; low alpha lets the OS glass show through.
    pub base: Rgba,
    /// Fill of glass panels.
    pub glass: Rgba,
    /// Border of glass panels.
    pub glass_border: Rgba,
    /// Overlay on a hovered widget.
    pub hover: Rgba,
    /// Overlay on a selected item.
    pub selected: Rgba,
    /// Primary action colour (buttons, slider fill).
    pub accent: Rgba,
    /// Accent colour while hovered.
    pub accent_hover: Rgba,
    /// Background of text fields.
    pub field: Rgba,
    /// Unfilled part of sliders and tracks.
    pub track: Rgba,
    /// Main text colour.
    pub text: Rgba,
    /// Secondary text colour.
    pub text_dim: Rgba,
    /// Placeholder text in empty fields.
    pub placeholder: Rgba,
    /// Corner radius of widgets in logical px.
    pub radius: f32,
    /// Corner radius of panels in logical px.
    pub panel_radius: f32,
    /// Default UI font (the system UI font unless replaced).
    pub font: FontId,
    /// Default text size in logical px.
    pub font_size: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            base: Rgba(14, 14, 22, 70),
            glass: Rgba(255, 255, 255, 22),
            glass_border: Rgba(255, 255, 255, 50),
            hover: Rgba(255, 255, 255, 40),
            selected: Rgba(255, 255, 255, 70),
            accent: Rgba(90, 140, 255, 170),
            accent_hover: Rgba(90, 140, 255, 220),
            field: Rgba(0, 0, 0, 60),
            track: Rgba(255, 255, 255, 50),
            text: Rgba(255, 255, 255, 255),
            text_dim: Rgba(235, 235, 245, 255),
            placeholder: Rgba(150, 150, 165, 255),
            radius: 12.0,
            panel_radius: 18.0,
            font: FontId::default(),
            font_size: 16.0,
        }
    }
}
