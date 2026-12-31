//! ApiOTeam-inspired "Slate & Signal" design system for egui.
//!
//! Provides cohesive dark and light palettes, typography/spacing refinements,
//! and custom painted UI primitives (status dots, pills, RX activity bars).

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, Margin, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// Semantic color tokens matching ApiOTeam's "Slate & Signal" aesthetic.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub surface: Color32,
    pub subtle: Color32,
    pub hover: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
}

impl Palette {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub const fn dark() -> Self {
        Self {
            dark: true,
            canvas: Color32::from_rgb(11, 17, 32),        // #0b1120
            surface: Color32::from_rgb(15, 23, 42),       // #0f172a
            subtle: Color32::from_rgb(30, 41, 59),        // #1e293b
            hover: Color32::from_rgb(51, 65, 85),         // #334155
            border_subtle: Color32::from_rgb(30, 41, 59), // #1e293b
            border_strong: Color32::from_rgb(51, 65, 85), // #334155
            text_primary: Color32::from_rgb(241, 245, 249),   // #f1f5f9
            text_secondary: Color32::from_rgb(148, 163, 184), // #94a3b8
            text_muted: Color32::from_rgb(100, 116, 139),     // #64748b
            accent: Color32::from_rgb(20, 184, 166),          // #14b8a6
            accent_hover: Color32::from_rgb(45, 212, 191),    // #2dd4bf
            accent_soft: Color32::from_rgba_premultiplied(3, 30, 27, 42),
            accent_text: Color32::from_rgb(94, 234, 212),     // #5eead4
            success: Color32::from_rgb(34, 197, 94),          // #22c55e
            success_soft: Color32::from_rgba_premultiplied(6, 36, 18, 44),
            warning: Color32::from_rgb(251, 191, 36),         // #fbbf24
            warning_soft: Color32::from_rgba_premultiplied(45, 34, 6, 44),
            danger: Color32::from_rgb(251, 113, 133),         // #fb7185
            danger_soft: Color32::from_rgba_premultiplied(48, 18, 24, 48),
        }
    }

    pub const fn light() -> Self {
        Self {
            dark: false,
            canvas: Color32::from_rgb(248, 250, 252),     // #f8fafc
            surface: Color32::from_rgb(255, 255, 255),    // #ffffff
            subtle: Color32::from_rgb(241, 245, 249),     // #f1f5f9
            hover: Color32::from_rgb(226, 232, 240),      // #e2e8f0
            border_subtle: Color32::from_rgb(226, 232, 240), // #e2e8f0
            border_strong: Color32::from_rgb(203, 213, 225), // #cbd5e1
            text_primary: Color32::from_rgb(15, 23, 42),     // #0f172a
            text_secondary: Color32::from_rgb(71, 85, 105),  // #475569
            text_muted: Color32::from_rgb(100, 116, 139),    // #64748b
            accent: Color32::from_rgb(13, 148, 136),         // #0d9488
            accent_hover: Color32::from_rgb(15, 118, 110),   // #0f766e
            accent_soft: Color32::from_rgb(204, 251, 241),   // #ccfbf1
            accent_text: Color32::from_rgb(17, 94, 89),      // #115e59
            success: Color32::from_rgb(22, 163, 74),         // #16a34a
            success_soft: Color32::from_rgb(220, 252, 231),  // #dcfce7
            warning: Color32::from_rgb(217, 119, 6),         // #d97706
            warning_soft: Color32::from_rgb(254, 243, 199),  // #fef3c7
            danger: Color32::from_rgb(225, 29, 72),          // #e11d48
            danger_soft: Color32::from_rgb(255, 228, 230),   // #ffe4e6
        }
    }

    /// Interpolates the RX activity bar color: high = vibrant teal/emerald, mid = teal->amber, low = muted amber.
    pub fn activity_color(&self, level: f32) -> Color32 {
        let t = level.clamp(0.0, 1.0);
        if t >= 0.5 {
            let k = (t - 0.5) * 2.0;
            lerp_color(self.accent, self.success, k)
        } else {
            let k = t * 2.0;
            lerp_color(self.warning, self.accent, k)
        }
    }

    /// Subtle tint fill for the background of a sidebar session card proportional to live RX activity.
    pub fn activity_card_tint(&self, level: f32) -> Color32 {
        let t = level.clamp(0.0, 1.0);
        if t <= 0.005 {
            return Color32::TRANSPARENT;
        }
        let base = self.activity_color(t);
        let alpha = if self.dark {
            (t * 36.0).round() as u8
        } else {
            (t * 42.0).round() as u8
        };
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8 };
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Applies the Slate & Signal visual theme globally to `egui::Context`.
pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = Palette::for_mode(dark);
    let mut style = (*ctx.global_style()).clone();

