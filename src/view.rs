//! A scrolling view of text rows, shared by the terminal and the hex view.
//!
//! It only lays out the visible rows, so millions of lines are no problem, and
//! it follows new data only while the user is at the bottom.

use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{Color32, CursorIcon, Event, FontId, Id, MouseWheelUnit, Rect, Sense, Ui, pos2, vec2};

pub struct Row {
    /// Coloured pieces, drawn one after the other.
    pub parts: Vec<(String, Color32)>,
    /// Character ranges to mark; `true` marks the current search hit.
    pub marks: Vec<(usize, usize, bool)>,
}

impl Row {
    fn plain(&self) -> String {
        self.parts.iter().map(|p| p.0.as_str()).collect()
    }
}

/// (row, character)
type Pos = (usize, usize);

pub struct ScrollView {
    top: f64,
    x: f32,
    pub follow: bool,
    selection: Option<(Pos, Pos)>,
    selecting: Option<Pos>,
    reveal: Option<usize>,
    widest: f32,
    page: f64,
}

impl Default for ScrollView {
    fn default() -> Self {
        Self { top: 0.0, x: 0.0, follow: true, selection: None, selecting: None, reveal: None, widest: 0.0, page: 10.0 }
    }
}

pub struct Output {
    pub response: egui::Response,
    /// Font size steps requested with Ctrl + mouse wheel.
    pub zoom: f32,
}

const BAR: f32 = 14.0;

impl ScrollView {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn to_end(&mut self) {
        self.follow = true;
    }

    pub fn to_start(&mut self) {
        self.follow = false;
        self.top = 0.0;
    }

    pub fn page_up(&mut self) {
        self.scroll_by(-(self.page - 1.0).max(1.0));
    }

    pub fn page_down(&mut self) {
        self.scroll_by((self.page - 1.0).max(1.0));
    }

    /// Brings a row into view and stops following.
    pub fn reveal(&mut self, row: usize) {
        self.reveal = Some(row);
        self.follow = false;
    }

    pub fn top_row(&self) -> usize {
        self.top as usize
    }

    pub fn select_all(&mut self, count: usize) {
        if count > 0 {
            self.selection = Some(((0, 0), (count - 1, usize::MAX)));
        }
    }

    pub fn selected_text(&self, count: usize, row: impl Fn(usize) -> Row) -> Option<String> {
        let (a, b) = self.selection.filter(|(a, b)| a != b)?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let mut out = String::new();
        for i in start.0..=end.0.min(count.checked_sub(1)?) {
            let text = row(i).plain();
            let from = if i == start.0 { start.1 } else { 0 };
            let to = if i == end.0 { end.1 } else { usize::MAX };
            out.extend(text.chars().skip(from).take(to.saturating_sub(from)));
            if i != end.0 {
                out.push_str("\r\n");
            }
        }
        Some(out)
    }

