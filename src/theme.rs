#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Win32 COLORREF (0x00BBGGRR) for GDI SetTextColor
    pub const fn to_colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }

    /// 32-bit BGRA word for DIBSection
    pub const fn to_bgra(self) -> u32 {
        (self.b as u32) | ((self.g as u32) << 8) | ((self.r as u32) << 16) | 0xFF00_0000
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppTheme {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_canvas: Color,
    pub bg_sidebar: Color,
    pub bg_card: Color,
    pub bg_card_hover: Color,
    pub bg_row_alt: Color,
    pub bg_selected: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub cpu_color: Color,
    pub mem_color: Color,
    pub disk_color: Color,
    pub net_color: Color,
    pub gpu_color: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub chart_bg: Color,
    pub chart_grid: Color,
    pub input_bg: Color,
    pub white: Color,
}

impl AppTheme {
    pub fn palette(self) -> Palette {
        match self {
            AppTheme::Dark => Palette {
                bg_canvas: Color::rgb(22, 24, 29),
                bg_sidebar: Color::rgb(27, 29, 35),
                bg_card: Color::rgb(33, 36, 43),
                bg_card_hover: Color::rgb(42, 46, 55),
                bg_row_alt: Color::rgb(28, 31, 37),
                bg_selected: Color::rgba(76, 138, 226, 48),
                border: Color::rgb(52, 56, 66),
                border_subtle: Color::rgb(41, 45, 54),
                text_primary: Color::rgb(236, 239, 244),
                text_secondary: Color::rgb(168, 176, 190),
                text_muted: Color::rgb(138, 146, 162),
                accent: Color::rgb(76, 138, 226),
                accent_hover: Color::rgb(96, 154, 236),
                accent_soft: Color::rgba(76, 138, 226, 32),
                cpu_color: Color::rgb(88, 156, 236),
                mem_color: Color::rgb(116, 168, 228),
                disk_color: Color::rgb(92, 172, 184),
                net_color: Color::rgb(132, 158, 206),
                gpu_color: Color::rgb(104, 178, 214),
                danger: Color::rgb(220, 82, 82),
                danger_soft: Color::rgba(220, 82, 82, 36),
                success: Color::rgb(74, 182, 120),
                success_soft: Color::rgba(74, 182, 120, 30),
                warning: Color::rgb(218, 158, 56),
                chart_bg: Color::rgb(25, 28, 34),
                chart_grid: Color::rgba(148, 158, 176, 22),
                input_bg: Color::rgb(26, 29, 35),
                white: Color::rgb(255, 255, 255),
            },
            AppTheme::Light => Palette {
                bg_canvas: Color::rgb(245, 246, 248),
                bg_sidebar: Color::rgb(236, 239, 244),
                bg_card: Color::rgb(255, 255, 255),
                bg_card_hover: Color::rgb(242, 244, 248),
                bg_row_alt: Color::rgb(249, 250, 252),
                bg_selected: Color::rgba(47, 108, 204, 30),
                border: Color::rgb(214, 219, 228),
                border_subtle: Color::rgb(229, 233, 240),
                text_primary: Color::rgb(24, 27, 34),
                text_secondary: Color::rgb(84, 92, 108),
                text_muted: Color::rgb(98, 107, 124),
                accent: Color::rgb(47, 108, 204),
                accent_hover: Color::rgb(37, 92, 184),
                accent_soft: Color::rgba(47, 108, 204, 24),
                cpu_color: Color::rgb(47, 108, 204),
                mem_color: Color::rgb(68, 122, 196),
                disk_color: Color::rgb(42, 132, 146),
                net_color: Color::rgb(88, 114, 168),
                gpu_color: Color::rgb(52, 128, 178),
                danger: Color::rgb(204, 56, 56),
                danger_soft: Color::rgba(204, 56, 56, 24),
                success: Color::rgb(36, 148, 86),
                success_soft: Color::rgba(36, 148, 86, 24),
                warning: Color::rgb(196, 132, 28),
                chart_bg: Color::rgb(248, 250, 252),
                chart_grid: Color::rgba(100, 112, 132, 26),
                input_bg: Color::rgb(255, 255, 255),
                white: Color::rgb(255, 255, 255),
            },
        }
    }

    pub fn heatmap_color(self, percent: f32) -> Option<Color> {
        if percent < 4.0 {
            return None;
        }
        let dark = self == AppTheme::Dark;
        if percent >= 50.0 {
            Some(Color::rgba(220, 82, 82, if dark { 54 } else { 40 }))
        } else if percent >= 25.0 {
            Some(Color::rgba(218, 140, 56, if dark { 42 } else { 32 }))
        } else if percent >= 10.0 {
            Some(Color::rgba(218, 165, 64, if dark { 28 } else { 22 }))
        } else {
            Some(Color::rgba(148, 163, 184, if dark { 18 } else { 16 }))
        }
    }
}
