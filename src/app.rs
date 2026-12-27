//! Window layout and the glue between connection, session and views.

use crate::autolog::AutoLog;
use crate::devices::{self, Device};
use crate::encoding::Encoding;
use crate::hex;
use crate::link::{Command, Link, Message, State};
use crate::search::Search;
use crate::session::{Kind, Line, Session};
use crate::settings::{Flow, LineEnding, Parity, PortSettings, Settings, TimeFormat};
use crate::view::{Row, ScrollView};
use chrono::{DateTime, Local};
use egui::{Color32, FontFamily, FontId, Id, Key, RichText, Ui};
use std::time::Duration;

const BAUD_RATES: [u32; 16] =
    [110, 300, 600, 1200, 2400, 4800, 9600, 14400, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 2_000_000];

/// Name in the menu and file in `C:\Windows\Fonts`.
const FONTS: [(&str, &str); 4] = [
    ("Consolas", "consola.ttf"),
    ("Cascadia Mono", "CascadiaMono.ttf"),
    ("Courier New", "cour.ttf"),
    ("Lucida Console", "lucon.ttf"),
];
const BUILT_IN_FONT: &str = "Built-in (Hack)";

#[derive(Default)]
struct SendPanel {
    open: bool,
    as_hex: bool,
    text: String,
    hex: String,
    append: Option<LineEnding>,
    status: String,
}

pub struct App {
    settings: Settings,
    saved: String,
    devices: Vec<Device>,
    port: String,
    cfg: PortSettings,
    link: Option<Link>,
    link_state: State,
    session: Session,
    log: Option<AutoLog>,
    terminal: ScrollView,
    hexview: ScrollView,
    hex_mode: bool,
    search: Search,
    send: SendPanel,
    pending: usize,
    fonts: Vec<String>,
    show_info: bool,
    notice: String,
    connected_once: bool,
    lost_at: Option<DateTime<Local>>,
    focus_terminal: bool,
    focus_search: bool,
    awake: bool,
    title: String,
}

fn terminal_id() -> Id {
    Id::unique("terminal-view")
}

fn install_fonts(ctx: &egui::Context) -> Vec<String> {
    let mut defs = egui::FontDefinitions::default();
    let fallback = defs.families[&FontFamily::Monospace].clone();
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut names = Vec::new();
    for (name, file) in FONTS {
        let Ok(bytes) = std::fs::read(format!(r"{windows}\Fonts\{file}")) else { continue };
        defs.font_data.insert(name.into(), egui::FontData::from_owned(bytes).into());
        let mut chain = vec![name.to_string()];
        chain.extend(fallback.clone());
        defs.families.insert(FontFamily::Name(name.into()), chain);
        names.push(name.to_string());
    }
    names.push(BUILT_IN_FONT.into());
    ctx.set_fonts(defs);
    names
}

/// ANSI colours, readable on the dark or the light background.
fn ansi_color(index: u8, dark: bool) -> Color32 {
    let (d, l) = match index {
        0 => ((130, 130, 130), (0, 0, 0)),
        1 => ((255, 100, 100), (180, 0, 0)),
        2 => ((100, 220, 100), (0, 120, 0)),
        3 => ((240, 210, 90), (140, 100, 0)),
        4 => ((110, 160, 255), (0, 60, 180)),
        5 => ((220, 130, 220), (140, 0, 140)),
        6 => ((90, 210, 220), (0, 115, 125)),
        _ => ((225, 225, 225), (60, 60, 60)),
    };
    let (r, g, b) = if dark { d } else { l };
    Color32::from_rgb(r, g, b)
}

fn kind_color(kind: Kind, dark: bool) -> Color32 {
    match kind {
        Kind::Rx => {
            if dark {
                Color32::from_rgb(215, 215, 215)
            } else {
                Color32::from_rgb(20, 20, 20)
            }
        }
        Kind::Tx => ansi_color(6, dark),
        Kind::Event => ansi_color(3, dark),
    }
}

fn line_row(session: &Session, line: &Line, format: TimeFormat, dark: bool) -> Row {
    let mut parts = Vec::new();
    if format != TimeFormat::Off {
        parts.push((format!("{}  ", session.format_time(line.time, format)), Color32::from_rgb(128, 128, 128)));
    }
    let color = match line.color {
        Some(c) if line.kind == Kind::Rx => ansi_color(c, dark),
        _ => kind_color(line.kind, dark),
    };
    let prefix = match line.kind {
        Kind::Rx => "",
        Kind::Tx => "> ",
        Kind::Event => "*** ",
    };
    parts.push((format!("{prefix}{}", line.text), color));
    Row { parts, marks: Vec::new() }
}

