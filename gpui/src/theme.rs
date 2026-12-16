//! NeoTV design tokens, ported one-to-one from `src/routes/layout.css`.
//!
//! Dark is the reference. The palette keeps the same hierarchy as the web
//! build: a grey window, lifted cards, a label ramp, hairlines, and one amber
//! accent reserved for playback, progress, selection and menu highlight.

use gpui::{Hsla, Pixels, px, rgb};

fn hx(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn ha(hex: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = rgb(hex).into();
    color.a = alpha;
    color
}

#[derive(Clone)]
pub struct Theme {
    /// Multiplier from the user's 界面缩放 setting (0.9 / 1 / 1.1 / 1.25).
    pub scale: f32,
    pub dark: bool,

    pub bg: Hsla,
    pub bg_elev: Hsla,
    pub bg_elev_2: Hsla,

    pub label: Hsla,
    pub label_2: Hsla,
    pub label_3: Hsla,
    pub label_4: Hsla,

    pub sep: Hsla,
    pub sep_strong: Hsla,
    pub fill: Hsla,
    pub fill_2: Hsla,
    pub fill_3: Hsla,

    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_label: Hsla,
    pub accent_text: Hsla,

    pub good: Hsla,
    pub warn: Hsla,
    pub bad: Hsla,
    pub bad_text: Hsla,

    pub glass: Hsla,
    pub glass_strong: Hsla,
    pub glass_line: Hsla,
    pub glass_highlight: Hsla,
    pub glass_shadow: Hsla,

    pub menu_bg: Hsla,
    pub seg_thumb: Hsla,
    pub selection: Hsla,

    /// Full-strength black used only by the player surface.
    pub player_bg: Hsla,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark(1.0)
    }
}

impl Theme {
    pub fn dark(scale: f32) -> Self {
        Self {
            scale,
            dark: true,
            bg: hx(0x141416),
            bg_elev: hx(0x1f1f21),
            bg_elev_2: hx(0x2a2a2c),

            label: hx(0xf5f5f7),
            label_2: ha(0xebebf5, 0.74),
            label_3: ha(0xebebf5, 0.64),
            label_4: ha(0xebebf5, 0.24),

            sep: ha(0xffffff, 0.09),
            sep_strong: ha(0xffffff, 0.16),
            fill: ha(0xffffff, 0.07),
            fill_2: ha(0xffffff, 0.11),
            fill_3: ha(0xffffff, 0.18),

            accent: hx(0xff9f0a),
            accent_soft: ha(0xff9f0a, 0.16),
            accent_label: hx(0x180c00),
            accent_text: hx(0xffb340),

            good: hx(0x32d74b),
            warn: hx(0xff9f0a),
            bad: hx(0xd93025),
            bad_text: hx(0xff6961),

            // GPUI has no backdrop blur, so the glass materials follow the
            // Tauri lean profile: solid elevated surfaces instead of tinted
            // translucency (details behind never read as sharp ghosting).
            glass: hx(0x2a2a2c),
            glass_strong: hx(0x2a2a2c),
            glass_line: ha(0xffffff, 0.10),
            glass_highlight: ha(0xffffff, 0.12),
            glass_shadow: ha(0x000000, 0.55),

            menu_bg: hx(0x1f1f21),
            seg_thumb: ha(0xffffff, 0.22),
            selection: ha(0xff9f0a, 0.30),
            player_bg: hx(0x000000),
        }
    }

    pub fn light(scale: f32) -> Self {
        Self {
            scale,
            dark: false,
            bg: hx(0xe9e9ec),
            bg_elev: hx(0xffffff),
            bg_elev_2: hx(0xefeff0),

            label: hx(0x1d1d1f),
            label_2: hx(0x55555c),
            label_3: hx(0x616168),
            label_4: ha(0x3c3c43, 0.22),

            sep: ha(0x000000, 0.09),
            sep_strong: ha(0x000000, 0.16),
            fill: ha(0x787880, 0.10),
            fill_2: ha(0x787880, 0.16),
            fill_3: ha(0x787880, 0.24),

            accent: hx(0xe8890c),
            accent_soft: ha(0xe8890c, 0.14),
            accent_label: hx(0x1b0e00),
            accent_text: hx(0x8f4a00),

            good: hx(0x1e8a3e),
            warn: hx(0xb25000),
            bad: hx(0xc41222),
            bad_text: hx(0xb81020),

            glass: hx(0xefeff0),
            glass_strong: hx(0xefeff0),
            glass_line: ha(0x000000, 0.08),
            glass_highlight: ha(0xffffff, 0.95),
            glass_shadow: ha(0x000000, 0.12),

            menu_bg: hx(0xffffff),
            seg_thumb: hx(0xffffff),
            selection: ha(0xe8890c, 0.26),
            player_bg: hx(0x000000),
        }
    }

    /// Scale a design-space pixel value by the UI scale.
    pub fn s(&self, value: f32) -> Pixels {
        px(value * self.scale)
    }

    /// Page gutter: 16 / 24 / 32 by breakpoint.
    pub fn page_x(&self, viewport_width: f32) -> Pixels {
        let base = if viewport_width < 640.0 {
            16.0
        } else if viewport_width < 1024.0 {
            24.0
        } else {
            32.0
        };
        self.s(base)
    }
}

/// Type scale helpers. Each returns the size in scaled pixels.
impl Theme {
    pub fn title_1(&self) -> Pixels {
        self.s(28.0)
    }
    pub fn title_2(&self) -> Pixels {
        self.s(22.0)
    }
    pub fn title_3(&self) -> Pixels {
        self.s(17.0)
    }
    pub fn headline(&self) -> Pixels {
        self.s(14.0)
    }
    pub fn body(&self) -> Pixels {
        self.s(13.0)
    }
    pub fn subhead(&self) -> Pixels {
        self.s(12.0)
    }
    pub fn footnote(&self) -> Pixels {
        self.s(11.0)
    }
    pub fn caption(&self) -> Pixels {
        self.s(10.0)
    }
}
