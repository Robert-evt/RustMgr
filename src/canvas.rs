use std::path::Path;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateRectRgn, DeleteDC,
    DeleteObject, DrawTextW, GdiFlush, SelectClipRgn, SelectObject, SetBkMode, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, FF_DONTCARE, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
    HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL, HICON};

use crate::png::save_bgra_png;
use crate::theme::{Color, Palette};

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub const fn inset(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: if self.w > dx * 2 { self.w - dx * 2 } else { 0 },
            h: if self.h > dy * 2 { self.h - dy * 2 } else { 0 },
        }
    }

    pub fn intersect(self, other: Rect) -> Rect {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum FontKind {
    Regular11,
    Regular12,
    Regular13,
    Regular14,
    Semi12,
    Semi13,
    Semi14,
    Bold15,
    Bold18,
    Bold22,
    Mono12,
    Mono13,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub enum NavIcon {
    Processes,
    Performance,
    History,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

pub struct Canvas {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    clip: Rect,
    fonts: [HFONT; 12],
}

unsafe fn build_scaled_fonts(scale: f32) -> [HFONT; 12] {
    let sc = |px: i32| ((px as f32 * scale).round() as i32).max(8);
    [
        make_font("Segoe UI", sc(14), FW_NORMAL as i32),   // Regular11
        make_font("Segoe UI", sc(15), FW_NORMAL as i32),   // Regular12
        make_font("Segoe UI", sc(16), FW_NORMAL as i32),   // Regular13
        make_font("Segoe UI", sc(17), FW_NORMAL as i32),   // Regular14
        make_font("Segoe UI", sc(15), FW_SEMIBOLD as i32), // Semi12
        make_font("Segoe UI", sc(16), FW_SEMIBOLD as i32), // Semi13
        make_font("Segoe UI", sc(17), FW_SEMIBOLD as i32), // Semi14
        make_font("Segoe UI", sc(19), FW_BOLD as i32),     // Bold15
        make_font("Segoe UI", sc(23), FW_BOLD as i32),     // Bold18
        make_font("Segoe UI", sc(28), FW_BOLD as i32),     // Bold22
        make_font("Consolas", sc(14), FW_NORMAL as i32),   // Mono12
        make_font("Consolas", sc(15), FW_NORMAL as i32),   // Mono13
    ]
}

impl Canvas {
    pub fn new(width: i32, height: i32, scale: f32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let scale = scale.clamp(1.0, 3.0);
        unsafe {
            let mem_dc = CreateCompatibleDC(std::ptr::null_mut());
            SetBkMode(mem_dc, TRANSPARENT as i32);
            let (bitmap, bits) = create_dib(mem_dc, w, h);
            let old_bitmap = SelectObject(mem_dc, bitmap as HGDIOBJ);
            let fonts = build_scaled_fonts(scale);
            Self {
                mem_dc,
                bitmap,
                old_bitmap,
                bits,
                width: w,
                height: h,
                scale,
                clip: Rect::new(0, 0, w, h),
                fonts,
            }
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        let s = scale.clamp(1.0, 3.0);
        if (s - self.scale).abs() < 0.01 {
            return;
        }
        unsafe {
            for f in self.fonts {
                if !f.is_null() {
                    DeleteObject(f as HGDIOBJ);
                }
            }
            self.fonts = build_scaled_fonts(s);
        }
        self.scale = s;
    }

    #[inline]
    fn sc_i(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    #[inline]
    fn sc_f(&self, v: f32) -> f32 {
        v * self.scale
    }

    #[inline]
    fn sc_rect(&self, r: Rect) -> Rect {
        let x0 = self.sc_i(r.x);
        let y0 = self.sc_i(r.y);
        let x1 = self.sc_i(r.right());
        let y1 = self.sc_i(r.bottom());
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.width && h == self.height {
            return;
        }
        unsafe {
            SelectObject(self.mem_dc, self.old_bitmap);
            DeleteObject(self.bitmap as HGDIOBJ);
            let (bitmap, bits) = create_dib(self.mem_dc, w, h);
            self.old_bitmap = SelectObject(self.mem_dc, bitmap as HGDIOBJ);
            self.bitmap = bitmap;
            self.bits = bits;
            self.width = w;
            self.height = h;
            self.clip = Rect::new(0, 0, w, h);
        }
    }

    pub fn set_clip(&mut self, r: Rect) {
        let full = Rect::new(0, 0, self.width, self.height);
        self.clip = full.intersect(self.sc_rect(r));
    }

    pub fn reset_clip(&mut self) {
        self.clip = Rect::new(0, 0, self.width, self.height);
    }

    #[inline]
    fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize) }
    }

    #[inline]
    fn pixels(&self) -> &[u32] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize) }
    }

    pub fn clear(&mut self, color: Color) {
        let bgra = color.to_bgra();
        self.pixels_mut().fill(bgra);
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, color: Color, cov: f32) {
        if x < self.clip.x || x >= self.clip.right() || y < self.clip.y || y >= self.clip.bottom() {
            return;
        }
        let a = ((color.a as f32) * cov.clamp(0.0, 1.0)) as u32;
        if a == 0 {
            return;
        }
        let idx = (y * self.width + x) as usize;
        let buf = self.pixels_mut();
        if a >= 255 {
            buf[idx] = color.to_bgra();
            return;
        }
        let dst = buf[idx];
        let db = dst & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let inv = 255 - a;
        let rb = (color.b as u32 * a + db * inv) / 255;
        let rg = (color.g as u32 * a + dg * inv) / 255;
        let rr = (color.r as u32 * a + dr * inv) / 255;
        buf[idx] = rb | (rg << 8) | (rr << 16) | 0xFF00_0000;
    }

    pub fn fill_rect(&mut self, r: Rect, color: Color) {
        let clipped = self.sc_rect(r).intersect(self.clip);
        if clipped.w <= 0 || clipped.h <= 0 || color.a == 0 {
            return;
        }
        if color.a == 255 {
            let bgra = color.to_bgra();
            let stride = self.width as usize;
            let buf = self.pixels_mut();
            for y in clipped.y..clipped.bottom() {
                let row = y as usize * stride;
                let s = row + clipped.x as usize;
                let e = row + clipped.right() as usize;
                buf[s..e].fill(bgra);
            }
        } else {
            for y in clipped.y..clipped.bottom() {
                for x in clipped.x..clipped.right() {
                    self.blend_px(x, y, color, 1.0);
                }
            }
        }
    }

    pub fn fill_rounded_rect(&mut self, r: Rect, radius: f32, color: Color) {
        if r.w <= 0 || r.h <= 0 || color.a == 0 {
            return;
        }
        let sr = self.sc_rect(r);
        let rad = self.sc_f(radius).min(sr.w as f32 * 0.5).min(sr.h as f32 * 0.5).max(0.0);
        if rad < 0.5 {
            self.fill_rect(r, color);
            return;
        }
        let clipped = sr.intersect(self.clip);
        if clipped.w <= 0 || clipped.h <= 0 {
            return;
        }
        let cx = sr.x as f32 + sr.w as f32 * 0.5;
        let cy = sr.y as f32 + sr.h as f32 * 0.5;
        let hx = sr.w as f32 * 0.5 - rad;
        let hy = sr.h as f32 * 0.5 - rad;
        let ri = rad.ceil() as i32 + 1;

        for y in clipped.y..clipped.bottom() {
            let in_vert_band = y >= sr.y + ri && y < sr.bottom() - ri;
            if in_vert_band && color.a == 255 {
                let bgra = color.to_bgra();
                let row = y as usize * self.width as usize;
                let s = row + clipped.x as usize;
                let e = row + clipped.right() as usize;
                self.pixels_mut()[s..e].fill(bgra);
                continue;
            }
            let py = y as f32 + 0.5 - cy;
            let qy = (py.abs() - hy).max(0.0);
            for x in clipped.x..clipped.right() {
                let px = x as f32 + 0.5 - cx;
                let qx = (px.abs() - hx).max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() - rad;
                if dist <= -0.5 {
                    self.blend_px(x, y, color, 1.0);
                } else if dist < 0.5 {
                    self.blend_px(x, y, color, 0.5 - dist);
                }
            }
        }
    }

    pub fn stroke_rounded_rect(&mut self, r: Rect, radius: f32, border_w: f32, color: Color) {
        if r.w <= 0 || r.h <= 0 || color.a == 0 {
            return;
        }
        let sr = self.sc_rect(r);
        let border_w = self.sc_f(border_w).max(1.0);
        let rad = self.sc_f(radius).min(sr.w as f32 * 0.5).min(sr.h as f32 * 0.5).max(0.0);
        let clipped = sr.intersect(self.clip);
        if clipped.w <= 0 || clipped.h <= 0 {
            return;
        }
        let cx = sr.x as f32 + sr.w as f32 * 0.5;
        let cy = sr.y as f32 + sr.h as f32 * 0.5;
        let hx = sr.w as f32 * 0.5 - rad;
        let hy = sr.h as f32 * 0.5 - rad;
        let inner_inset = (rad + border_w + 1.5).ceil() as i32;

        for y in clipped.y..clipped.bottom() {
            let py = y as f32 + 0.5 - cy;
            let qy = (py.abs() - hy).max(0.0);
            let skip_middle = y >= sr.y + inner_inset && y < sr.bottom() - inner_inset;
            for x in clipped.x..clipped.right() {
                if skip_middle && x >= sr.x + inner_inset && x < sr.right() - inner_inset {
                    continue;
                }
                let px = x as f32 + 0.5 - cx;
                let qx = (px.abs() - hx).max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() + (px.abs() - hx).max(py.abs() - hy).min(0.0) - rad;
                // Border lies in [-border_w, 0]
                let outer_cov = (0.5 - dist).clamp(0.0, 1.0);
                let inner_cov = (dist + border_w + 0.5).clamp(0.0, 1.0);
                let cov = outer_cov.min(inner_cov);
                if cov > 0.01 {
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn card(&mut self, r: Rect, radius: f32, fill: Color, border: Color) {
        self.fill_rounded_rect(r, radius, fill);
        self.stroke_rounded_rect(r, radius, 1.0, border);
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        let cx = self.sc_f(cx);
        let cy = self.sc_f(cy);
        let radius = self.sc_f(radius);
        let x0 = (cx - radius - 1.5).floor() as i32;
        let y0 = (cy - radius - 1.5).floor() as i32;
        let x1 = (cx + radius + 1.5).ceil() as i32;
        let y1 = (cy + radius + 1.5).ceil() as i32;
        let bounds = Rect::new(x0, y0, x1 - x0, y1 - y0).intersect(self.clip);
        for y in bounds.y..bounds.bottom() {
            let dy = y as f32 + 0.5 - cy;
            for x in bounds.x..bounds.right() {
                let dx = x as f32 + 0.5 - cx;
                let d = (dx * dx + dy * dy).sqrt() - radius;
                if d < 0.5 {
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
        let cx = self.sc_f(cx);
        let cy = self.sc_f(cy);
        let radius = self.sc_f(radius);
        let half = self.sc_f(thickness) * 0.5;
        let x0 = (cx - radius - half - 1.5).floor() as i32;
        let y0 = (cy - radius - half - 1.5).floor() as i32;
        let x1 = (cx + radius + half + 1.5).ceil() as i32;
        let y1 = (cy + radius + half + 1.5).ceil() as i32;
        let bounds = Rect::new(x0, y0, x1 - x0, y1 - y0).intersect(self.clip);
        for y in bounds.y..bounds.bottom() {
            let dy = y as f32 + 0.5 - cy;
            for x in bounds.x..bounds.right() {
                let dx = x as f32 + 0.5 - cx;
                let d = ((dx * dx + dy * dy).sqrt() - radius).abs() - half;
                if d < 0.5 {
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    pub fn draw_line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: Color) {
        let x0 = self.sc_f(x0);
        let y0 = self.sc_f(y0);
        let x1 = self.sc_f(x1);
        let y1 = self.sc_f(y1);
        let half = self.sc_f(thickness) * 0.5;
        let pad = half + 1.5;
        let min_x = x0.min(x1) - pad;
        let max_x = x0.max(x1) + pad;
        let min_y = y0.min(y1) - pad;
        let max_y = y0.max(y1) + pad;
        let bounds = Rect::new(
            min_x.floor() as i32,
            min_y.floor() as i32,
            (max_x.ceil() - min_x.floor()) as i32,
            (max_y.ceil() - min_y.floor()) as i32,
        )
        .intersect(self.clip);
        if bounds.w <= 0 || bounds.h <= 0 {
            return;
        }
        let vx = x1 - x0;
        let vy = y1 - y0;
        let len_sq = vx * vx + vy * vy;

        for y in bounds.y..bounds.bottom() {
            let py = y as f32 + 0.5;
            for x in bounds.x..bounds.right() {
                let px = x as f32 + 0.5;
                let t = if len_sq > 1e-5 {
                    (((px - x0) * vx + (py - y0) * vy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dx = px - (x0 + t * vx);
                let dy = py - (y0 + t * vy);
                let d = (dx * dx + dy * dy).sqrt() - half;
                if d < 0.5 {
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    pub fn draw_chevron(&mut self, cx: f32, cy: f32, expanded: bool, color: Color) {
        if expanded {
            self.draw_line_aa(cx - 4.0, cy - 2.0, cx, cy + 2.5, 1.6, color);
            self.draw_line_aa(cx, cy + 2.5, cx + 4.0, cy - 2.0, 1.6, color);
        } else {
            self.draw_line_aa(cx - 2.0, cy - 4.0, cx + 2.5, cy, 1.6, color);
            self.draw_line_aa(cx + 2.5, cy, cx - 2.0, cy + 4.0, 1.6, color);
        }
    }

    pub fn draw_hicon(&mut self, hicon: isize, x: i32, y: i32, size: i32) {
        if hicon == 0 || size <= 0 {
            return;
        }
        let sr = self.sc_rect(Rect::new(x, y, size, size));
        if sr.intersect(self.clip).w <= 0 || sr.intersect(self.clip).h <= 0 {
            return;
        }
        unsafe {
            GdiFlush();
            let rgn = CreateRectRgn(
                self.clip.x,
                self.clip.y,
                self.clip.right(),
                self.clip.bottom(),
            );
            SelectClipRgn(self.mem_dc, rgn);
            DrawIconEx(
                self.mem_dc,
                sr.x,
                sr.y,
                hicon as HICON,
                sr.w,
                sr.h,
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            );
            SelectClipRgn(self.mem_dc, std::ptr::null_mut());
            DeleteObject(rgn as HGDIOBJ);
        }
    }

    pub fn draw_sparkline(
        &mut self,
        rect: Rect,
        samples: &[f32],
        max_val: f32,
        line_color: Color,
        palette: &Palette,
    ) {
        self.fill_rounded_rect(rect, 6.0, palette.chart_bg);
        let inner = rect.inset(2, 3);
        if inner.w <= 4 || inner.h <= 4 {
            return;
        }
        let prev_clip = self.clip;
        self.set_clip(inner);
        let safe_max = max_val.max(0.001);
        self.draw_chart_series(inner, samples, safe_max, line_color, 58, 1.8);
        self.clip = prev_clip;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_area_chart(
        &mut self,
        rect: Rect,
        samples: &[f32],
        secondary: Option<(&[f32], Color)>,
        max_val: f32,
        line_color: Color,
        palette: &Palette,
        top_right_label: Option<&str>,
        show_grid: bool,
    ) {
        self.card(rect, 8.0, palette.chart_bg, palette.border);
        let inner = rect.inset(2, 2);
        if inner.w <= 4 || inner.h <= 4 {
            return;
        }
        let prev_clip = self.clip;
        self.set_clip(inner);

        if show_grid {
            let rows = 4;
            for i in 1..rows {
                let y = inner.y + (inner.h * i) / rows;
                self.fill_rect(Rect::new(inner.x, y, inner.w, 1), palette.chart_grid);
            }
            let cols = 6;
            for i in 1..cols {
                let x = inner.x + (inner.w * i) / cols;
                self.fill_rect(Rect::new(x, inner.y, 1, inner.h), palette.chart_grid);
            }
        }

        let safe_max = max_val.max(0.001);
        self.draw_chart_series(inner, samples, safe_max, line_color, 72, 2.0);
        if let Some((sec, sec_col)) = secondary {
            self.draw_chart_series(inner, sec, safe_max, sec_col, 34, 1.6);
        }

        if let Some(lbl) = top_right_label {
            self.draw_text(
                Rect::new(inner.x, inner.y + 4, inner.w - 8, 16),
                lbl,
                FontKind::Regular11,
                palette.text_muted,
                TextAlign::Right,
            );
        }

        self.clip = prev_clip;
    }

    fn draw_chart_series(
        &mut self,
        inner: Rect,
        samples: &[f32],
        max_val: f32,
        color: Color,
        top_alpha: u8,
        stroke_w: f32,
    ) {
        if samples.len() < 2 {
            return;
        }
        let n = samples.len();
        let step_x = inner.w as f32 / (n - 1) as f32;
        let pts: Vec<(f32, f32)> = samples
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let norm = (v / max_val).clamp(0.0, 1.0);
                let x = inner.x as f32 + i as f32 * step_x;
                let y = inner.bottom() as f32 - 2.0 - norm * (inner.h as f32 - 4.0);
                (x, y)
            })
            .collect();

        // Smooth column-by-column vertical gradient fill under the polyline
        let s_inner = self.sc_rect(inner);
        let s_step_x = s_inner.w as f32 / (n - 1) as f32;
        if s_step_x > 0.0 {
            for x in s_inner.x..s_inner.right() {
                let fx = (x - s_inner.x) as f32 / s_step_x;
                let idx = (fx.floor() as usize).min(n - 2);
                let frac = (fx - idx as f32).clamp(0.0, 1.0);
                let y_top = self.sc_f(pts[idx].1 * (1.0 - frac) + pts[idx + 1].1 * frac);
                let y_start = (y_top.ceil() as i32).max(s_inner.y);
                let span = (s_inner.bottom() - y_start).max(1) as f32;
                for y in y_start..s_inner.bottom() {
                    let t = 1.0 - ((y - y_start) as f32 / span);
                    let a = (top_alpha as f32 * (0.15 + 0.85 * t)) as u8;
                    self.blend_px(x, y, color.with_alpha(a), 1.0);
                }
            }
        }

        for w in pts.windows(2) {
            self.draw_line_aa(w[0].0, w[0].1, w[1].0, w[1].1, stroke_w, color);
        }
    }

    pub fn draw_nav_icon(&mut self, cx: f32, cy: f32, icon: NavIcon, color: Color) {
        match icon {
            NavIcon::Processes => {
                let sz = 5;
                let gap = 2;
                let x0 = cx as i32 - sz - gap / 2;
                let y0 = cy as i32 - sz - gap / 2;
                for dx in [0, sz + gap] {
                    for dy in [0, sz + gap] {
                        self.stroke_rounded_rect(
                            Rect::new(x0 + dx, y0 + dy, sz, sz),
                            1.4,
                            1.4,
                            color,
                        );
                    }
                }
            }
            NavIcon::Performance => {
                let pts = [
                    (cx - 8.0, cy + 1.5),
                    (cx - 3.5, cy + 1.5),
                    (cx - 1.5, cy - 5.5),
                    (cx + 1.8, cy + 5.2),
                    (cx + 4.2, cy - 1.2),
                    (cx + 8.0, cy - 1.2),
                ];
                for w in pts.windows(2) {
                    self.draw_line_aa(w[0].0, w[0].1, w[1].0, w[1].1, 1.7, color);
                }
            }
            NavIcon::History => {
                self.stroke_circle(cx, cy, 6.5, 1.6, color);
                self.draw_line_aa(cx, cy, cx, cy - 3.8, 1.6, color);
                self.draw_line_aa(cx, cy, cx + 3.2, cy + 1.4, 1.6, color);
            }
            NavIcon::Startup => {
                self.draw_line_aa(cx - 5.0, cy + 2.5, cx, cy - 5.0, 1.7, color);
                self.draw_line_aa(cx, cy - 5.0, cx + 5.0, cy + 2.5, 1.7, color);
                self.draw_line_aa(cx - 5.5, cy + 5.8, cx + 5.5, cy + 5.8, 1.7, color);
            }
            NavIcon::Users => {
                self.stroke_circle(cx, cy - 3.0, 3.0, 1.6, color);
                self.draw_line_aa(cx - 5.8, cy + 5.8, cx - 3.5, cy + 2.4, 1.6, color);
                self.draw_line_aa(cx - 3.5, cy + 2.4, cx + 3.5, cy + 2.4, 1.6, color);
                self.draw_line_aa(cx + 3.5, cy + 2.4, cx + 5.8, cy + 5.8, 1.6, color);
            }
            NavIcon::Details => {
                for dy in [-4.5f32, 0.0, 4.5] {
                    self.fill_circle(cx - 5.5, cy + dy, 1.4, color);
                    self.draw_line_aa(cx - 2.0, cy + dy, cx + 6.8, cy + dy, 1.6, color);
                }
            }
            NavIcon::Services => {
                self.stroke_rounded_rect(
                    Rect::new(cx as i32 - 6, cy as i32 - 6, 13, 5),
                    1.5,
                    1.4,
                    color,
                );
                self.stroke_rounded_rect(
                    Rect::new(cx as i32 - 6, cy as i32 + 1, 13, 5),
                    1.5,
                    1.4,
                    color,
                );
            }
            NavIcon::Settings => {
                self.stroke_circle(cx, cy, 3.1, 1.6, color);
                for i in 0..6 {
                    let a = i as f32 * std::f32::consts::TAU / 6.0;
                    self.draw_line_aa(
                        cx + a.cos() * 4.2,
                        cy + a.sin() * 4.2,
                        cx + a.cos() * 7.2,
                        cy + a.sin() * 7.2,
                        1.7,
                        color,
                    );
                }
            }
        }
    }

    pub fn draw_text(
        &mut self,
        rect: Rect,
        text: &str,
        font: FontKind,
        color: Color,
        align: TextAlign,
    ) {
        if text.is_empty() || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let clipped = self.sc_rect(rect).intersect(self.clip);
        if clipped.w <= 0 || clipped.h <= 0 {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let align_flag = match align {
            TextAlign::Left => DT_LEFT,
            TextAlign::Center => DT_CENTER,
            TextAlign::Right => DT_RIGHT,
        };
        let mut r = RECT {
            left: clipped.x,
            top: clipped.y,
            right: clipped.right(),
            bottom: clipped.bottom(),
        };
        unsafe {
            GdiFlush();
            let prev_font = SelectObject(self.mem_dc, self.fonts[font as usize] as HGDIOBJ);
            SetTextColor(self.mem_dc, color.to_colorref());
            DrawTextW(
                self.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | align_flag,
            );
            SelectObject(self.mem_dc, prev_font);
            GdiFlush();
        }
    }

    pub fn draw_text_wrap(&mut self, rect: Rect, text: &str, font: FontKind, color: Color) {
        if text.is_empty() || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let clipped = self.sc_rect(rect).intersect(self.clip);
        if clipped.w <= 0 || clipped.h <= 0 {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut r = RECT {
            left: clipped.x,
            top: clipped.y,
            right: clipped.right(),
            bottom: clipped.bottom(),
        };
        unsafe {
            GdiFlush();
            let prev_font = SelectObject(self.mem_dc, self.fonts[font as usize] as HGDIOBJ);
            SetTextColor(self.mem_dc, color.to_colorref());
            DrawTextW(
                self.mem_dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            SelectObject(self.mem_dc, prev_font);
            GdiFlush();
        }
    }

    pub fn present(&self, target_hdc: HDC) {
        unsafe {
            GdiFlush();
            BitBlt(
                target_hdc,
                0,
                0,
                self.width,
                self.height,
                self.mem_dc,
                0,
                0,
                SRCCOPY,
            );
        }
    }

    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        unsafe {
            GdiFlush();
        }
        save_bgra_png(path, self.width as u32, self.height as u32, self.pixels())
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for f in self.fonts {
                if !f.is_null() {
                    DeleteObject(f as HGDIOBJ);
                }
            }
            SelectObject(self.mem_dc, self.old_bitmap);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.mem_dc);
        }
    }
}

unsafe fn create_dib(dc: HDC, w: i32, h: i32) -> (HBITMAP, *mut u32) {
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down DIB
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(
        dc,
        &bmi,
        DIB_RGB_COLORS,
        &mut bits_ptr,
        std::ptr::null_mut(),
        0,
    );
    (bmp, bits_ptr as *mut u32)
}

unsafe fn make_font(face: &str, pixel_height: i32, weight: i32) -> HFONT {
    let mut face_w = [0u16; 32];
    for (i, u) in face.encode_utf16().take(31).enumerate() {
        face_w[i] = u;
    }
    CreateFontW(
        -pixel_height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH | FF_DONTCARE) as u32,
        face_w.as_ptr(),
    )
}