fn terminal_row(session: &Session, search: &Search, i: usize, format: TimeFormat, dark: bool) -> Row {
    let line = &session.lines[i];
    let mut row = line_row(session, line, format, dark);
    // Hits are positions in the line text; shift them past timestamp and prefix.
    let text_start = row.parts.iter().map(|p| p.0.chars().count()).sum::<usize>() - line.text.chars().count();
    let first = search.matches.partition_point(|m| m.item < i);
    for (n, m) in search.matches.iter().enumerate().skip(first).take_while(|(_, m)| m.item == i) {
        let start = if m.len == 0 { 0 } else { text_start + m.start };
        row.marks.push((start, m.len, search.current == Some(n)));
    }
    row
}

fn hex_row(session: &Session, search: &Search, i: usize, format: TimeFormat, dark: bool) -> Row {
    let r = &session.rows[i];
    let bytes = session.row_bytes(i);
    let mut head = String::new();
    if format != TimeFormat::Off {
        head = format!("{}  ", session.format_time(r.time, format));
    }
    head.push_str(&format!("{:08X} {} ", r.offset, if r.kind == Kind::Tx { "TX" } else { "  " }));
    let mut middle = String::new();
    for n in 0..16 {
        match bytes.get(n) {
            Some(b) => middle.push_str(&format!(" {b:02X}")),
            None => middle.push_str("   "),
        }
        if n == 7 {
            middle.push(' ');
        }
    }
    let hex_start = head.chars().count();
    let ascii_start = hex_start + middle.chars().count() + 3;
    let mut marks = Vec::new();
    let end = r.offset + bytes.len();
    let longest = search.matches.first().map_or(0, |m| m.len);
    let first = search.matches.partition_point(|m| m.item + longest <= r.offset);
    for (n, m) in search.matches.iter().enumerate().skip(first).take_while(|(_, m)| m.item < end) {
        let current = search.current == Some(n);
        for offset in m.item.max(r.offset)..(m.item + m.len).min(end) {
            let k = offset - r.offset;
            marks.push((hex_start + 1 + k * 3 + usize::from(k > 7), 2, current));
            marks.push((ascii_start + k, 1, current));
        }
    }
    let color = kind_color(r.kind, dark);
    Row {
        parts: vec![
            (head, Color32::from_rgb(128, 128, 128)),
            (middle, color),
            (format!("  |{}|", hex::ascii(bytes)), color),
        ],
        marks,
    }
}

