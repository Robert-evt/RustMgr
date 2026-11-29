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
                bg_canvas: Color::rgb(15, 18, 24),
                bg_sidebar: Color::rgb(20, 24, 32),
                bg_card: Color::rgb(26, 31, 41),
                bg_card_hover: Color::rgb(35, 41, 54),
                bg_row_alt: Color::rgb(21, 25, 34),
                bg_selected: Color::rgba(56, 130, 246, 68),
                border: Color::rgb(46, 54, 70),
                border_subtle: Color::rgb(34, 40, 52),
                text_primary: Color::rgb(238, 242, 250),
                text_secondary: Color::rgb(164, 176, 198),
                text_muted: Color::rgb(112, 124, 146),
                accent: Color::rgb(59, 130, 246),
                accent_hover: Color::rgb(82, 149, 255),
                accent_soft: Color::rgba(59, 130, 246, 42),
                cpu_color: Color::rgb(56, 189, 248),
                mem_color: Color::rgb(168, 85, 247),
                disk_color: Color::rgb(52, 211, 153),
                net_color: Color::rgb(251, 146, 60),
                gpu_color: Color::rgb(244, 114, 182),
                danger: Color::rgb(239, 68, 68),
                danger_soft: Color::rgba(239, 68, 68, 42),
                success: Color::rgb(34, 197, 94),
                success_soft: Color::rgba(34, 197, 94, 36),
                warning: Color::rgb(245, 158, 11),
                chart_bg: Color::rgb(18, 22, 30),
                chart_grid: Color::rgba(148, 163, 184, 28),
                input_bg: Color::rgb(20, 24, 33),
                white: Color::rgb(255, 255, 255),
            },
            AppTheme::Light => Palette {
                bg_canvas: Color::rgb(243, 246, 251),
                bg_sidebar: Color::rgb(234, 239, 248),
                bg_card: Color::rgb(255, 255, 255),
                bg_card_hover: Color::rgb(241, 245, 252),
                bg_row_alt: Color::rgb(248, 250, 253),
                bg_selected: Color::rgba(37, 99, 235, 36),
                border: Color::rgb(212, 221, 235),
                border_subtle: Color::rgb(230, 236, 245),
                text_primary: Color::rgb(20, 26, 38),
                text_secondary: Color::rgb(82, 95, 118),
                text_muted: Color::rgb(128, 140, 162),
                accent: Color::rgb(37, 99, 235),
                accent_hover: Color::rgb(29, 78, 216),
                accent_soft: Color::rgba(37, 99, 235, 28),
                cpu_color: Color::rgb(14, 116, 204),
                mem_color: Color::rgb(126, 34, 206),
                disk_color: Color::rgb(5, 150, 105),
                net_color: Color::rgb(217, 119, 6),
                gpu_color: Color::rgb(219, 39, 119),
                danger: Color::rgb(220, 38, 38),
                danger_soft: Color::rgba(220, 38, 38, 28),
                success: Color::rgb(22, 163, 74),
                success_soft: Color::rgba(22, 163, 74, 28),
                warning: Color::rgb(217, 119, 6),
                chart_bg: Color::rgb(248, 251, 255),
                chart_grid: Color::rgba(100, 116, 139, 34),
                input_bg: Color::rgb(255, 255, 255),
                white: Color::rgb(255, 255, 255),
            },
        }
    }

    pub fn heatmap_color(self, percent: f32) -> Option<Color> {
        if percent < 1.5 {
            return None;
        }
        let dark = self == AppTheme::Dark;
        if percent >= 50.0 {
            Some(Color::rgba(239, 68, 68, if dark { 76 } else { 54 }))
        } else if percent >= 25.0 {
            Some(Color::rgba(249, 115, 22, if dark { 64 } else { 46 }))
        } else if percent >= 8.0 {
            Some(Color::rgba(245, 158, 11, if dark { 46 } else { 34 }))
        } else {
            Some(Color::rgba(234, 179, 8, if dark { 26 } else { 22 }))
        }
    }
}