    // The final position is clamped in `show`, which knows the number of rows.
    fn scroll_by(&mut self, rows: f64) {
        self.top += rows;
        if rows < 0.0 {
            self.follow = false;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, id: Id, font: FontId, count: usize, row: impl Fn(usize) -> Row) -> Output {
        let outer = ui.available_rect_before_wrap();
        ui.allocate_rect(outer, Sense::hover());
        let row_h = ui.fonts_mut(|f| f.row_height(&font)).ceil().max(8.0);
        let area = Rect::from_min_max(outer.min, outer.max - vec2(BAR, BAR));
        let response = ui.interact(area, id, Sense::click_and_drag());
        let visible = f64::from((area.height() / row_h).floor().max(1.0));
        self.page = visible;
        let max_top = (count as f64 - visible).max(0.0);
        let max_x = (self.widest - area.width() + 8.0).max(0.0);
        let mut zoom = 0.0;

        if response.contains_pointer() {
            let events = ui.input(|i| i.events.clone());
            for event in events {
                let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
                if modifiers.ctrl {
                    zoom += delta.y.signum();
                    continue;
                }
                let rows = match unit {
                    MouseWheelUnit::Line => delta * 3.0,
                    MouseWheelUnit::Point => delta / row_h,
                    MouseWheelUnit::Page => delta * visible as f32,
                };
                if modifiers.shift {
                    self.x -= (rows.x + rows.y) * row_h;
                } else {
                    self.x -= rows.x * row_h;
                    if rows.y != 0.0 {
                        // Start from what is on screen, not from a stale position.
                        if self.follow {
                            self.top = max_top;
                        }
                        self.scroll_by(-f64::from(rows.y));
                        // Only scrolling down to the very end resumes following.
                        self.follow = self.top >= max_top - 0.01;
                    }
                }
            }
        }

        // Dragging past the edge scrolls while selecting.
        if self.selecting.is_some()
            && let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let over = if p.y < area.top() {
                    p.y - area.top()
                } else {
                    (p.y - area.bottom()).max(0.0)
                };
                if over != 0.0 {
                    self.scroll_by(f64::from(over / row_h) * 0.25);
                    ui.ctx().request_repaint();
                }
            }

        if let Some(target) = self.reveal.take() {
            self.top = target as f64 - (visible / 3.0).floor();
        }
        if self.follow && self.selecting.is_none() {
            self.top = max_top;
        }
        self.top = self.top.clamp(0.0, max_top);
        self.x = self.x.clamp(0.0, max_x);

        // Vertical scroll bar.
        let track = Rect::from_min_max(pos2(area.right(), area.top()), pos2(outer.right(), area.bottom()));
        if max_top > 0.0 {
            let thumb_h = (track.height() * (visible / count as f64) as f32).max(28.0).min(track.height());
            let travel = (track.height() - thumb_h).max(1.0);
            let bar = ui.interact(track, id.with("vbar"), Sense::click_and_drag());
            if bar.is_pointer_button_down_on()
                && let Some(p) = bar.interact_pointer_pos() {
                    let t = ((p.y - track.top() - thumb_h / 2.0) / travel).clamp(0.0, 1.0);
                    self.top = f64::from(t) * max_top;
                    self.follow = t >= 1.0;
                }
            let y = track.top() + travel * (self.top / max_top) as f32;
            let thumb = Rect::from_min_size(pos2(track.left() + 2.0, y), vec2(BAR - 4.0, thumb_h));
            let visuals = ui.style().interact(&bar);
            ui.painter().rect_filled(track, 0.0, ui.visuals().faint_bg_color);
            ui.painter().rect_filled(thumb, 4.0, visuals.fg_stroke.color.gamma_multiply(0.55));
        }

        // Horizontal scroll bar.
        if max_x > 0.0 {
            let track = Rect::from_min_max(pos2(area.left(), area.bottom()), pos2(area.right(), outer.bottom()));
            let thumb_w = (track.width() * area.width() / self.widest).max(28.0).min(track.width());
            let travel = (track.width() - thumb_w).max(1.0);
            let bar = ui.interact(track, id.with("hbar"), Sense::click_and_drag());
            if bar.is_pointer_button_down_on()
                && let Some(p) = bar.interact_pointer_pos() {
                    self.x = ((p.x - track.left() - thumb_w / 2.0) / travel).clamp(0.0, 1.0) * max_x;
                }
            let x = track.left() + travel * (self.x / max_x);
            let thumb = Rect::from_min_size(pos2(x, track.top() + 2.0), vec2(thumb_w, BAR - 4.0));
            let visuals = ui.style().interact(&bar);
            ui.painter().rect_filled(thumb, 4.0, visuals.fg_stroke.color.gamma_multiply(0.55));
        }

        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        let pointer = response.interact_pointer_pos();
        let press = ui.input(|i| i.pointer.press_origin());
        let primary = egui::PointerButton::Primary;
        let mut hit: Option<Pos> = None;
        let mut press_hit: Option<Pos> = None;

        let painter = ui.painter_at(area);
        let first = self.top as usize;
        let offset = (self.top.fract() as f32) * row_h;
        let selection = self.selection.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        let mut i = first;
        let mut y = area.top() - offset;
        while i < count && y < area.bottom() {
            let content = row(i);
            let mut job = LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            for (text, color) in &content.parts {
                job.append(text, 0.0, TextFormat { font_id: font.clone(), color: *color, ..Default::default() });
            }
            let galley = painter.layout_job(job);
            self.widest = self.widest.max(galley.size().x);
            let origin = pos2(area.left() + 4.0 - self.x, y);
            let x_of = |ch: usize| galley.pos_from_cursor(CCursor::new(ch)).left();
            let fill = |from: usize, to: usize, color: Color32| {
                let r = Rect::from_min_max(origin + vec2(x_of(from), 0.0), origin + vec2(x_of(to), row_h));
                painter.rect_filled(r, 0.0, color);
            };
            for &(start, len, current) in &content.marks {
                let color = if current {
                    Color32::from_rgb(230, 120, 0)
                } else {
                    Color32::from_rgba_unmultiplied(200, 170, 0, 90)
                };
                if len == 0 {
                    fill(0, content.plain().chars().count(), color);
                } else {
                    fill(start, start + len, color);
                }
            }
            if let Some((a, b)) = selection
                && i >= a.0 && i <= b.0 {
                    let end = content.plain().chars().count();
                    let from = if i == a.0 { a.1.min(end) } else { 0 };
                    let to = if i == b.0 { b.1.min(end) } else { end };
                    fill(from, to, ui.visuals().selection.bg_fill.gamma_multiply(0.7));
                }
            let at = |p: egui::Pos2| -> Option<Pos> {
                let inside = (p.y >= y || i == first) && (p.y < y + row_h || i + 1 == count || y + row_h >= area.bottom());
                inside.then(|| (i, galley.cursor_from_pos(vec2(p.x - origin.x, row_h / 2.0)).index.into()))
            };
            if hit.is_none() {
                hit = pointer.and_then(at);
            }
            if press_hit.is_none() {
                press_hit = press.and_then(at);
            }
            painter.galley(origin, galley, Color32::WHITE);
            i += 1;
            y += row_h;
        }

        if response.drag_started_by(primary) {
            self.selecting = press_hit.or(hit);
            self.selection = None;
        }
        if let (Some(anchor), Some(head)) = (self.selecting, hit) {
            self.selection = Some((anchor, head));
            if anchor != head {
                self.follow = false;
            }
        }
        if (response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()))
            && self.selecting.take().is_some() && self.follow {
                ui.ctx().request_repaint();
            }
        if response.clicked() {
            self.selection = None;
        }
        Output { response, zoom }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, RawInput, TouchPhase, pos2};

    fn frame(ctx: &egui::Context, view: &mut ScrollView, count: usize, wheel: f32) {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
            ..Default::default()
        };
        input.events.push(Event::PointerMoved(pos2(100.0, 100.0)));
        if wheel != 0.0 {
            input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, wheel),
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
        }
        let mut output = ctx.run_ui(input, |ui| {
            view.show(ui, Id::unique("test"), FontId::monospace(14.0), count, |i| Row {
                parts: vec![(format!("row {i}"), Color32::WHITE)],
                marks: Vec::new(),
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn scrolling_up_stays_put_until_back_at_the_end() {
        let ctx = egui::Context::default();
        let mut view = ScrollView::default();
        // The first frames only let egui learn where the widgets are.
        frame(&ctx, &mut view, 1000, 0.0);
        frame(&ctx, &mut view, 1000, 0.0);
        let end = view.top_row();
        frame(&ctx, &mut view, 1100, 0.0);
        assert!(view.follow && view.top_row() == end + 100, "follows new data at the end");

        frame(&ctx, &mut view, 1100, 5.0);
        let held = view.top_row();
        assert!(!view.follow && held < end + 100, "wheel up stops following");
        frame(&ctx, &mut view, 2000, 0.0);
        assert_eq!(view.top_row(), held, "new data does not move the view");

        frame(&ctx, &mut view, 2000, -1.0);
        assert!(!view.follow, "scrolling down part of the way is not enough");
        frame(&ctx, &mut view, 2000, -10_000.0);
        assert!(view.follow, "reaching the end resumes following");

        frame(&ctx, &mut view, 2000, 5.0);
        view.to_end(); // Ctrl+End
        frame(&ctx, &mut view, 2100, 0.0);
        assert!(view.follow && view.top_row() > 2000);
    }
}