fn duration_text(d: chrono::TimeDelta) -> String {
    let s = d.num_seconds().max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn choice<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, all: &[T], label: impl Fn(T) -> String) {
    egui::ComboBox::from_id_salt(id).selected_text(label(*value)).width(20.0).show_ui(ui, |ui| {
        for &item in all {
            ui.selectable_value(value, item, label(item));
        }
    });
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, connect: Option<String>) -> Self {
        let settings = Settings::load();
        let fonts = install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(if settings.dark { egui::Theme::Dark } else { egui::Theme::Light });
        let devices = devices::list();
        let port = connect
            .clone()
            .map(|p| p.to_ascii_uppercase())
            .or_else(|| Some(settings.last_port.clone()).filter(|p| !p.is_empty()))
            .or_else(|| devices.first().map(|d| d.port.clone()))
            .unwrap_or_default();
        let mut app = Self {
            settings,
            saved: String::new(),
            devices,
            port: String::new(),
            cfg: PortSettings::default(),
            link: None,
            link_state: State::Stopped(None),
            session: Session::new(Encoding::Utf8),
            log: None,
            terminal: ScrollView::default(),
            hexview: ScrollView::default(),
            hex_mode: false,
            search: Search::default(),
            send: SendPanel { append: Some(LineEnding::CrLf), ..SendPanel::default() },
            pending: 0,
            fonts,
            show_info: false,
            notice: String::new(),
            connected_once: false,
            lost_at: None,
            focus_terminal: true,
            focus_search: false,
            awake: false,
            title: String::new(),
        };
        app.select_port(port);
        if connect.is_some() {
            app.connect(&cc.egui_ctx);
        }
        app
    }

    fn device(&self) -> Option<&Device> {
        self.devices.iter().find(|d| d.port == self.port)
    }

    fn select_port(&mut self, port: String) {
        self.port = port;
        self.cfg = self.settings.ports.get(&self.port).cloned().unwrap_or_else(|| {
            let mut cfg = PortSettings::default();
            if self.device().is_some_and(|d| d.is_bluetooth() && !d.bluetooth_incoming) {
                cfg.silence_timeout_s = 15;
            }
            cfg
        });
        self.session.set_encoding(self.cfg.encoding);
    }

    fn connect(&mut self, ctx: &egui::Context) {
        if self.port.is_empty() {
            return;
        }
        self.disconnect();
        let name = self.device().map(Device::label).unwrap_or_else(|| self.port.clone());
        self.settings.remember(&self.port, &name);
        self.settings.ports.insert(self.port.clone(), self.cfg.clone());
        self.connected_once = false;
        self.lost_at = None;
        self.notice.clear();
        if self.settings.auto_log {
            match AutoLog::create(&self.port, self.session.lines.len()) {
                Ok(log) => self.log = Some(log),
                Err(e) => self.notice = format!("Automatic log not possible: {e}"),
            }
        }
        let ctx = ctx.clone();
        self.link_state = State::Connecting;
        self.link = Some(Link::open(self.port.clone(), self.cfg.clone(), move || ctx.request_repaint()));
        self.terminal.to_end();
        self.hexview.to_end();
        self.focus_terminal = true;
    }

    fn disconnect(&mut self) {
        if self.link.is_none() {
            return;
        }
        self.receive();
        self.link = None;
        self.link_state = State::Stopped(None);
        self.pending = 0;
        self.session.event(Local::now(), format!("Disconnected from {}", self.port));
        self.close_log();
    }

    fn close_log(&mut self) {
        if let Some(mut log) = self.log.take()
            && let Err(e) = log.finish(&self.session) {
                self.notice = format!("Automatic log failed: {e}");
            }
    }

    fn last_data_text(&self) -> String {
        match self.session.last_rx {
            Some(t) => format!("last data received {}", t.format("%Y-%m-%d %H:%M:%S")),
            None => "no data received yet".into(),
        }
    }

    fn on_state(&mut self, time: DateTime<Local>, state: State) {
        let previous = std::mem::replace(&mut self.link_state, state.clone());
        match state {
            State::Connected => {
                let text = match self.lost_at.take() {
                    Some(lost) if self.connected_once => {
                        format!("Reconnected to {} after {}", self.port, duration_text(time - lost))
                    }
                    _ => format!("Connected to {} ({})", self.port, self.cfg.summary()),
                };
                self.connected_once = true;
                self.session.event(time, text);
            }
            State::Reconnecting(why) => {
                if !matches!(previous, State::Reconnecting(_)) {
                    self.lost_at = Some(time);
                    let text = if self.connected_once {
                        format!("Connection lost ({why}), {} - trying to reconnect", self.last_data_text())
                    } else {
                        format!("Waiting for {}: {why}", self.port)
                    };
                    self.session.event(time, text);
                }
            }
            State::Stopped(Some(why)) => {
                self.session.event(time, format!("Stopped: {why}"));
                self.link = None;
                self.close_log();
            }
            State::Connecting | State::Stopped(None) => {}
        }
    }

    /// Takes over everything the connection thread has sent.
    fn receive(&mut self) {
        // Bounded, so that a very fast source cannot freeze the window.
        for _ in 0..5000 {
            let Some(message) = self.link.as_ref().and_then(|l| l.messages.try_recv().ok()) else { break };
            match message {
                Message::State(time, state) => self.on_state(time, state),
                Message::Rx(time, bytes) => {
                    if let Some(Err(e)) = self.log.as_mut().map(|l| l.raw(&bytes)) {
                        self.notice = format!("Automatic log failed: {e}");
                        self.log = None;
                    }
                    self.session.push(time, Kind::Rx, &bytes, true);
                }
                Message::Tx(time, bytes) => self.session.push(time, Kind::Tx, &bytes, self.cfg.local_echo),
                Message::Info(time, text) => self.session.event(time, text),
                Message::Pending(n) => self.pending = n,
            }
        }
        if let Some(Err(e)) = self.log.as_mut().map(|l| l.sync(&self.session)) {
            self.notice = format!("Automatic log failed: {e}");
            self.log = None;
        }
    }

    fn transmit(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        match &self.link {
            Some(link) => link.send(Command::Send(bytes)),
            None => self.notice = "Not connected - nothing was sent".into(),
        }
    }

    /// Typed or pasted text: line breaks become the configured Enter bytes.
    fn transmit_text(&mut self, text: &str) {
        let mut bytes = Vec::new();
        for (i, part) in text.replace("\r\n", "\n").replace('\r', "\n").split('\n').enumerate() {
            if i > 0 {
                bytes.extend_from_slice(self.cfg.enter.bytes());
            }
            bytes.extend(self.cfg.encoding.encode(part));
        }
        self.transmit(bytes);
    }

    fn clipboard(&mut self) -> Option<String> {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) => Some(text),
            Err(e) => {
                self.notice = format!("Clipboard: {e}");
                None
            }
        }
    }

    fn view_mut(&mut self) -> &mut ScrollView {
        if self.hex_mode { &mut self.hexview } else { &mut self.terminal }
    }

    fn selected_text(&self) -> Option<String> {
        let (format, dark) = (self.settings.time_format, self.settings.dark);
        let (s, search) = (&self.session, &self.search);
        if self.hex_mode {
            self.hexview.selected_text(s.rows.len(), |i| hex_row(s, search, i, format, dark))
        } else {
            self.terminal.selected_text(s.lines.len(), |i| terminal_row(s, search, i, format, dark))
        }
    }

    fn jump_to_match(&mut self, forward: bool) {
        let top = self.view_mut().top_row();
        let from = if self.hex_mode { self.session.rows.get(top).map_or(0, |r| r.offset) } else { top };
        if let Some(m) = self.search.step(forward, from) {
            let row = if self.hex_mode { self.session.row_of(m.item) } else { m.item };
            self.view_mut().reveal(row);
        }
    }

    fn goto_time(&mut self) {
        let top = self.view_mut().top_row();
        // Continue after the previous jump, so that repeating finds the next day.
        let from = if self.hex_mode {
            let time = self.session.rows.get(top).map(|r| r.time);
            time.map_or(0, |t| self.session.lines.partition_point(|l| l.time < t))
        } else {
            top
        };
        match self.session.find_time(&self.search.goto, from) {
            Ok(line) => {
                self.search.error.clear();
                let row = if self.hex_mode {
                    let time = self.session.lines[line].time;
                    self.session.rows.partition_point(|r| r.time < time)
                } else {
                    line
                };
                self.view_mut().reveal(row);
            }
            Err(e) => self.search.error = e,
        }
    }

    fn open_search(&mut self) {
        self.search.open = true;
        self.focus_search = true;
    }

    /// Keyboard shortcuts, and typing into the terminal.
    fn keyboard(&mut self, ctx: &egui::Context) {
        use egui::{Event, Modifiers};
        let focused = ctx.memory(|m| m.focused());
        let in_terminal = !self.hex_mode && focused == Some(terminal_id());
        let in_view = focused.is_none() || focused == Some(terminal_id()) || focused == Some(Id::unique("hex-view"));
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if pressed(Modifiers::CTRL, Key::F) {
            self.open_search();
        }
        if pressed(Modifiers::CTRL, Key::G) {
            self.open_search();
        }
        if pressed(Modifiers::SHIFT, Key::F3) {
            self.jump_to_match(false);
        }
        if pressed(Modifiers::NONE, Key::F3) {
            self.jump_to_match(true);
        }
        if pressed(Modifiers::CTRL, Key::End) {
            self.view_mut().to_end();
        }
        if pressed(Modifiers::CTRL, Key::Home) {
            self.view_mut().to_start();
        }
        if !in_view {
            return;
        }
        if pressed(Modifiers::NONE, Key::PageUp) {
            self.view_mut().page_up();
        }
        if pressed(Modifiers::NONE, Key::PageDown) {
            self.view_mut().page_down();
        }

        let events = ctx.input(|i| i.events.clone());
        let mut out: Vec<u8> = Vec::new();
        for event in events {
            match event {
                Event::Copy => match self.selected_text() {
                    Some(text) => ctx.copy_text(text),
                    None if in_terminal => out.push(0x03),
                    None => {}
                },
                Event::Cut if in_terminal => out.push(0x18),
                Event::Paste(text) if in_terminal => self.transmit_text(&text),
                Event::Text(text) if in_terminal => out.extend(self.cfg.encoding.encode(&text)),
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if modifiers.ctrl && !modifiers.alt && key == Key::A && !in_terminal {
                        let n = if self.hex_mode { self.session.rows.len() } else { self.session.lines.len() };
                        self.view_mut().select_all(n);
                    }
                    if !in_terminal {
                        continue;
                    }
                    let fixed: &[u8] = match key {
                        Key::Enter => self.cfg.enter.bytes(),
                        Key::Backspace => b"\x08",
                        Key::Tab => b"\t",
                        Key::Escape => b"\x1b",
                        Key::Delete => b"\x7f",
                        Key::ArrowUp => b"\x1b[A",
                        Key::ArrowDown => b"\x1b[B",
                        Key::ArrowRight => b"\x1b[C",
                        Key::ArrowLeft => b"\x1b[D",
                        _ => b"",
                    };
                    out.extend_from_slice(fixed);
                    // AltGr arrives as Ctrl+Alt and must not become a control code.
                    if modifiers.ctrl && !modifiers.alt {
                        let name = key.name().as_bytes();
                        if name.len() == 1 && name[0].is_ascii_uppercase() {
                            out.push(name[0] - b'A' + 1);
                        }
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            self.transmit(out);
            // Typing returns to the newest data.
            self.terminal.to_end();
        }
    }

    fn export(&mut self, extension: &str, content: Vec<u8>) {
        let name = format!("{}_{}.{extension}", Local::now().format("%Y-%m-%d_%H-%M"), self.port);
        let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter(extension, &[extension]).save_file()
        else {
            return;
        };
        self.notice = match std::fs::write(&path, content) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    fn connection_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            let before = self.port.clone();
            let mut selected = self.port.clone();
            let label = self.device().map(Device::label).unwrap_or_else(|| self.port.clone());
            egui::ComboBox::from_id_salt("port").selected_text(label).width(300.0).show_ui(ui, |ui| {
                for d in &self.devices {
                    ui.selectable_value(&mut selected, d.port.clone(), d.label());
                }
            });
            if ui.button("⟳").on_hover_text("Refresh the port list").clicked() {
                self.devices = devices::list();
            }
            ui.menu_button("Recent", |ui| {
                if self.settings.recent.is_empty() {
                    ui.label("No connections yet");
                }
                for r in &self.settings.recent {
                    let cfg = self.settings.ports.get(&r.port).map(PortSettings::summary).unwrap_or_default();
                    if ui.button(format!("{}   [{cfg}]", r.name)).clicked() {
                        selected = r.port.clone();
                        ui.close();
                    }
                }
            });
            if ui.button("ℹ Info").clicked() {
                self.devices = devices::list();
                self.show_info = true;
            }
            if selected != before {
                let was_connected = self.link.is_some();
                self.disconnect();
                self.select_port(selected);
                if was_connected {
                    self.connect(&ctx);
                }
            }
            if self.link.is_some() {
                if ui.button("Disconnect").clicked() {
                    self.disconnect();
                }
            } else if ui.button(RichText::new("Connect").strong()).clicked() {
                self.connect(&ctx);
            }
            let (color, text) = match &self.link_state {
                State::Connected => (Color32::from_rgb(40, 180, 60), "Connected".to_string()),
                State::Connecting => (Color32::from_rgb(220, 170, 0), "Connecting...".to_string()),
                State::Reconnecting(why) => (Color32::from_rgb(230, 100, 0), format!("Waiting for device: {why}")),
                State::Stopped(_) => (Color32::GRAY, "Disconnected".to_string()),
            };
            ui.colored_label(color, format!("● {text}"));
        });

        let before = self.cfg.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Baud");
            ui.add(egui::DragValue::new(&mut self.cfg.baud).range(50..=4_000_000).speed(0.0))
                .on_hover_text("Click to type any rate");
            ui.menu_button("▾", |ui| {
                for rate in BAUD_RATES {
                    if ui.button(rate.to_string()).clicked() {
                        self.cfg.baud = rate;
                        ui.close();
                    }
                }
            });
            ui.label("Data");
            choice(ui, "data", &mut self.cfg.data_bits, &[5, 6, 7, 8], |v| v.to_string());
            ui.label("Parity");
            choice(ui, "parity", &mut self.cfg.parity, &[Parity::None, Parity::Odd, Parity::Even], |v| format!("{v:?}"));
            ui.label("Stop");
            choice(ui, "stop", &mut self.cfg.stop_bits, &[1, 2], |v| v.to_string());
            ui.label("Flow");
            choice(ui, "flow", &mut self.cfg.flow, &Flow::ALL, |v| v.label().into());
            ui.checkbox(&mut self.cfg.dtr, "DTR");
            ui.add_enabled(self.cfg.flow != Flow::RtsCts, egui::Checkbox::new(&mut self.cfg.rts, "RTS"));
            ui.separator();
            ui.checkbox(&mut self.cfg.auto_reconnect, "Auto reconnect");
            ui.add_enabled_ui(self.cfg.auto_reconnect, |ui| {
                ui.label("reopen if silent for");
                ui.add(egui::DragValue::new(&mut self.cfg.silence_timeout_s).range(0..=3600).suffix(" s"))
                    .on_hover_text(
                        "0 = never. Set this longer than the longest normal pause between messages of your device.",
                    );
            });
        });
        if self.cfg != before {
            let old = &before;
            let new = &self.cfg;
            let reopen = (old.baud, old.data_bits, old.parity, old.stop_bits, old.flow)
                != (new.baud, new.data_bits, new.parity, new.stop_bits, new.flow)
                || (old.auto_reconnect, old.silence_timeout_s) != (new.auto_reconnect, new.silence_timeout_s);
            if let Some(link) = &self.link {
                link.send(Command::Lines { dtr: new.dtr, rts: new.rts });
            }
            self.settings.ports.insert(self.port.clone(), self.cfg.clone());
            // Wait until a value has been dragged or typed completely.
            if reopen && self.link.is_some() && !ctx.input(|i| i.pointer.any_down()) {
                self.connect(&ctx);
            }
        }
    }

    fn view_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!self.hex_mode, "Terminal").clicked() {
                self.hex_mode = false;
                self.focus_terminal = true;
            }
            if ui.selectable_label(self.hex_mode, "Hex").clicked() {
                self.hex_mode = true;
            }
            ui.separator();
            let before = self.cfg.clone();
            ui.label("Encoding");
            choice(ui, "encoding", &mut self.cfg.encoding, &Encoding::ALL, |v| v.label().into());
            ui.label("Enter sends");
            choice(ui, "enter", &mut self.cfg.enter, &LineEnding::ALL, |v| v.label().into());
            ui.checkbox(&mut self.cfg.local_echo, "Local echo");
            if self.cfg != before {
                self.session.set_encoding(self.cfg.encoding);
                self.settings.ports.insert(self.port.clone(), self.cfg.clone());
            }
            ui.separator();
            ui.label("Time");
            choice(ui, "time", &mut self.settings.time_format, &TimeFormat::ALL, |v| v.label().into());
            ui.label("Font");
            egui::ComboBox::from_id_salt("font").selected_text(&self.settings.font).show_ui(ui, |ui| {
                for name in &self.fonts {
                    ui.selectable_value(&mut self.settings.font, name.clone(), name);
                }
            });
            ui.add(egui::DragValue::new(&mut self.settings.font_size).range(8.0..=40.0).speed(0.2).suffix(" pt"));
            if ui.checkbox(&mut self.settings.dark, "Dark").changed() {
                let theme = if self.settings.dark { egui::Theme::Dark } else { egui::Theme::Light };
                ui.ctx().set_theme(theme);
            }
            ui.separator();
            if ui.button("🔍 Search").on_hover_text("Ctrl+F").clicked() {
                self.open_search();
            }
            ui.toggle_value(&mut self.send.open, "Send panel");
            ui.menu_button("Export", |ui| {
                let mut wanted: Option<(&str, Vec<u8>)> = None;
                if ui.button("Text with time stamps (.txt)").clicked() {
                    wanted = Some(("txt", self.session.export_text(true).into_bytes()));
                }
                if ui.button("Text only (.txt)").clicked() {
                    wanted = Some(("txt", self.session.export_text(false).into_bytes()));
                }
                if ui.button("Received bytes (.bin)").clicked() {
                    wanted = Some(("bin", self.session.export_bin()));
                }
                if ui.button("Hex dump with time stamps (.hex)").clicked() {
                    wanted = Some(("hex", self.session.export_hex().into_bytes()));
                }
                if ui.button("Table for Excel (.csv)").clicked() {
                    wanted = Some(("csv", self.session.export_csv().into_bytes()));
                }
                if let Some((extension, content)) = wanted {
                    ui.close();
                    self.export(extension, content);
                }
            });
            if ui.button("Clear").on_hover_text("Empties the window, not the log files").clicked() {
                if let Some(log) = self.log.as_mut() {
                    let _ = log.finish(&self.session);
                }
                self.session.clear();
                // The log counted the removed lines; start a new pair of files.
                if self.log.is_some() {
                    self.log = AutoLog::create(&self.port, 0).ok();
                }
                self.terminal.clear();
                self.hexview.clear();
            }
            ui.menu_button("Options", |ui| {
                ui.checkbox(&mut self.settings.auto_log, "Log to file automatically (from next connect)");
                ui.checkbox(&mut self.settings.keep_awake, "Keep the PC awake while connected");
                if ui.button("Open log folder").clicked() {
                    let dir = crate::settings::log_dir();
                    let result = std::fs::create_dir_all(&dir)
                        .and_then(|()| std::process::Command::new("explorer").arg(&dir).spawn().map(drop));
                    if let Err(e) = result {
                        self.notice = format!("{e}");
                    }
                    ui.close();
                }
            });
        });
    }

    fn search_bar(&mut self, ui: &mut Ui) {
        let mut step: Option<bool> = None;
        let mut goto = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Find");
            let field = ui.add(egui::TextEdit::singleline(&mut self.search.query).desired_width(240.0));
            if std::mem::take(&mut self.focus_search) {
                field.request_focus();
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = Some(!ui.input(|i| i.modifiers.shift));
                field.request_focus();
            }
            if ui.checkbox(&mut self.search.as_hex, "Hex bytes").changed() && self.search.as_hex {
                self.hex_mode = true;
            }
            if ui.button("▲").on_hover_text("Previous (Shift+F3)").clicked() {
                step = Some(false);
            }
            if ui.button("▼").on_hover_text("Next (F3)").clicked() {
                step = Some(true);
            }
            if !self.search.query.is_empty() {
                let n = self.search.matches.len();
                ui.label(match self.search.current {
                    Some(c) => format!("{}/{n}", c + 1),
                    None => format!("{n} hits"),
                });
            }
            ui.separator();
            ui.label("Go to time");
            let time = ui.add(
                egui::TextEdit::singleline(&mut self.search.goto).hint_text("21:00 or 27.12. 21:00").desired_width(160.0),
            );
            if time.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                goto = true;
                time.request_focus();
            }
            goto |= ui.button("Go").clicked();
            if ui.button("✖").on_hover_text("Close (Esc)").clicked() {
                self.search.open = false;
                self.focus_terminal = true;
            }
            if !self.search.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.search.error);
            }
        });
        if let Some(forward) = step {
            self.jump_to_match(forward);
        }
        if goto {
            self.goto_time();
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} {}", self.port, self.cfg.summary()));
            ui.separator();
            ui.label(format!("RX {} bytes   TX {} bytes", self.session.rx_bytes, self.session.tx_bytes));
            if let Some(t) = self.session.last_rx {
                ui.separator();
                let ago = duration_text(Local::now() - t);
                ui.label(format!("Last data {} ({ago} ago)", t.format("%d.%m. %H:%M:%S")));
            }
            if self.pending > 0 {
                ui.separator();
                ui.label(format!("Sending, {} bytes left", self.pending));
                if ui.button("Cancel").clicked()
                    && let Some(link) = &self.link {
                        link.send(Command::CancelSend);
                    }
            }
            if let Some(log) = &self.log {
                ui.separator();
                ui.label("● logging").on_hover_text(log.path.display().to_string());
            }
            if !self.view_mut().follow {
                ui.separator();
                if ui.button("⏬ Scrolled up - follow again (Ctrl+End)").clicked() {
                    self.view_mut().to_end();
                }
            }
            if !self.notice.is_empty() {
                ui.separator();
                ui.colored_label(ui.visuals().warn_fg_color, &self.notice);
                if ui.small_button("✖").clicked() {
                    self.notice.clear();
                }
            }
        });
    }

    fn send_panel(&mut self, ui: &mut Ui) {
        let mut send_now = false;
        let mut send_file = false;
        let editor = Id::unique("send-editor");
        if ui.memory(|m| m.focused()) == Some(editor)
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Enter))
        {
            send_now = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.send.as_hex, false, "Text");
            ui.selectable_value(&mut self.send.as_hex, true, "HEX");
            ui.separator();
            if !self.send.as_hex {
                ui.label("Append");
                let mut append = self.send.append.unwrap_or(LineEnding::None);
                choice(ui, "append", &mut append, &LineEnding::ALL, |v| v.label().into());
                self.send.append = Some(append);
            }
            send_now |= ui.button(RichText::new("Send").strong()).on_hover_text("Ctrl+Enter").clicked();
            send_file = ui.button("Send file...").on_hover_text("Sends the bytes of a .bin or any other file").clicked();
            if ui.button("Load into HEX editor...").clicked()
                && let Some(path) = rfd::FileDialog::new().pick_file() {
                    match std::fs::read(&path) {
                        Ok(bytes) if bytes.len() <= 16 * 1024 => {
                            self.send.hex = bytes.chunks(16).map(hex::format).collect::<Vec<_>>().join("\n");
                            self.send.as_hex = true;
                        }
                        Ok(_) => self.send.status = "Too large to edit (16 KB max) - use Send file".into(),
                        Err(e) => self.send.status = e.to_string(),
                    }
                }
            ui.menu_button("History", |ui| {
                for (as_hex, entry) in &self.settings.send_history {
                    let short: String = entry.chars().take(60).collect::<String>().replace('\n', " ⏎ ");
                    if ui.button(format!("{}  {short}", if *as_hex { "HEX " } else { "TXT " })).clicked() {
                        self.send.as_hex = *as_hex;
                        if *as_hex {
                            self.send.hex = entry.clone();
                        } else {
                            self.send.text = entry.clone();
                        }
                        ui.close();
                    }
                }
            });
        });
        // Preview of exactly what would be sent.
        let bytes: Result<Vec<u8>, String> = if self.send.as_hex {
            hex::parse(&self.send.hex)
        } else {
            let ending = self.send.append.unwrap_or(LineEnding::None).bytes();
            let mut b = self.cfg.encoding.encode(&self.send.text.replace('\n', "\r\n"));
            b.extend_from_slice(ending);
            Ok(b)
        };
        match &bytes {
            Ok(b) => {
                let shown = &b[..b.len().min(24)];
                let more = if b.len() > 24 { " ..." } else { "" };
                ui.weak(format!(
                    "{} bytes: {}{more}  |{}|   {}",
                    b.len(),
                    hex::format(shown),
                    hex::ascii(shown),
                    self.send.status
                ));
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        let font = self.font();
        let (text, hint) = if self.send.as_hex {
            (&mut self.send.hex, "50 49 4e 47 0d 0a")
        } else {
            (&mut self.send.text, "Text to send")
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(editor)
                    .font(font)
                    .hint_text(hint)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        });

        if send_now {
            match bytes {
                Ok(b) if !b.is_empty() => {
                    let text = if self.send.as_hex { &self.send.hex } else { &self.send.text };
                    let entry = (self.send.as_hex, text.clone());
                    if !entry.1.is_empty() {
                        self.settings.send_history.retain(|e| *e != entry);
                        self.settings.send_history.insert(0, entry);
                        self.settings.send_history.truncate(20);
                    }
                    self.send.status.clear();
                    self.transmit(b);
                }
                _ => {}
            }
        }
        if send_file
            && let Some(path) = rfd::FileDialog::new().pick_file() {
                match std::fs::read(&path) {
                    Ok(b) => {
                        self.send.status = format!("{}: {} bytes queued", path.display(), b.len());
                        self.transmit(b);
                    }
                    Err(e) => self.send.status = e.to_string(),
                }
            }
    }

    fn info_window(&mut self, ctx: &egui::Context) {
        if !self.show_info {
            return;
        }
        let mut open = true;
        let details = self.device().map(Device::details);
        egui::Window::new(format!("Device info {}", self.port)).open(&mut open).collapsible(false).show(ctx, |ui| {
            let Some(details) = details else {
                ui.label("This port is currently not present.");
                return;
            };
            egui::Grid::new("info").num_columns(2).striped(true).show(ui, |ui| {
                for (name, value) in &details {
                    ui.strong(*name);
                    ui.add(egui::Label::new(value).selectable(true));
                    ui.end_row();
                }
            });
            if ui.button("Copy all").clicked() {
                let all: Vec<String> = details.iter().map(|(n, v)| format!("{n}: {v}")).collect();
                ui.ctx().copy_text(all.join("\r\n"));
            }
        });
        self.show_info = open;
    }

    fn font(&self) -> FontId {
        let name = &self.settings.font;
        let family = if name != BUILT_IN_FONT && self.fonts.contains(name) {
            FontFamily::Name(name.as_str().into())
        } else {
            FontFamily::Monospace
        };
        FontId::new(self.settings.font_size, family)
    }

    fn main_view(&mut self, ui: &mut Ui) {
        let font = self.font();
        let (format, dark) = (self.settings.time_format, self.settings.dark);
        let id = if self.hex_mode { Id::unique("hex-view") } else { terminal_id() };
        let (session, search) = (&self.session, &self.search);
        let output = if self.hex_mode {
            self.hexview.show(ui, id, font, session.rows.len(), |i| hex_row(session, search, i, format, dark))
        } else {
            self.terminal
                .show(ui, id, font, session.lines.len(), |i| terminal_row(session, search, i, format, dark))
        };
        let response = output.response;
        self.settings.font_size = (self.settings.font_size + output.zoom).clamp(8.0, 40.0);
        if response.clicked() || response.drag_started() || std::mem::take(&mut self.focus_terminal) {
            response.request_focus();
        }
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                )
            });
            // The frame shows that the keyboard now goes to the device.
            if !self.hex_mode {
                ui.painter().rect_stroke(
                    response.rect,
                    0.0,
                    egui::Stroke::new(1.0, ui.visuals().selection.bg_fill),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if response.secondary_clicked() {
            if let Some(text) = self.clipboard() {
                self.transmit_text(&text);
                self.view_mut().to_end();
            }
            response.request_focus();
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        let awake = self.settings.keep_awake && self.link.is_some();
        if awake != self.awake {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
            let flags = if awake { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
            // SAFETY: only changes the power request of this thread.
            unsafe { SetThreadExecutionState(flags) };
            self.awake = awake;
        }
        let title = match &self.link {
            Some(_) if self.link_state == State::Connected => format!("{} - TermOLine", self.port),
            Some(_) => format!("{} (waiting) - TermOLine", self.port),
            None => "TermOLine".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn save_settings(&mut self) {
        let Ok(now) = serde_json::to_string(&self.settings) else { return };
        if now != self.saved {
            match self.settings.save() {
                Ok(()) => self.saved = now,
                Err(e) => self.notice = format!("Settings not saved: {e}"),
            }
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is minimised, so logging never pauses.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.housekeeping(ctx);
        // Keeps "... ago" current.
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.search.open && ctx.input(|i| i.key_pressed(Key::Escape)) && !ctx.memory(|m| m.has_focus(terminal_id())) {
            self.search.open = false;
            self.focus_terminal = true;
        }
        self.keyboard(&ctx);
        if self.search.update(&self.session, self.hex_mode, self.settings.time_format) {
            self.jump_to_match(true);
        }

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(3.0);
            self.connection_bar(ui);
            self.view_bar(ui);
            if self.search.open {
                self.search_bar(ui);
            }
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.send.open {
            egui::Panel::bottom("send").resizable(true).default_size(170.0).min_size(100.0).show(ui, |ui| {
                self.send_panel(ui);
            });
        }
        let fill = if self.settings.dark { Color32::from_rgb(16, 16, 18) } else { Color32::WHITE };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fill))
            .show(ui, |ui| self.main_view(ui));
        self.info_window(&ctx);

        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_settings();
        }
        #[cfg(debug_assertions)]
        crate::screenshot::tick(self, &ctx);
    }

    fn on_exit(&mut self) {
        self.disconnect();
        self.save_settings();
    }
}

/// Lets the debug screenshot drive the window.
#[cfg(debug_assertions)]
impl App {
    pub fn show_for_screenshot(&mut self, what: &str) {
        self.hex_mode = what.contains("hex");
        self.send.open = what.contains("send");
        if self.send.open {
            self.send.as_hex = true;
            self.send.hex = "50 49 4e 47 0d 0a".into();
        }
        self.show_info = what.contains("info");
    }
}