    style.spacing.item_spacing = vec2(6.0, 5.0);
    style.spacing.button_padding = vec2(8.0, 4.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.indent = 16.0;
    style.spacing.combo_height = 240.0;

    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.dark_mode = dark;
    v.override_text_color = Some(p.text_primary);
    v.panel_fill = p.surface;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.canvas;
    v.faint_bg_color = p.subtle;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.danger;
    v.hyperlink_color = p.accent;
    v.window_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0, p.border_strong);
    v.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 35 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 100 } else { 28 }),
    };
    v.menu_corner_radius = CornerRadius::same(6);
    v.resize_corner_size = 10.0;

    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);

    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.weak_bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    v.widgets.inactive.bg_fill = p.subtle;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.inactive.corner_radius = CornerRadius::same(5);

    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.weak_bg_fill = p.subtle;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.hovered.corner_radius = CornerRadius::same(5);
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = p.accent_soft;
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.accent_text);
    v.widgets.active.corner_radius = CornerRadius::same(5);
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = p.hover;
    v.widgets.open.weak_bg_fill = p.subtle;
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.open.corner_radius = CornerRadius::same(5);

    style.visuals = v;
    ctx.set_global_style(style);
}

/// Panel frame for chrome bars (menu bar, toolbar, status bar) with subtle bottom or top border.
pub fn bar_frame(p: &Palette, pad_x: i8, pad_y: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(p.surface)
        .inner_margin(Margin::symmetric(pad_x, pad_y))
}

/// Draws a 1px horizontal divider line along the bottom edge of the current panel rect.
pub fn draw_bottom_border(ui: &Ui, p: &Palette) {
    let rect = ui.max_rect();
    ui.painter().line_segment(
        [pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())],
        Stroke::new(1.0, p.border_subtle),
    );
}

/// Draws a 1px horizontal divider line along the top edge of the current panel rect.
pub fn draw_top_border(ui: &Ui, p: &Palette) {
    let rect = ui.max_rect();
    ui.painter().line_segment(
        [pos2(rect.left(), rect.top()), pos2(rect.right(), rect.top())],
        Stroke::new(1.0, p.border_subtle),
    );
}

/// Compact pill badge (e.g. "P1", "115200", "HEX", "⚡ 2").
pub fn pill(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.5).strong().color(fg));
        });
}

/// Primary accent action button (e.g. Connect / Send).
pub fn accent_button(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(text).strong().color(Color32::WHITE))
        .fill(p.accent)
        .stroke(Stroke::new(1.0, p.accent))
        .corner_radius(CornerRadius::same(5));
    ui.add(btn)
}

/// Danger tinted button (e.g. Disconnect / Stop Recording).
pub fn danger_button(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(text).strong().color(p.danger))
        .fill(p.danger_soft)
        .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.7)))
        .corner_radius(CornerRadius::same(5));
    ui.add(btn)
}

/// Toggleable toolbar button with subtle active accent styling.
pub fn toggle_button(ui: &mut Ui, p: &Palette, active: bool, text: &str) -> egui::Response {
    let (fill, stroke, color) = if active {
        (p.accent_soft, Stroke::new(1.0, p.accent), p.accent_text)
    } else {
        (Color32::TRANSPARENT, Stroke::new(1.0, Color32::TRANSPARENT), p.text_secondary)
    };
    let btn = egui::Button::new(egui::RichText::new(text).color(color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(5));
    ui.add(btn)
}

/// Draws a sleek horizontal RX activity progress bar inside `rect`.
pub fn paint_activity_bar(painter: &egui::Painter, rect: Rect, level: f32, p: &Palette) {
    let level = level.clamp(0.0, 1.0);
    let radius = CornerRadius::same(2);
    painter.rect_filled(rect, radius, p.border_subtle);
    if level > 0.005 {
        let w = (rect.width() * level).max(3.0).min(rect.width());
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
        let color = p.activity_color(level);
        painter.rect_filled(fill_rect, radius, color);
        // Subtle bright highlight cap on the active edge when traffic is hot.
        if level > 0.75 && w > 6.0 {
            let cap = Rect::from_min_size(pos2(fill_rect.right() - 4.0, rect.top()), Vec2::new(4.0, rect.height()));
            painter.rect_filled(cap, radius, Color32::from_white_alpha(90));
        }
    }
}

/// Draws a crisp status dot of radius `r` centered at `center`.
pub fn paint_status_dot(painter: &egui::Painter, center: egui::Pos2, r: f32, color: Color32, ring: bool) {
    if ring {
        painter.circle_filled(center, r + 2.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 55));
    }
    painter.circle_filled(center, r, color);
}

/// Draws a subtle left accent bar or focused pane outline.
pub fn paint_focus_frame(painter: &egui::Painter, rect: Rect, p: &Palette) {
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, p.accent.gamma_multiply(0.85)), StrokeKind::Inside);
}
