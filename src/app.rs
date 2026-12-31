//! Main application shell: ApiOTeam-inspired "Slate & Signal" UI with menu bar,
//! clean toolbar, collapsible sessions sidebar with live RX activity bars,
//! side-by-side tabbed split terminal panes, send composer, macros, and triggers.

use crate::devices::{self, Device};
use crate::hex;
use crate::i18n::{Language, tr};
use crate::link::{Command, State};
use crate::macros::{MacroDef, MacroRecorder, MacroStep};
use crate::modals::{self, ActiveSessionInfo, BAUD_RATES, MacroModalAction, ModalState, TriggerModalAction};
use crate::search::Search;
use crate::session::{Kind, Line, Session};
use crate::settings::{LineEnding, PortSettings, Settings, TimeFormat};
use crate::theme::{self, Palette};
use crate::triggers::TriggerRule;
use crate::view::Row;
use crate::workspace::{SplitLayout, Workspace, duration_text};
use chrono::Local;
use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke,
    Ui, pos2, vec2,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Name in the menu and file in `C:\Windows\Fonts`.
const FONTS: [(&str, &str); 4] = [
    ("Consolas", "consola.ttf"),
    ("Cascadia Mono", "CascadiaMono.ttf"),
    ("Courier New", "cour.ttf"),
    ("Lucida Console", "lucon.ttf"),
];
const BUILT_IN_FONT: &str = "Built-in (Hack)";

pub struct App {
    settings: Settings,
    saved: String,
    devices: Vec<Device>,
    ws: Workspace,
    send_open: bool,
    fonts: Vec<String>,
    modals: ModalState,
    notice: String,
    recorder: Option<MacroRecorder>,
    trigger_hits: HashMap<String, u64>,
    awake: bool,
    title: String,
    theme_applied_dark: Option<bool>,
    ports_section_open: bool,
    macros_section_open: bool,
}

enum TabAction {
    Select(usize),
    Close(u64),
    NewTab,
    SplitRight(u64),
    MoveToPane(u64, usize),
    ToggleConnect(u64),
    Rename(u64),
    PortSettings(u64),
    Clear(u64),
}

fn terminal_id(session_id: u64) -> Id {
    Id::unique(("terminal-view", session_id))
}

fn hex_id(session_id: u64) -> Id {
    Id::unique(("hex-view", session_id))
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
        0 => ((130, 145, 165), (15, 23, 42)),
        1 => ((251, 113, 133), (190, 18, 60)),
        2 => ((74, 222, 128), (21, 128, 61)),
        3 => ((251, 191, 36), (180, 83, 9)),
        4 => ((96, 165, 250), (29, 78, 216)),
        5 => ((216, 140, 240), (147, 51, 234)),
        6 => ((45, 212, 191), (13, 148, 136)),
        _ => ((226, 232, 240), (51, 65, 85)),
    };
    let (r, g, b) = if dark { d } else { l };
    Color32::from_rgb(r, g, b)
}

fn kind_color(kind: Kind, dark: bool) -> Color32 {
    match kind {
        Kind::Rx => {
            if dark {
                Color32::from_rgb(226, 232, 240)
            } else {
                Color32::from_rgb(15, 23, 42)
            }
        }
        Kind::Tx => ansi_color(6, dark),
        Kind::Event => ansi_color(3, dark),
    }
}

fn line_row(session: &Session, line: &Line, format: TimeFormat, dark: bool) -> Row {
    let mut parts = Vec::new();
    if format != TimeFormat::Off {
        parts.push((format!("{}  ", session.format_time(line.time, format)), Color32::from_rgb(100, 116, 139)));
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
            (head, Color32::from_rgb(100, 116, 139)),
            (middle, color),
            (format!("  |{}|", hex::ascii(bytes)), color),
        ],
        marks,
    }
}

fn state_color(state: &State, p: &Palette) -> Color32 {
    match state {
        State::Connected => p.success,
        State::Connecting => p.warning,
        State::Reconnecting(_) => Color32::from_rgb(249, 115, 22),
        State::Stopped(_) => p.text_muted,
    }
}

fn state_label(state: &State, lang: Language) -> String {
    match state {
        State::Connected => tr(lang, "Verbunden", "Connected").into(),
        State::Connecting => tr(lang, "Verbinde…", "Connecting…").into(),
        State::Reconnecting(why) => format!("{}: {why}", tr(lang, "Warte auf Gerät", "Waiting")),
        State::Stopped(_) => tr(lang, "Getrennt", "Disconnected").into(),
    }
}

fn format_bytes_short(n: u64) -> String {
    if n >= 1_048_576 {
        format!("{:.1} MB", n as f64 / 1_048_576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, connect: Option<String>) -> Self {
        let settings = Settings::load();
        let fonts = install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, settings.dark);

        let devices = devices::list();
        let port = connect
            .clone()
            .map(|p| p.to_ascii_uppercase())
            .or_else(|| Some(settings.last_port.clone()).filter(|p| !p.is_empty()))
            .or_else(|| devices.first().map(|d| d.port.clone()))
            .unwrap_or_default();

        let cfg = Self::port_cfg_for(&settings, &devices, &port);
        let ws = Workspace::new(port, cfg);

        let mut app = Self {
            theme_applied_dark: Some(settings.dark),
            settings,
            saved: String::new(),
            devices,
            ws,
            send_open: false,
            fonts,
            modals: ModalState::default(),
            notice: String::new(),
            recorder: None,
            trigger_hits: HashMap::new(),
            awake: false,
            title: String::new(),
            ports_section_open: true,
            macros_section_open: true,
        };
        if connect.is_some()
            && let Some(active) = app.ws.active_session_mut()
        {
            active.connect(&cc.egui_ctx, &mut app.settings, &app.devices);
        }
        app
    }

    fn port_cfg_for(settings: &Settings, devices: &[Device], port: &str) -> PortSettings {
        settings.ports.get(port).cloned().unwrap_or_else(|| {
            let mut cfg = PortSettings::default();
            if devices
                .iter()
                .find(|d| d.port == port)
                .is_some_and(|d| d.is_bluetooth() && !d.bluetooth_incoming)
            {
                cfg.silence_timeout_s = 15;
            }
            cfg
        })
    }

    fn default_next_port(&self) -> String {
        // Prefer an unused available port first, then fall back to last/active port.
        if let Some(d) = self
            .devices
            .iter()
            .find(|d| !self.ws.sessions.iter().any(|s| s.port.eq_ignore_ascii_case(&d.port)))
        {
            return d.port.clone();
        }
        self.ws
            .active_session()
            .map(|s| s.port.clone())
            .filter(|p| !p.is_empty())
            .or_else(|| self.devices.first().map(|d| d.port.clone()))
            .unwrap_or_default()
    }

    fn spawn_session_in_pane(&mut self, pane_idx: usize, port: Option<String>) -> u64 {
        let chosen = port.unwrap_or_else(|| self.default_next_port());
        let cfg = Self::port_cfg_for(&self.settings, &self.devices, &chosen);
        self.ws.add_session(pane_idx, chosen, cfg)
    }

    /// Requests closing a session: asks for confirmation if connected, otherwise closes immediately.
    fn request_close_session(&mut self, session_id: u64) {
        if self.ws.session(session_id).is_some_and(|s| s.is_connected_or_connecting()) {
            self.modals.confirm_close_session = Some(session_id);
        } else {
            self.force_close_session(session_id);
        }
    }

    fn force_close_session(&mut self, session_id: u64) {
        let port = self.default_next_port();
        let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
        self.ws.close_session(session_id, &port, &cfg);
    }

    fn available_port_names(&self) -> Vec<String> {
        let mut ports: Vec<String> = self.devices.iter().map(|d| d.port.clone()).collect();
        for s in &self.ws.sessions {
            if !s.port.is_empty() && !ports.iter().any(|p| p.eq_ignore_ascii_case(&s.port)) {
                ports.push(s.port.clone());
            }
        }
        ports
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

    fn transmit_to(&mut self, session_id: u64, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let Some(sess) = self.ws.session_mut(session_id) else { return };
        let encoding = sess.cfg.encoding;
        if sess.transmit(bytes.clone())
            && let Some(rec) = self.recorder.as_mut()
            && rec.session_id == session_id
        {
            rec.record_tx(&bytes, encoding);
        }
    }

    fn transmit_text_to(&mut self, session_id: u64, text: &str) {
        let Some(bytes) = self.ws.session(session_id).map(|s| s.encode_text(text)) else { return };
        self.transmit_to(session_id, bytes);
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

    fn selected_text(&self, session_id: u64) -> Option<String> {
        let s = self.ws.session(session_id)?;
        let (format, dark) = (self.settings.time_format, self.settings.dark);
        if s.hex_mode {
            s.hexview
                .selected_text(s.session.rows.len(), |i| hex_row(&s.session, &s.search, i, format, dark))
        } else {
            s.terminal
                .selected_text(s.session.lines.len(), |i| terminal_row(&s.session, &s.search, i, format, dark))
        }
    }

    fn jump_to_match(&mut self, session_id: u64, forward: bool) {
        let Some(s) = self.ws.session_mut(session_id) else { return };
        let top = s.view_mut().top_row();
        let from = if s.hex_mode {
            s.session.rows.get(top).map_or(0, |r| r.offset)
        } else {
            top
        };
        if let Some(m) = s.search.step(forward, from) {
            let row = if s.hex_mode { s.session.row_of(m.item) } else { m.item };
            s.view_mut().reveal(row);
        }
    }

    fn goto_time(&mut self, session_id: u64) {
        let Some(s) = self.ws.session_mut(session_id) else { return };
        let top = s.view_mut().top_row();
        let from = if s.hex_mode {
            let time = s.session.rows.get(top).map(|r| r.time);
            time.map_or(0, |t| s.session.lines.partition_point(|l| l.time < t))
        } else {
            top
        };
        match s.session.find_time(&s.search.goto, from) {
            Ok(line) => {
                s.search.error.clear();
                let row = if s.hex_mode {
                    let time = s.session.lines[line].time;
                    s.session.rows.partition_point(|r| r.time < time)
                } else {
                    line
                };
                s.view_mut().reveal(row);
            }
            Err(e) => s.search.error = e,
        }
    }

    fn open_search_active(&mut self) {
        if let Some(s) = self.ws.active_session_mut() {
            s.search.open = true;
            s.focus_search = true;
        }
    }

    fn start_recording(&mut self) {
        if let Some(id) = self.ws.active_session_id() {
            self.recorder = Some(MacroRecorder::start(id));
            let lang = self.settings.language;
            self.notice = tr(
                lang,
                "Makro-Aufnahme gestartet – gesendete Daten werden aufgezeichnet.",
                "Macro recording started – outgoing data is being recorded.",
            )
            .into();
        }
    }

    fn stop_recording_and_save(&mut self) {
        if let Some(rec) = self.recorder.take() {
            let lang = self.settings.language;
            let name = format!("{} {}", tr(lang, "Makro", "Macro"), self.settings.macros.len() + 1);
            let def = rec.finish(name);
            let steps = def.steps.len();
            if steps > 0 {
                self.settings.macros.push(def);
                self.modals.selected_macro_idx = self.settings.macros.len() - 1;
                self.modals.show_macros = true;
                self.notice = format!("{} ({steps} {})", tr(lang, "Makro gespeichert", "Macro saved"), tr(lang, "Schritte", "steps"));
            } else {
                self.notice = tr(lang, "Aufnahme leer – nichts gespeichert.", "Recording empty – nothing saved.").into();
            }
        }
    }

    fn export_active(&mut self, extension: &str, content: Vec<u8>) {
        let port = self.ws.active_session().map(|s| s.port.clone()).unwrap_or_else(|| "session".into());
        let name = format!("{}_{}.{extension}", Local::now().format("%Y-%m-%d_%H-%M"), port);
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(name)
            .add_filter(extension, &[extension])
            .save_file()
        else {
            return;
        };
        self.notice = match std::fs::write(&path, content) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        use egui::Event;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if pressed(Modifiers::CTRL, Key::T) {
            self.spawn_session_in_pane(self.ws.active_pane, None);
            return;
        }
        if pressed(Modifiers::CTRL, Key::W) {
            if let Some(id) = self.ws.active_session_id() {
                self.request_close_session(id);
            }
            return;
        }
        if pressed(Modifiers::CTRL, Key::B) {
            self.settings.sidebar_open = !self.settings.sidebar_open;
            return;
        }
        if pressed(Modifiers::CTRL, Key::F) || pressed(Modifiers::CTRL, Key::G) {
            self.open_search_active();
        }

        let Some(active_id) = self.ws.active_session_id() else { return };

        if pressed(Modifiers::SHIFT, Key::F3) {
            self.jump_to_match(active_id, false);
        }
        if pressed(Modifiers::NONE, Key::F3) {
            self.jump_to_match(active_id, true);
        }
        if pressed(Modifiers::CTRL, Key::End)
            && let Some(s) = self.ws.session_mut(active_id)
        {
            s.view_mut().to_end();
        }
        if pressed(Modifiers::CTRL, Key::Home)
            && let Some(s) = self.ws.session_mut(active_id)
        {
            s.view_mut().to_start();
        }

        let focused = ctx.memory(|m| m.focused());
        let tid = terminal_id(active_id);
        let hid = hex_id(active_id);
        let hex_mode = self.ws.session(active_id).is_some_and(|s| s.hex_mode);
        let in_terminal = !hex_mode && focused == Some(tid);
        let in_view = focused.is_none() || focused == Some(tid) || focused == Some(hid);

        if !in_view {
            return;
        }
        if pressed(Modifiers::NONE, Key::PageUp)
            && let Some(s) = self.ws.session_mut(active_id)
        {
            s.view_mut().page_up();
        }
        if pressed(Modifiers::NONE, Key::PageDown)
            && let Some(s) = self.ws.session_mut(active_id)
        {
            s.view_mut().page_down();
        }

        let events = ctx.input(|i| i.events.clone());
        let (encoding, enter) = match self.ws.session(active_id) {
            Some(s) => (s.cfg.encoding, s.cfg.enter),
            None => return,
        };
        let mut out: Vec<u8> = Vec::new();
        for event in events {
            match event {
                Event::Copy => match self.selected_text(active_id) {
                    Some(text) => ctx.copy_text(text),
                    None if in_terminal => out.push(0x03),
                    None => {}
                },
                Event::Cut if in_terminal => out.push(0x18),
                Event::Paste(text) if in_terminal => self.transmit_text_to(active_id, &text),
                Event::Text(text) if in_terminal => out.extend(encoding.encode(&text)),
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if modifiers.ctrl && !modifiers.alt && key == Key::A && !in_terminal
                        && let Some(s) = self.ws.session_mut(active_id)
                    {
                        let n = if s.hex_mode { s.session.rows.len() } else { s.session.lines.len() };
                        s.view_mut().select_all(n);
                    }
                    if !in_terminal {
                        continue;
                    }
                    let fixed: &[u8] = match key {
                        Key::Enter => enter.bytes(),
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
            self.transmit_to(active_id, out);
            if let Some(s) = self.ws.session_mut(active_id) {
                s.terminal.to_end();
            }
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let lang = self.settings.language;

        egui::MenuBar::new().ui(ui, |ui| {
            // Datei / File
            ui.menu_button(tr(lang, "Datei", "File"), |ui| {
                if ui.button(tr(lang, "Neue Session (Ctrl+T)", "New Session (Ctrl+T)")).clicked() {
                    self.spawn_session_in_pane(self.ws.active_pane, None);
                    ui.close();
                }
                if ui.button(tr(lang, "Aktive Session schließen (Ctrl+W)", "Close Active Session (Ctrl+W)")).clicked() {
                    if let Some(id) = self.ws.active_session_id() {
                        self.request_close_session(id);
                    }
                    ui.close();
                }
                ui.separator();
                ui.menu_button(tr(lang, "Exportieren", "Export"), |ui| {
                    let mut wanted: Option<(&str, Vec<u8>)> = None;
                    if let Some(s) = self.ws.active_session() {
                        if ui.button(tr(lang, "Text mit Zeitstempel (.txt)", "Text with timestamps (.txt)")).clicked() {
                            wanted = Some(("txt", s.session.export_text(true).into_bytes()));
                        }
                        if ui.button(tr(lang, "Nur Text (.txt)", "Text only (.txt)")).clicked() {
                            wanted = Some(("txt", s.session.export_text(false).into_bytes()));
                        }
                        if ui.button(tr(lang, "Empfangene Rohdaten (.bin)", "Received bytes (.bin)")).clicked() {
                            wanted = Some(("bin", s.session.export_bin()));
                        }
                        if ui.button(tr(lang, "HEX-Dump mit Zeitstempel (.hex)", "Hex dump with timestamps (.hex)")).clicked() {
                            wanted = Some(("hex", s.session.export_hex().into_bytes()));
                        }
                        if ui.button(tr(lang, "Tabelle für Excel (.csv)", "Table for Excel (.csv)")).clicked() {
                            wanted = Some(("csv", s.session.export_csv().into_bytes()));
                        }
                    }
                    if let Some((ext, data)) = wanted {
                        ui.close();
                        self.export_active(ext, data);
                    }
                });
                if ui.button(tr(lang, "Log-Ordner öffnen", "Open Log Folder")).clicked() {
                    modals::open_log_folder(&mut self.notice);
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "Einstellungen…", "Settings…")).clicked() {
                    self.modals.show_settings = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "Beenden", "Exit")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });

            // Verbindung / Connection
            ui.menu_button(tr(lang, "Verbindung", "Connection"), |ui| {
                let connected = self.ws.active_session().is_some_and(|s| s.is_connected_or_connecting());
                if connected {
                    if ui.button(tr(lang, "Aktive Session trennen", "Disconnect Active Session")).clicked() {
                        if let Some(s) = self.ws.active_session_mut() {
                            s.disconnect();
                        }
                        ui.close();
                    }
                } else if ui.button(tr(lang, "Aktive Session verbinden", "Connect Active Session")).clicked() {
                    if let Some(s) = self.ws.active_session_mut() {
                        s.connect(&ctx, &mut self.settings, &self.devices);
                    }
                    ui.close();
                }
                if ui.button(tr(lang, "Alle Sessions verbinden", "Connect All Sessions")).clicked() {
                    for s in &mut self.ws.sessions {
                        if !s.is_connected_or_connecting() && !s.port.is_empty() {
                            s.connect(&ctx, &mut self.settings, &self.devices);
                        }
                    }
                    ui.close();
                }
                if ui.button(tr(lang, "Alle Sessions trennen", "Disconnect All Sessions")).clicked() {
                    self.ws.disconnect_all();
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "Ports aktualisieren", "Refresh Ports")).clicked() {
                    self.devices = devices::list();
                    ui.close();
                }
                ui.menu_button(tr(lang, "Zuletzt verwendet", "Recent Ports"), |ui| {
                    if self.settings.recent.is_empty() {
                        ui.label(tr(lang, "Noch keine Verbindungen", "No connections yet"));
                    }
                    let recent = self.settings.recent.clone();
                    for r in &recent {
                        let cfg_sum = self.settings.ports.get(&r.port).map(PortSettings::summary).unwrap_or_default();
                        if ui.button(format!("{}   [{cfg_sum}]", r.name)).clicked() {
                            if let Some(s) = self.ws.active_session_mut() {
                                let was_conn = s.is_connected_or_connecting();
                                s.disconnect();
                                s.select_port(r.port.clone(), &self.settings, &self.devices);
                                if was_conn {
                                    s.connect(&ctx, &mut self.settings, &self.devices);
                                }
                            }
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button(tr(lang, "Port-Einstellungen…", "Port Settings…")).clicked() {
                    self.modals.show_port_settings = true;
                    ui.close();
                }
                if ui.button(tr(lang, "Geräte-Info…", "Device Info…")).clicked() {
                    self.devices = devices::list();
                    self.modals.show_info = true;
                    ui.close();
                }
            });

            // Ansicht / View
            ui.menu_button(tr(lang, "Ansicht", "View"), |ui| {
                if ui.checkbox(&mut self.settings.sidebar_open, tr(lang, "Sessions-Seitenleiste (Ctrl+B)", "Sessions Sidebar (Ctrl+B)")).clicked() {
                    ui.close();
                }
                if ui.checkbox(&mut self.send_open, tr(lang, "Sende-Panel", "Send Panel")).clicked() {
                    ui.close();
                }
                if ui.button(tr(lang, "Suchen / Zu Uhrzeit (Ctrl+F)", "Find / Go to Time (Ctrl+F)")).clicked() {
                    self.open_search_active();
                    ui.close();
                }
                ui.separator();
                ui.menu_button(tr(lang, "Split-Layout (Nebeneinander)", "Split Layout (Side-by-Side)"), |ui| {
                    let port = self.default_next_port();
                    let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                    for (layout, label) in [
                        (SplitLayout::Single, tr(lang, "1 Terminal (Einzeln)", "1 Pane (Single)")),
                        (SplitLayout::Columns2, tr(lang, "2 Nebeneinander", "2 Side-by-Side")),
                        (SplitLayout::Columns3, tr(lang, "3 Nebeneinander", "3 Side-by-Side")),
                        (SplitLayout::Grid2x2, tr(lang, "2×2 Raster (4 Terminals)", "2×2 Grid (4 Panes)")),
                    ] {
                        if ui.selectable_label(self.ws.layout == layout, label).clicked() {
                            self.ws.set_layout(layout, &port, &cfg);
                            ui.close();
                        }
                    }
                });
                if ui.button(tr(lang, "Aktiven Tab nach rechts teilen", "Split Active Tab Right")).clicked() {
                    if let Some(id) = self.ws.active_session_id() {
                        let port = self.default_next_port();
                        let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                        self.ws.split_session_right(id, &port, &cfg);
                    }
                    ui.close();
                }
                ui.separator();
                ui.menu_button(tr(lang, "Zeitstempel", "Timestamps"), |ui| {
                    for &fmt in &TimeFormat::ALL {
                        if ui.selectable_label(self.settings.time_format == fmt, fmt.label()).clicked() {
                            self.settings.time_format = fmt;
                            ui.close();
                        }
                    }
                });
                ui.menu_button(tr(lang, "Farbschema", "Theme"), |ui| {
                    if ui.selectable_label(self.settings.dark, tr(lang, "🌙 Dunkel (Slate & Signal)", "🌙 Dark (Slate & Signal)")).clicked() {
                        self.settings.dark = true;
                        theme::apply(&ctx, true);
                        ui.close();
                    }
                    if ui.selectable_label(!self.settings.dark, tr(lang, "☀ Hell", "☀ Light")).clicked() {
                        self.settings.dark = false;
                        theme::apply(&ctx, false);
                        ui.close();
                    }
                });
                ui.menu_button(tr(lang, "Sprache / Language", "Language / Sprache"), |ui| {
                    for &l in &Language::ALL {
                        if ui.selectable_label(self.settings.language == l, l.label()).clicked() {
                            self.settings.language = l;
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button(tr(lang, "Aktives Terminal leeren", "Clear Active Terminal")).clicked() {
                    if let Some(s) = self.ws.active_session_mut() {
                        s.clear_view();
                    }
                    ui.close();
                }
            });

            // Makros / Macros
            ui.menu_button(tr(lang, "Makros", "Macros"), |ui| {
                if self.recorder.is_some() {
                    if ui.button(tr(lang, "■ Aufnahme stoppen & speichern", "■ Stop Recording & Save")).clicked() {
                        self.stop_recording_and_save();
                        ui.close();
                    }
                } else if ui.button(tr(lang, "● Neues Makro aufnehmen", "● Record New Macro")).clicked() {
                    self.start_recording();
                    ui.close();
                }
                if ui.button(tr(lang, "Makro-Manager öffnen…", "Open Macro Manager…")).clicked() {
                    self.modals.show_macros = true;
                    ui.close();
                }
                if self.ws.active_session().is_some_and(|s| s.macro_runner.is_some()) {
                    ui.separator();
                    if ui.button(tr(lang, "■ Laufendes Makro stoppen", "■ Stop Running Macro")).clicked() {
                        if let Some(s) = self.ws.active_session_mut() {
                            s.stop_macro();
                        }
                        ui.close();
                    }
                }
                if !self.settings.macros.is_empty() {
                    ui.separator();
                    let macros = self.settings.macros.clone();
                    for m in macros {
                        if ui.button(format!("▶ {}", m.name)).clicked() {
                            if let Some(s) = self.ws.active_session_mut() {
                                s.start_macro(m);
                            }
                            ui.close();
                        }
                    }
                }
            });

            // Trigger / Triggers
            ui.menu_button(tr(lang, "Trigger", "Triggers"), |ui| {
                if ui.checkbox(&mut self.settings.triggers_enabled, tr(lang, "⚡ Trigger global aktiv", "⚡ Triggers Enabled Globally")).clicked() {
                    ui.close();
                }
                if ui.button(tr(lang, "Trigger-Manager öffnen…", "Open Trigger Manager…")).clicked() {
                    self.modals.show_triggers = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "+ Beispiel 'PING → PONG' anlegen", "+ Add 'PING → PONG' Example")).clicked() {
                    self.settings.triggers.push(TriggerRule::ping_pong_example(true));
                    self.modals.selected_trigger_idx = self.settings.triggers.len() - 1;
                    self.modals.show_triggers = true;
                    ui.close();
                }
            });

            // Hilfe / Help
            ui.menu_button(tr(lang, "Hilfe", "Help"), |ui| {
                if ui.button(tr(lang, "Tastenkürzel & Über TermOLine", "Shortcuts & About TermOLine")).clicked() {
                    self.modals.show_help = true;
                    ui.close();
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(rec) = &self.recorder
                    && theme::danger_button(ui, p, &format!("● REC ({}) ■", rec.step_count()))
                        .on_hover_text(tr(lang, "Aufnahme stoppen & speichern", "Stop recording & save"))
                        .clicked()
                {
                    self.stop_recording_and_save();
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let lang = self.settings.language;
        let Some(active_id) = self.ws.active_session_id() else { return };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;

            // Sidebar toggle
            let sb_icon = if self.settings.sidebar_open { "◧" } else { "☰" };
            if theme::toggle_button(ui, p, self.settings.sidebar_open, sb_icon)
                .on_hover_text(tr(lang, "Sessions-Seitenleiste (Ctrl+B)", "Sessions Sidebar (Ctrl+B)"))
                .clicked()
            {
                self.settings.sidebar_open = !self.settings.sidebar_open;
            }

            // ApiOTeam-style brand dot + name
            let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
            theme::paint_status_dot(ui.painter(), dot_rect.center(), 4.5, p.accent, true);
            ui.label(RichText::new("TermOLine").strong().size(13.5).color(p.text_primary));
            ui.label(RichText::new("/").color(p.border_strong));

            // Port selector for active session
            let (cur_port, cur_baud, cur_connected, cur_hex) = self
                .ws
                .session(active_id)
                .map(|s| (s.port.clone(), s.cfg.baud, s.is_connected_or_connecting(), s.hex_mode))
                .unwrap_or_default();

            let mut selected_port = cur_port.clone();
            let port_label = self
                .devices
                .iter()
                .find(|d| d.port == cur_port)
                .map(Device::label)
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| {
                    if cur_port.is_empty() {
                        tr(lang, "Port wählen…", "Select port…").into()
                    } else {
                        cur_port.clone()
                    }
                });
            egui::ComboBox::from_id_salt("tb_port")
                .selected_text(port_label)
                .width(195.0)
                .show_ui(ui, |ui| {
                    if self.devices.is_empty() {
                        ui.label(tr(lang, "Keine COM-Ports gefunden", "No COM ports found"));
                    }
                    for d in &self.devices {
                        ui.selectable_value(&mut selected_port, d.port.clone(), d.label());
                    }
                });
            if selected_port != cur_port
                && let Some(s) = self.ws.session_mut(active_id)
            {
                let was_conn = s.is_connected_or_connecting();
                s.disconnect();
                s.select_port(selected_port, &self.settings, &self.devices);
                if was_conn {
                    s.connect(&ctx, &mut self.settings, &self.devices);
                }
            }

            if ui
                .button("⟳")
                .on_hover_text(tr(lang, "COM-Ports aktualisieren", "Refresh COM ports"))
                .clicked()
            {
                self.devices = devices::list();
            }

            // Quick Baud selector
            let mut new_baud = cur_baud;
            egui::ComboBox::from_id_salt("tb_baud")
                .selected_text(format!("{cur_baud}"))
                .width(78.0)
                .show_ui(ui, |ui| {
                    for rate in BAUD_RATES {
                        ui.selectable_value(&mut new_baud, rate, rate.to_string());
                    }
                });
            if new_baud != cur_baud
                && let Some(s) = self.ws.session_mut(active_id)
            {
                s.cfg.baud = new_baud;
                self.settings.ports.insert(s.port.clone(), s.cfg.clone());
                if s.is_connected_or_connecting() {
                    s.connect(&ctx, &mut self.settings, &self.devices);
                }
            }

            // Primary Connect / Disconnect button
            if cur_connected {
                if theme::danger_button(ui, p, tr(lang, "■ Trennen", "■ Disconnect")).clicked()
                    && let Some(s) = self.ws.session_mut(active_id)
                {
                    s.disconnect();
                }
            } else if theme::accent_button(ui, p, tr(lang, "▶ Verbinden", "▶ Connect")).clicked()
                && let Some(s) = self.ws.session_mut(active_id)
            {
                s.connect(&ctx, &mut self.settings, &self.devices);
            }

            // Port Settings button (keeps toolbar uncluttered!)
            if theme::toggle_button(ui, p, self.modals.show_port_settings, tr(lang, "⚙ Port", "⚙ Port"))
                .on_hover_text(tr(
                    lang,
                    "Datenbits, Parität, Flow, DTR/RTS, Zeichensatz, Reconnect",
                    "Data bits, Parity, Flow, DTR/RTS, Encoding, Reconnect",
                ))
                .clicked()
            {
                self.modals.show_port_settings = !self.modals.show_port_settings;
            }

            ui.separator();

            // Segmented Terminal | HEX switch
            egui::Frame::new()
                .fill(p.subtle)
                .stroke(Stroke::new(1.0, p.border_subtle))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if theme::toggle_button(ui, p, !cur_hex, "Terminal").clicked()
                            && let Some(s) = self.ws.session_mut(active_id)
                        {
                            s.hex_mode = false;
                            s.focus_terminal = true;
                        }
                        if theme::toggle_button(ui, p, cur_hex, "HEX").clicked()
                            && let Some(s) = self.ws.session_mut(active_id)
                        {
                            s.hex_mode = true;
                        }
                    });
                });

            // Split layout button + menu
            let is_split = self.ws.layout != SplitLayout::Single;
            if theme::toggle_button(ui, p, is_split, tr(lang, "◫ Split", "◫ Split"))
                .on_hover_text(tr(
                    lang,
                    "Zwischen 1 Terminal und 2 Terminals nebeneinander umschalten",
                    "Toggle between 1 pane and 2 panes side-by-side",
                ))
                .clicked()
            {
                let next = if is_split { SplitLayout::Single } else { SplitLayout::Columns2 };
                let port = self.default_next_port();
                let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                self.ws.set_layout(next, &port, &cfg);
            }
            ui.menu_button("▾", |ui| {
                let port = self.default_next_port();
                let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                for (layout, label) in [
                    (SplitLayout::Single, tr(lang, "1 Terminal", "1 Pane")),
                    (SplitLayout::Columns2, tr(lang, "2 Nebeneinander", "2 Side-by-Side")),
                    (SplitLayout::Columns3, tr(lang, "3 Nebeneinander", "3 Side-by-Side")),
                    (SplitLayout::Grid2x2, tr(lang, "2×2 Raster (4)", "2×2 Grid (4)")),
                ] {
                    if ui.selectable_label(self.ws.layout == layout, label).clicked() {
                        self.ws.set_layout(layout, &port, &cfg);
                        ui.close();
                    }
                }
            });

            ui.separator();

            if theme::toggle_button(ui, p, self.send_open, tr(lang, "📤 Senden", "📤 Send")).clicked() {
                self.send_open = !self.send_open;
            }
            let search_open = self.ws.session(active_id).is_some_and(|s| s.search.open);
            if theme::toggle_button(ui, p, search_open, tr(lang, "🔍 Suche", "🔍 Find"))
                .on_hover_text("Ctrl+F")
                .clicked()
                && let Some(s) = self.ws.session_mut(active_id)
            {
                s.search.open = !s.search.open;
                if s.search.open {
                    s.focus_search = true;
                }
            }

            if theme::toggle_button(ui, p, self.modals.show_macros || self.recorder.is_some(), tr(lang, "🎬 Makros", "🎬 Macros"))
                .on_hover_text(tr(lang, "Makros aufnehmen & abspielen", "Record & play macros"))
                .clicked()
            {
                self.modals.show_macros = !self.modals.show_macros;
            }

            let enabled_triggers = self.settings.triggers.iter().filter(|t| t.enabled).count();
            let trig_label = if enabled_triggers > 0 && self.settings.triggers_enabled {
                format!("⚡ {} ({enabled_triggers})", tr(lang, "Trigger", "Triggers"))
            } else {
                format!("⚡ {}", tr(lang, "Trigger", "Triggers"))
            };
            if theme::toggle_button(
                ui,
                p,
                self.modals.show_triggers || (self.settings.triggers_enabled && enabled_triggers > 0),
                &trig_label,
            )
            .on_hover_text(tr(lang, "Auto-Antwort Trigger (z. B. PING → PONG)", "Auto-reply triggers (e.g. PING → PONG)"))
            .clicked()
            {
                self.modals.show_triggers = !self.modals.show_triggers;
            }

            if ui
                .button(tr(lang, "Leeren", "Clear"))
                .on_hover_text(tr(lang, "Aktives Terminal leeren (Log-Datei bleibt erhalten)", "Clear active terminal (log file kept)"))
                .clicked()
                && let Some(s) = self.ws.session_mut(active_id)
            {
                s.clear_view();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::toggle_button(ui, p, self.modals.show_settings, "⚙")
                    .on_hover_text(tr(lang, "Einstellungen", "Settings"))
                    .clicked()
                {
                    self.modals.show_settings = !self.modals.show_settings;
                }
                let theme_icon = if self.settings.dark { "☀" } else { "🌙" };
                if ui
                    .button(theme_icon)
                    .on_hover_text(tr(lang, "Hell/Dunkel umschalten", "Toggle Light/Dark theme"))
                    .clicked()
                {
                    self.settings.dark = !self.settings.dark;
                    theme::apply(&ctx, self.settings.dark);
                }
                if ui
                    .button(self.settings.language.short())
                    .on_hover_text(tr(lang, "Sprache wechseln (DE/EN)", "Switch language (DE/EN)"))
                    .clicked()
                {
                    self.settings.language = match self.settings.language {
                        Language::De => Language::En,
                        Language::En => Language::De,
                    };
                }
            });
        });
    }

    fn sidebar(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let lang = self.settings.language;
        let now = Instant::now();
        let active_id = self.ws.active_session_id();

        // Sidebar Header
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(lang, "SESSIONS", "SESSIONS"))
                    .size(11.0)
                    .strong()
                    .color(p.text_muted),
            );
            theme::pill(ui, &self.ws.sessions.len().to_string(), p.subtle, p.text_secondary);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("+")
                    .on_hover_text(tr(lang, "Neue Session öffnen (Ctrl+T)", "Open new session (Ctrl+T)"))
                    .clicked()
                {
                    self.spawn_session_in_pane(self.ws.active_pane, None);
                }
                if ui
                    .small_button("⟳")
                    .on_hover_text(tr(lang, "Ports scannen", "Scan ports"))
                    .clicked()
                {
                    self.devices = devices::list();
                }
            });
        });
        ui.add_space(4.0);

        enum SidebarAction {
            Focus(u64),
            ToggleConnect(u64),
            SplitRight(u64),
            Rename(u64),
            PortSettings(u64),
            Clear(u64),
            Close(u64),
            OpenPort(String),
            PlayMacro(MacroDef),
        }
        let mut action: Option<SidebarAction> = None;

        egui::ScrollArea::vertical()
            .id_salt("sidebar_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // 1. Open Sessions with Live RX Activity Bars
                for s in &self.ws.sessions {
                    let is_active = Some(s.id) == active_id;
                    let level = s.activity.level_at(now);
                    let elapsed = s.activity.elapsed_secs_at(now);
                    let rate = s.activity.bytes_per_sec_at(now);
                    let pane_idx = self.ws.pane_of(s.id);
                    let status_col = state_color(&s.link_state, p);

                    let base_fill = if is_active { p.accent_soft } else { p.subtle };
                    let border_col = if is_active { p.accent } else { p.border_subtle };

                    let card = egui::Frame::new()
                        .fill(base_fill)
                        .stroke(Stroke::new(1.0, border_col))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());

                            // Top row: status dot, title, pane badge, quick connect/disconnect
                            ui.horizontal(|ui| {
                                let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                                theme::paint_status_dot(
                                    ui.painter(),
                                    dot_r.center(),
                                    4.0,
                                    status_col,
                                    s.link_state == State::Connected,
                                );

                                let title_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(s.display_title())
                                            .strong()
                                            .color(p.text_primary),
                                    )
                                    .sense(Sense::click()),
                                );
                                if title_resp.clicked() {
                                    action = Some(SidebarAction::Focus(s.id));
                                }

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let btn_txt = if s.is_connected_or_connecting() { "■" } else { "▶" };
                                    let tip = if s.is_connected_or_connecting() {
                                        tr(lang, "Trennen", "Disconnect")
                                    } else {
                                        tr(lang, "Verbinden", "Connect")
                                    };
                                    if ui.small_button(btn_txt).on_hover_text(tip).clicked() {
                                        action = Some(SidebarAction::ToggleConnect(s.id));
                                    }
                                    if self.ws.panes.len() > 1
                                        && let Some(pi) = pane_idx
                                    {
                                        theme::pill(ui, &format!("P{}", pi + 1), p.surface, p.text_muted);
                                    }
                                });
                            });

                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{} · RX {}", s.cfg.baud, format_bytes_short(s.session.rx_bytes)))
                                        .size(11.0)
                                        .color(p.text_secondary),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let pct = (level * 100.0).round() as u32;
                                    let age_label = match elapsed {
                                        Some(e) if e <= 1.0 => "100%".to_string(),
                                        Some(e) if e < 30.0 => format!("{pct}% · {:.0}s", e),
                                        Some(_) => "0%".into(),
                                        None => "—".into(),
                                    };
                                    let age_color = if level > 0.05 {
                                        p.activity_color(level)
                                    } else {
                                        p.text_muted
                                    };
                                    ui.label(RichText::new(age_label).size(10.5).monospace().color(age_color));
                                });
                            });

                            ui.add_space(4.0);

                            // Bottom full-width live RX Activity Bar (100% <= 1s, 0% >= 30s)
                            let (bar_rect, _) =
                                ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
                            theme::paint_activity_bar(ui.painter(), bar_rect, level, p);
                        });

                    // Subtle glowing RX activity tint overlaid softly across the card background when live!
                    let card_rect = card.response.rect;
                    if level > 0.01 {
                        let fill_w = card_rect.width() * level;
                        let glow_rect = Rect::from_min_size(card_rect.min, vec2(fill_w, card_rect.height()));
                        ui.painter().rect_filled(glow_rect, CornerRadius::same(6), p.activity_card_tint(level));
                    }

                    // Click whole card to focus + rich hover tooltip + context menu
                    let interact = ui.interact(card_rect, Id::unique(("sb_sess", s.id)), Sense::click());
                    if interact.clicked() && action.is_none() {
                        action = Some(SidebarAction::Focus(s.id));
                    }
                    let pct = (level * 100.0).round() as u32;
                    let tooltip = match elapsed {
                        Some(e) if e < 30.0 => format!(
                            "{} ({})\nRX {}: {}% ({:.1}s · {:.0} B/s)",
                            s.display_title(),
                            state_label(&s.link_state, lang),
                            tr(lang, "Aktivität", "Activity"),
                            pct,
                            e,
                            rate
                        ),
                        Some(e) => format!(
                            "{} ({})\nRX {}: 0% (>30s, {:.0}s)",
                            s.display_title(),
                            state_label(&s.link_state, lang),
                            tr(lang, "Aktivität", "Activity"),
                            e
                        ),
                        None => format!(
                            "{} ({})\n{}",
                            s.display_title(),
                            state_label(&s.link_state, lang),
                            tr(lang, "Noch keine Daten empfangen", "No data received yet")
                        ),
                    };
                    interact.clone().on_hover_text(tooltip);

                    interact.context_menu(|ui| {
                        let conn_lbl = if s.is_connected_or_connecting() {
                            tr(lang, "Trennen", "Disconnect")
                        } else {
                            tr(lang, "Verbinden", "Connect")
                        };
                        if ui.button(conn_lbl).clicked() {
                            action = Some(SidebarAction::ToggleConnect(s.id));
                            ui.close();
                        }
                        if ui.button(tr(lang, "Port-Einstellungen…", "Port Settings…")).clicked() {
                            action = Some(SidebarAction::PortSettings(s.id));
                            ui.close();
                        }
                        if ui.button(tr(lang, "In Split rechts öffnen", "Split Right")).clicked() {
                            action = Some(SidebarAction::SplitRight(s.id));
                            ui.close();
                        }
                        if ui.button(tr(lang, "Umbenennen…", "Rename…")).clicked() {
                            action = Some(SidebarAction::Rename(s.id));
                            ui.close();
                        }
                        if ui.button(tr(lang, "Leeren", "Clear")).clicked() {
                            action = Some(SidebarAction::Clear(s.id));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr(lang, "Schließen", "Close")).clicked() {
                            action = Some(SidebarAction::Close(s.id));
                            ui.close();
                        }
                    });

                    ui.add_space(5.0);
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                // 2. Available Ports quick-launch section
                ui.horizontal(|ui| {
                    let arrow = if self.ports_section_open { "▾" } else { "▸" };
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(format!("{arrow} {}", tr(lang, "VERFÜGBARE PORTS", "AVAILABLE PORTS")))
                                    .size(11.0)
                                    .strong()
                                    .color(p.text_muted),
                            )
                            .sense(Sense::click()),
                        )
                        .clicked()
                    {
                        self.ports_section_open = !self.ports_section_open;
                    }
                });
                if self.ports_section_open {
                    ui.add_space(3.0);
                    if self.devices.is_empty() {
                        ui.label(
                            RichText::new(tr(lang, "Keine Ports erkannt", "No ports detected"))
                                .small()
                                .color(p.text_muted),
                        );
                    } else {
                        for d in &self.devices {
                            let in_use = self.ws.sessions.iter().any(|s| s.port.eq_ignore_ascii_case(&d.port));
                            ui.horizontal(|ui| {
                                let txt = if in_use {
                                    RichText::new(d.label()).size(11.5).color(p.accent_text)
                                } else {
                                    RichText::new(d.label()).size(11.5).color(p.text_secondary)
                                };
                                if ui.add(egui::Button::new(txt).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)).clicked() {
                                    action = Some(SidebarAction::OpenPort(d.port.clone()));
                                }
                            });
                        }
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                // 3. Quick Macros section
                ui.horizontal(|ui| {
                    let arrow = if self.macros_section_open { "▾" } else { "▸" };
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(format!("{arrow} {}", tr(lang, "SCHNELL-MAKROS", "QUICK MACROS")))
                                    .size(11.0)
                                    .strong()
                                    .color(p.text_muted),
                            )
                            .sense(Sense::click()),
                        )
                        .clicked()
                    {
                        self.macros_section_open = !self.macros_section_open;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.recorder.is_some() {
                            if ui.small_button("■").on_hover_text(tr(lang, "Aufnahme stoppen", "Stop recording")).clicked() {
                                self.stop_recording_and_save();
                            }
                        } else if ui.small_button("●").on_hover_text(tr(lang, "Makro aufnehmen", "Record macro")).clicked() {
                            self.start_recording();
                        }
                    });
                });
                if self.macros_section_open {
                    ui.add_space(3.0);
                    if self.settings.macros.is_empty() {
                        ui.label(
                            RichText::new(tr(lang, "Keine Makros gespeichert", "No macros saved"))
                                .small()
                                .color(p.text_muted),
                        );
                    } else {
                        for m in &self.settings.macros {
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("▶ {}", m.name)).size(11.5).color(p.text_primary),
                                        )
                                        .fill(p.subtle)
                                        .corner_radius(CornerRadius::same(4)),
                                    )
                                    .clicked()
                                {
                                    action = Some(SidebarAction::PlayMacro(m.clone()));
                                }
                            });
                        }
                    }
                }
            });

        // Apply deferred sidebar action cleanly
        if let Some(act) = action {
            match act {
                SidebarAction::Focus(id) => self.ws.focus_session(id),
                SidebarAction::ToggleConnect(id) => {
                    if let Some(s) = self.ws.session_mut(id) {
                        if s.is_connected_or_connecting() {
                            s.disconnect();
                        } else {
                            s.connect(&ctx, &mut self.settings, &self.devices);
                        }
                    }
                }
                SidebarAction::SplitRight(id) => {
                    let port = self.default_next_port();
                    let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                    self.ws.split_session_right(id, &port, &cfg);
                }
                SidebarAction::Rename(id) => {
                    if let Some(s) = self.ws.session(id) {
                        self.modals.rename_session_id = Some(id);
                        self.modals.rename_buffer = s.custom_title.clone();
                    }
                }
                SidebarAction::PortSettings(id) => {
                    self.ws.focus_session(id);
                    self.modals.show_port_settings = true;
                }
                SidebarAction::Clear(id) => {
                    if let Some(s) = self.ws.session_mut(id) {
                        s.clear_view();
                    }
                }
                SidebarAction::Close(id) => {
                    self.request_close_session(id);
                }
                SidebarAction::OpenPort(port) => {
                    // If a session already uses this port, focus it; otherwise open a new tab!
                    if let Some(existing) = self.ws.sessions.iter().find(|s| s.port.eq_ignore_ascii_case(&port)).map(|s| s.id) {
                        self.ws.focus_session(existing);
                    } else {
                        let new_id = self.spawn_session_in_pane(self.ws.active_pane, Some(port));
                        self.ws.focus_session(new_id);
                    }
                }
                SidebarAction::PlayMacro(mac) => {
                    if let Some(s) = self.ws.active_session_mut() {
                        s.start_macro(mac);
                    }
                }
            }
        }
    }

    /// Renders the central multi-pane split area (1, 2, 3 side-by-side or 2x2 grid) with draggable dividers.
    fn workspace_area(&mut self, ui: &mut Ui, p: &Palette) {
        self.ws.sync_weights();
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());

        const DIVIDER: f32 = 5.0;
        let pane_count = self.ws.panes.len();
        if pane_count == 0 {
            return;
        }

        match self.ws.layout {
            SplitLayout::Single => {
                self.render_pane(ui, 0, full, p);
            }
            SplitLayout::Columns2 | SplitLayout::Columns3 => {
                let n = pane_count.min(self.ws.col_weights.len());
                let total_div = DIVIDER * (n.saturating_sub(1) as f32);
                let usable_w = (full.width() - total_div).max(100.0);
                let w_sum: f32 = self.ws.col_weights[..n].iter().sum::<f32>().max(0.1);

                let mut x = full.left();
                let mut rects = Vec::with_capacity(n);
                for &weight in self.ws.col_weights.iter().take(n) {
                    let w = usable_w * (weight / w_sum);
                    rects.push(Rect::from_min_size(pos2(x, full.top()), vec2(w, full.height())));
                    x += w + DIVIDER;
                }

                // Render panes
                for (i, rect) in rects.iter().enumerate() {
                    self.render_pane(ui, i, *rect, p);
                }

                // Draggable vertical dividers between columns
                for i in 0..(n - 1) {
                    let div_rect = Rect::from_min_size(
                        pos2(rects[i].right(), full.top()),
                        vec2(DIVIDER, full.height()),
                    );
                    let resp = ui.interact(div_rect, Id::unique(("vsplit", i)), Sense::drag());
                    if resp.hovered() || resp.dragged() {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    }
                    let line_col = if resp.hovered() || resp.dragged() { p.accent } else { p.border_subtle };
                    ui.painter().rect_filled(div_rect, 0.0, p.surface);
                    ui.painter().line_segment(
                        [pos2(div_rect.center().x, div_rect.top()), pos2(div_rect.center().x, div_rect.bottom())],
                        Stroke::new(if resp.hovered() || resp.dragged() { 2.0 } else { 1.0 }, line_col),
                    );
                    if resp.dragged() {
                        let dx = resp.drag_delta().x / usable_w * w_sum;
                        let min_w = 0.15 * w_sum;
                        let combined = self.ws.col_weights[i] + self.ws.col_weights[i + 1];
                        let left_w = (self.ws.col_weights[i] + dx).clamp(min_w, (combined - min_w).max(min_w));
                        self.ws.col_weights[i] = left_w;
                        self.ws.col_weights[i + 1] = (combined - left_w).max(min_w);
                    }
                }
            }
            SplitLayout::Grid2x2 => {
                let usable_w = (full.width() - DIVIDER).max(120.0);
                let usable_h = (full.height() - DIVIDER).max(120.0);
                let w_sum = (self.ws.col_weights[0] + self.ws.col_weights[1]).max(0.1);
                let h_sum = (self.ws.row_weights[0] + self.ws.row_weights[1]).max(0.1);
                let w0 = usable_w * (self.ws.col_weights[0] / w_sum);
                let w1 = usable_w - w0;
                let h0 = usable_h * (self.ws.row_weights[0] / h_sum);
                let h1 = usable_h - h0;

                let rects = [
                    Rect::from_min_size(pos2(full.left(), full.top()), vec2(w0, h0)),
                    Rect::from_min_size(pos2(full.left() + w0 + DIVIDER, full.top()), vec2(w1, h0)),
                    Rect::from_min_size(pos2(full.left(), full.top() + h0 + DIVIDER), vec2(w0, h1)),
                    Rect::from_min_size(pos2(full.left() + w0 + DIVIDER, full.top() + h0 + DIVIDER), vec2(w1, h1)),
                ];
                for (i, rect) in rects.iter().enumerate() {
                    if i < self.ws.panes.len() {
                        self.render_pane(ui, i, *rect, p);
                    }
                }

                // Vertical splitter
                let v_div = Rect::from_min_size(pos2(full.left() + w0, full.top()), vec2(DIVIDER, full.height()));
                let v_resp = ui.interact(v_div, Id::unique("grid_vsplit"), Sense::drag());
                if v_resp.hovered() || v_resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                ui.painter().rect_filled(v_div, 0.0, p.surface);
                ui.painter().line_segment(
                    [pos2(v_div.center().x, v_div.top()), pos2(v_div.center().x, v_div.bottom())],
                    Stroke::new(
                        if v_resp.hovered() || v_resp.dragged() { 2.0 } else { 1.0 },
                        if v_resp.hovered() || v_resp.dragged() { p.accent } else { p.border_subtle },
                    ),
                );
                if v_resp.dragged() {
                    let dx = v_resp.drag_delta().x / usable_w * w_sum;
                    let left = (self.ws.col_weights[0] + dx).clamp(0.2 * w_sum, 0.8 * w_sum);
                    self.ws.col_weights[0] = left;
                    self.ws.col_weights[1] = w_sum - left;
                }

                // Horizontal splitter
                let h_div = Rect::from_min_size(pos2(full.left(), full.top() + h0), vec2(full.width(), DIVIDER));
                let h_resp = ui.interact(h_div, Id::unique("grid_hsplit"), Sense::drag());
                if h_resp.hovered() || h_resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                }
                ui.painter().rect_filled(h_div, 0.0, p.surface);
                ui.painter().line_segment(
                    [pos2(h_div.left(), h_div.center().y), pos2(h_div.right(), h_div.center().y)],
                    Stroke::new(
                        if h_resp.hovered() || h_resp.dragged() { 2.0 } else { 1.0 },
                        if h_resp.hovered() || h_resp.dragged() { p.accent } else { p.border_subtle },
                    ),
                );
                if h_resp.dragged() {
                    let dy = h_resp.drag_delta().y / usable_h * h_sum;
                    let top = (self.ws.row_weights[0] + dy).clamp(0.2 * h_sum, 0.8 * h_sum);
                    self.ws.row_weights[0] = top;
                    self.ws.row_weights[1] = h_sum - top;
                }
            }
        }
    }

    /// Renders a single pane: its Tab Bar, optional Search Strip, and Terminal/HEX viewport.
    fn render_pane(&mut self, parent_ui: &mut Ui, pane_idx: usize, rect: Rect, p: &Palette) {
        let mut child_ui = parent_ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child_ui.set_clip_rect(rect);

        let tab_bar_rect = Rect::from_min_size(rect.min, vec2(rect.width(), 32.0));
        if self.render_pane_tab_bar(&mut child_ui, pane_idx, tab_bar_rect, p) {
            return;
        }

        let Some(sid) = self.ws.panes.get(pane_idx).and_then(|pn| pn.active_session()) else {
            return;
        };

        let mut content_top = tab_bar_rect.bottom();
        if self.ws.session(sid).is_some_and(|s| s.search.open) {
            let s_rect = Rect::from_min_size(pos2(rect.left(), content_top), vec2(rect.width(), 34.0));
            child_ui.painter().rect_filled(s_rect, 0.0, p.subtle);
            child_ui.painter().line_segment(
                [pos2(s_rect.left(), s_rect.bottom()), pos2(s_rect.right(), s_rect.bottom())],
                Stroke::new(1.0, p.border_subtle),
            );
            let mut s_ui = child_ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(s_rect.shrink2(vec2(8.0, 4.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            self.session_search_bar(&mut s_ui, sid);
            content_top = s_rect.bottom();
        }

        let view_rect = Rect::from_min_max(pos2(rect.left(), content_top), rect.max);
        self.render_pane_viewport(&mut child_ui, pane_idx, sid, view_rect, p);
    }

    /// Renders a pane's tab bar. Returns `true` if pane layout mutated and caller should stop rendering this pane.
    fn render_pane_tab_bar(&mut self, child_ui: &mut Ui, pane_idx: usize, tab_bar_rect: Rect, p: &Palette) -> bool {
        let is_focused_pane = self.ws.active_pane == pane_idx;
        let lang = self.settings.language;
        let now = Instant::now();

        child_ui.painter().rect_filled(tab_bar_rect, 0.0, p.surface);
        child_ui.painter().line_segment(
            [pos2(tab_bar_rect.left(), tab_bar_rect.bottom()), pos2(tab_bar_rect.right(), tab_bar_rect.bottom())],
            Stroke::new(1.0, p.border_subtle),
        );

        let mut tab_action: Option<TabAction> = None;
        let pane_tabs = self.ws.panes.get(pane_idx).map(|pn| pn.tabs.clone()).unwrap_or_default();
        let active_tab_idx = self.ws.panes.get(pane_idx).map_or(0, |pn| pn.active_tab);
        let total_panes = self.ws.panes.len();

        let mut tb_ui = child_ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tab_bar_rect.shrink2(vec2(4.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tb_ui.spacing_mut().item_spacing.x = 3.0;

        for (ti, &sid) in pane_tabs.iter().enumerate() {
            let is_active_tab = ti == active_tab_idx;
            let Some(sess) = self.ws.session(sid) else { continue };
            let title = sess.display_title();
            let baud = sess.cfg.baud;
            let status_col = state_color(&sess.link_state, p);
            let rx_level = sess.activity.level_at(now);
            let is_conn = sess.is_connected_or_connecting();

            let mut close_rect = Rect::NOTHING;
            let tab_bg = if is_active_tab { p.canvas } else { Color32::TRANSPARENT };
            let tab_frame = egui::Frame::new()
                .fill(tab_bg)
                .stroke(Stroke::new(
                    1.0,
                    if is_active_tab { p.border_subtle } else { Color32::TRANSPARENT },
                ))
                .corner_radius(CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 })
                .inner_margin(Margin::symmetric(8, 4))
                .show(&mut tb_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (dr, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                        theme::paint_status_dot(ui.painter(), dr.center(), 3.5, status_col, rx_level > 0.2);

                        let lbl_col = if is_active_tab { p.text_primary } else { p.text_secondary };
                        let lbl = ui.add(
                            egui::Label::new(RichText::new(&title).size(12.0).strong().color(lbl_col))
                                .sense(Sense::click()),
                        );
                        if lbl.clicked() {
                            tab_action = Some(TabAction::Select(ti));
                        }
                        if is_active_tab {
                            ui.label(RichText::new(format!("{baud}")).size(10.0).color(p.text_muted));
                        }
                        let close_btn = ui
                            .add(
                                egui::Button::new(RichText::new("×").size(13.0).color(p.text_muted))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE),
                            )
                            .on_hover_text(tr(lang, "Tab schließen", "Close tab"));
                        close_rect = close_btn.rect;
                        if close_btn.clicked() {
                            tab_action = Some(TabAction::Close(sid));
                        }
                    });
                });

            let tr_rect = tab_frame.response.rect;
            if is_active_tab {
                let accent = if is_focused_pane { p.accent } else { p.border_strong };
                tb_ui.painter().line_segment(
                    [pos2(tr_rect.left() + 2.0, tr_rect.top() + 1.0), pos2(tr_rect.right() - 2.0, tr_rect.top() + 1.0)],
                    Stroke::new(2.0, accent),
                );
            }
            if rx_level > 0.02 {
                let w = tr_rect.width() * rx_level;
                tb_ui.painter().line_segment(
                    [pos2(tr_rect.left(), tr_rect.bottom() - 1.0), pos2(tr_rect.left() + w, tr_rect.bottom() - 1.0)],
                    Stroke::new(2.0, p.activity_color(rx_level)),
                );
            }

            // Exclude the close button rect so clicks on "×" are never intercepted by the tab click area.
            let body_max_x = (close_rect.left() - 2.0).max(tr_rect.left() + 1.0);
            let body_rect = Rect::from_min_max(tr_rect.min, pos2(body_max_x, tr_rect.bottom()));
            let tab_resp = tb_ui.interact(body_rect, Id::unique(("pane_tab", pane_idx, sid)), Sense::click());
            if tab_resp.clicked() && tab_action.is_none() {
                tab_action = Some(TabAction::Select(ti));
            }
            if tab_resp.middle_clicked() {
                tab_action = Some(TabAction::Close(sid));
            }
            tab_resp.context_menu(|ui| {
                let conn_lbl = if is_conn { tr(lang, "Trennen", "Disconnect") } else { tr(lang, "Verbinden", "Connect") };
                if ui.button(conn_lbl).clicked() {
                    tab_action = Some(TabAction::ToggleConnect(sid));
                    ui.close();
                }
                if ui.button(tr(lang, "Port-Einstellungen…", "Port Settings…")).clicked() {
                    tab_action = Some(TabAction::PortSettings(sid));
                    ui.close();
                }
                if ui.button(tr(lang, "Umbenennen…", "Rename…")).clicked() {
                    tab_action = Some(TabAction::Rename(sid));
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "In Split rechts teilen", "Split Right")).clicked() {
                    tab_action = Some(TabAction::SplitRight(sid));
                    ui.close();
                }
                if total_panes > 1 {
                    for target in 0..total_panes {
                        if target != pane_idx
                            && ui.button(format!("{} P{}", tr(lang, "Verschieben nach", "Move to"), target + 1)).clicked()
                        {
                            tab_action = Some(TabAction::MoveToPane(sid, target));
                            ui.close();
                        }
                    }
                }
                ui.separator();
                if ui.button(tr(lang, "Leeren", "Clear")).clicked() {
                    tab_action = Some(TabAction::Clear(sid));
                    ui.close();
                }
                if ui.button(tr(lang, "Tab schließen", "Close Tab")).clicked() {
                    tab_action = Some(TabAction::Close(sid));
                    ui.close();
                }
            });
        }

        if tb_ui
            .add(
                egui::Button::new(RichText::new("+").strong().color(p.text_secondary))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE),
            )
            .on_hover_text(tr(lang, "Neuen Tab in diesem Bereich öffnen", "New tab in this pane"))
            .clicked()
        {
            tab_action = Some(TabAction::NewTab);
        }

        tb_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(active_sid) = self.ws.panes.get(pane_idx).and_then(|pn| pn.active_session())
                && ui
                    .small_button("◫")
                    .on_hover_text(tr(lang, "Diesen Tab nach rechts teilen", "Split this tab right"))
                    .clicked()
            {
                tab_action = Some(TabAction::SplitRight(active_sid));
            }
            if total_panes > 1 {
                theme::pill(
                    ui,
                    &format!("P{}", pane_idx + 1),
                    if is_focused_pane { p.accent_soft } else { p.subtle },
                    if is_focused_pane { p.accent_text } else { p.text_muted },
                );
            }
        });

        let ctx = child_ui.ctx().clone();
        if let Some(act) = tab_action {
            return self.apply_tab_action(&ctx, pane_idx, act);
        }
        false
    }

    fn apply_tab_action(&mut self, ctx: &egui::Context, pane_idx: usize, act: TabAction) -> bool {
        match act {
            TabAction::Select(ti) => {
                if let Some(pn) = self.ws.panes.get_mut(pane_idx) {
                    pn.active_tab = ti;
                    self.ws.active_pane = pane_idx;
                    if let Some(sid) = pn.active_session()
                        && let Some(s) = self.ws.session_mut(sid)
                    {
                        s.focus_terminal = true;
                    }
                }
                false
            }
            TabAction::Close(sid) => {
                self.request_close_session(sid);
                true
            }
            TabAction::NewTab => {
                self.spawn_session_in_pane(pane_idx, None);
                false
            }
            TabAction::SplitRight(sid) => {
                let port = self.default_next_port();
                let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
                self.ws.split_session_right(sid, &port, &cfg);
                true
            }
            TabAction::MoveToPane(sid, target) => {
                self.ws.move_tab_to_pane(sid, target);
                true
            }
            TabAction::ToggleConnect(sid) => {
                if let Some(s) = self.ws.session_mut(sid) {
                    if s.is_connected_or_connecting() {
                        s.disconnect();
                    } else {
                        s.connect(ctx, &mut self.settings, &self.devices);
                    }
                }
                false
            }
            TabAction::Rename(sid) => {
                if let Some(s) = self.ws.session(sid) {
                    self.modals.rename_session_id = Some(sid);
                    self.modals.rename_buffer = s.custom_title.clone();
                }
                false
            }
            TabAction::PortSettings(sid) => {
                self.ws.focus_session(sid);
                self.modals.show_port_settings = true;
                false
            }
            TabAction::Clear(sid) => {
                if let Some(s) = self.ws.session_mut(sid) {
                    s.clear_view();
                }
                false
            }
        }
    }

    fn render_pane_viewport(&mut self, child_ui: &mut Ui, pane_idx: usize, sid: u64, view_rect: Rect, p: &Palette) {
        let is_focused_pane = self.ws.active_pane == pane_idx;
        child_ui.painter().rect_filled(view_rect, 0.0, p.canvas);

        let mut v_ui = child_ui.new_child(
            egui::UiBuilder::new()
                .max_rect(view_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        v_ui.set_clip_rect(view_rect);

        let font = self.font();
        let (format, dark) = (self.settings.time_format, self.settings.dark);
        let mut pasted_text: Option<String> = None;
        let mut clicked_pane = false;

        if let Some(sess) = self.ws.session_mut(sid) {
            let id = if sess.hex_mode { hex_id(sid) } else { terminal_id(sid) };
            let output = if sess.hex_mode {
                let session_ref = &sess.session;
                let search_ref = &sess.search;
                sess.hexview
                    .show(&mut v_ui, id, font, session_ref.rows.len(), |i| hex_row(session_ref, search_ref, i, format, dark))
            } else {
                let session_ref = &sess.session;
                let search_ref = &sess.search;
                sess.terminal
                    .show(&mut v_ui, id, font, session_ref.lines.len(), |i| terminal_row(session_ref, search_ref, i, format, dark))
            };
            let response = output.response;
            self.settings.font_size = (self.settings.font_size + output.zoom).clamp(8.0, 40.0);

            if response.clicked() || response.drag_started() {
                clicked_pane = true;
                response.request_focus();
            } else if is_focused_pane && std::mem::take(&mut sess.focus_terminal) {
                response.request_focus();
            }

            if response.has_focus() {
                v_ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        id,
                        egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                    )
                });
                if !sess.hex_mode {
                    theme::paint_focus_frame(v_ui.painter(), response.rect, p);
                }
            }
            if response.secondary_clicked() {
                clicked_pane = true;
                pasted_text = self.clipboard();
                response.request_focus();
            }
        }

        if clicked_pane {
            self.ws.active_pane = pane_idx;
        }
        if let Some(text) = pasted_text {
            self.transmit_text_to(sid, &text);
            if let Some(s) = self.ws.session_mut(sid) {
                s.view_mut().to_end();
            }
        }
    }

    fn session_search_bar(&mut self, ui: &mut Ui, sid: u64) {
        let lang = self.settings.language;
        let mut step: Option<bool> = None;
        let mut goto = false;

        if let Some(s) = self.ws.session_mut(sid) {
            ui.label(tr(lang, "Suche", "Find"));
            let field = ui.add(egui::TextEdit::singleline(&mut s.search.query).desired_width(180.0));
            if std::mem::take(&mut s.focus_search) {
                field.request_focus();
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = Some(!ui.input(|i| i.modifiers.shift));
                field.request_focus();
            }
            if ui.checkbox(&mut s.search.as_hex, "HEX").changed() && s.search.as_hex {
                s.hex_mode = true;
            }
            if ui.small_button("▲").on_hover_text("Shift+F3").clicked() {
                step = Some(false);
            }
            if ui.small_button("▼").on_hover_text("F3").clicked() {
                step = Some(true);
            }
            if !s.search.query.is_empty() {
                let n = s.search.matches.len();
                ui.label(match s.search.current {
                    Some(c) => format!("{}/{n}", c + 1),
                    None => format!("{n}"),
                });
            }
            ui.separator();
            ui.label(tr(lang, "Zeit", "Time"));
            let time = ui.add(
                egui::TextEdit::singleline(&mut s.search.goto)
                    .hint_text("21:00")
                    .desired_width(95.0),
            );
            if time.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                goto = true;
                time.request_focus();
            }
            goto |= ui.small_button(tr(lang, "Gehe", "Go")).clicked();
            if ui.small_button("✖").on_hover_text("Esc").clicked() {
                s.search.open = false;
                s.focus_terminal = true;
            }
            if !s.search.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &s.search.error);
            }
        }
        if let Some(forward) = step {
            self.jump_to_match(sid, forward);
        }
        if goto {
            self.goto_time(sid);
        }
    }

    fn send_panel(&mut self, ui: &mut Ui, p: &Palette) {
        let lang = self.settings.language;
        let Some(active_id) = self.ws.active_session_id() else { return };
        let mut send_now = false;
        let mut send_file = false;
        let mut add_as_macro = false;
        let editor = Id::unique("send-editor");

        if ui.memory(|m| m.focused()) == Some(editor)
            && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter))
        {
            send_now = true;
        }

        let font = self.font();
        let history = self.settings.send_history.clone();

        let (bytes, hist_entry, macro_step_snapshot) = {
            let Some(sess) = self.ws.session_mut(active_id) else { return };

            ui.horizontal_wrapped(|ui| {
                theme::pill(
                    ui,
                    &format!("{}: {}", tr(lang, "Ziel", "Target"), sess.display_title()),
                    p.accent_soft,
                    p.accent_text,
                );
                ui.separator();
                ui.selectable_value(&mut sess.send.as_hex, false, "Text");
                ui.selectable_value(&mut sess.send.as_hex, true, "HEX");
                if !sess.send.as_hex {
                    ui.label(tr(lang, "Ende", "End"));
                    let mut append = sess.send.append.unwrap_or(LineEnding::None);
                    egui::ComboBox::from_id_salt("send_append")
                        .selected_text(append.label())
                        .width(64.0)
                        .show_ui(ui, |ui| {
                            for &item in &LineEnding::ALL {
                                ui.selectable_value(&mut append, item, item.label());
                            }
                        });
                    sess.send.append = Some(append);
                }
                send_now |= theme::accent_button(ui, p, tr(lang, "📤 Senden", "📤 Send"))
                    .on_hover_text("Ctrl+Enter")
                    .clicked();
                send_file = ui
                    .button(tr(lang, "Datei senden…", "Send file…"))
                    .clicked();
                if ui.button(tr(lang, "HEX laden…", "Load HEX…")).clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    match std::fs::read(&path) {
                        Ok(b) if b.len() <= 16 * 1024 => {
                            sess.send.hex = b.chunks(16).map(hex::format).collect::<Vec<_>>().join("\n");
                            sess.send.as_hex = true;
                        }
                        Ok(_) => sess.send.status = tr(lang, "Zu groß zum Bearbeiten (max. 16 KB)", "Too large to edit (16 KB max)").into(),
                        Err(e) => sess.send.status = e.to_string(),
                    }
                }
                ui.menu_button(tr(lang, "Verlauf", "History"), |ui| {
                    if history.is_empty() {
                        ui.label(tr(lang, "Leer", "Empty"));
                    }
                    for (as_hex, entry) in &history {
                        let short: String = entry.chars().take(60).collect::<String>().replace('\n', " ⏎ ");
                        if ui.button(format!("{}  {short}", if *as_hex { "HEX " } else { "TXT " })).clicked() {
                            sess.send.as_hex = *as_hex;
                            if *as_hex {
                                sess.send.hex = entry.clone();
                            } else {
                                sess.send.text = entry.clone();
                            }
                            ui.close();
                        }
                    }
                });
                if ui
                    .button(tr(lang, "+ Als Makro", "+ To Macro"))
                    .on_hover_text(tr(lang, "Aktuellen Inhalt als neues Makro speichern", "Save current payload as a new macro"))
                    .clicked()
                {
                    add_as_macro = true;
                }
            });

            let bytes: Result<Vec<u8>, String> = if sess.send.as_hex {
                hex::parse(&sess.send.hex)
            } else {
                let ending = sess.send.append.unwrap_or(LineEnding::None).bytes();
                let mut b = sess.cfg.encoding.encode(&sess.send.text.replace('\n', "\r\n"));
                b.extend_from_slice(ending);
                Ok(b)
            };

            match &bytes {
                Ok(b) => {
                    let shown = &b[..b.len().min(24)];
                    let more = if b.len() > 24 { " …" } else { "" };
                    ui.label(
                        RichText::new(format!(
                            "{} Bytes: {}{more}  |{}|   {}",
                            b.len(),
                            hex::format(shown),
                            hex::ascii(shown),
                            sess.send.status
                        ))
                        .small()
                        .monospace()
                        .color(p.text_muted),
                    );
                }
                Err(e) => {
                    ui.colored_label(p.danger, e);
                }
            }

            let (text, hint) = if sess.send.as_hex {
                (&mut sess.send.hex, "50 49 4E 47 0D 0A")
            } else {
                (&mut sess.send.text, tr(lang, "Text zum Senden (Ctrl+Enter)", "Text to send (Ctrl+Enter)"))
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

            let entry = (
                sess.send.as_hex,
                if sess.send.as_hex { sess.send.hex.clone() } else { sess.send.text.clone() },
            );
            let step = MacroStep {
                delay_ms: 0,
                as_hex: sess.send.as_hex,
                data: entry.1.clone(),
                append: sess.send.append.unwrap_or(LineEnding::None),
            };
            (bytes, entry, step)
        };

        if add_as_macro && !macro_step_snapshot.data.is_empty() {
            let name = format!("{} {}", tr(lang, "Befehl", "Command"), self.settings.macros.len() + 1);
            self.settings.macros.push(MacroDef {
                name,
                steps: vec![macro_step_snapshot],
                ..Default::default()
            });
            self.modals.selected_macro_idx = self.settings.macros.len() - 1;
            self.modals.show_macros = true;
        }

        if send_now
            && let Ok(b) = bytes
            && !b.is_empty()
        {
            if !hist_entry.1.is_empty() {
                self.settings.send_history.retain(|e| *e != hist_entry);
                self.settings.send_history.insert(0, hist_entry);
                self.settings.send_history.truncate(20);
            }
            if let Some(s) = self.ws.session_mut(active_id) {
                s.send.status.clear();
            }
            self.transmit_to(active_id, b);
        }

        if send_file
            && let Some(path) = rfd::FileDialog::new().pick_file()
        {
            match std::fs::read(&path) {
                Ok(b) => {
                    if let Some(s) = self.ws.session_mut(active_id) {
                        s.send.status = format!("{}: {} Bytes", path.display(), b.len());
                    }
                    self.transmit_to(active_id, b);
                }
                Err(e) => {
                    if let Some(s) = self.ws.session_mut(active_id) {
                        s.send.status = e.to_string();
                    }
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let lang = self.settings.language;
        let now = Instant::now();
        let Some(active_id) = self.ws.active_session_id() else { return };

        let mut follow_again = false;
        let mut cancel_send = false;
        let mut stop_macro = false;
        let mut clear_session_notice = false;

        ui.horizontal(|ui| {
            if let Some(s) = self.ws.session(active_id) {
                let col = state_color(&s.link_state, p);
                let (dr, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                theme::paint_status_dot(ui.painter(), dr.center(), 3.5, col, s.link_state == State::Connected);
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {}",
                        s.display_title(),
                        s.cfg.summary(),
                        state_label(&s.link_state, lang)
                    ))
                    .size(11.5)
                    .color(p.text_primary),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "RX {}   TX {}",
                        format_bytes_short(s.session.rx_bytes),
                        format_bytes_short(s.session.tx_bytes)
                    ))
                    .size(11.5)
                    .monospace()
                    .color(p.text_secondary),
                );
                let pct = (s.activity.level_at(now) * 100.0).round() as u32;
                ui.separator();
                ui.label(
                    RichText::new(format!("RX {}%", pct))
                        .size(11.0)
                        .monospace()
                        .color(if pct > 0 { p.activity_color(pct as f32 / 100.0) } else { p.text_muted }),
                );
                if let Some(t) = s.session.last_rx {
                    let ago = duration_text(Local::now() - t);
                    ui.label(
                        RichText::new(format!("({ago})"))
                            .size(11.0)
                            .color(p.text_muted),
                    );
                }
                if s.pending > 0 {
                    ui.separator();
                    ui.label(format!("{}: {} B", tr(lang, "Sende", "Sending"), s.pending));
                    if ui.small_button(tr(lang, "Abbruch", "Cancel")).clicked() {
                        cancel_send = true;
                    }
                }
                if let Some(runner) = &s.macro_runner {
                    ui.separator();
                    ui.colored_label(p.accent_text, format!("▶ {} ({})", runner.macro_def.name, runner.progress_label()));
                    if ui.small_button("■").clicked() {
                        stop_macro = true;
                    }
                }
                if let Some(log) = &s.log {
                    ui.separator();
                    ui.colored_label(p.accent_text, "● LOG").on_hover_text(log.path.display().to_string());
                }
                if !s.view().follow {
                    ui.separator();
                    if ui.small_button(tr(lang, "⏬ Mitlaufen (Ctrl+End)", "⏬ Follow (Ctrl+End)")).clicked() {
                        follow_again = true;
                    }
                }
                if !s.notice.is_empty() {
                    ui.separator();
                    ui.colored_label(p.warning, &s.notice);
                    if ui.small_button("✖").clicked() {
                        clear_session_notice = true;
                    }
                }
            }

            if !self.notice.is_empty() {
                ui.separator();
                ui.colored_label(p.warning, &self.notice);
                if ui.small_button("✖").clicked() {
                    self.notice.clear();
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let conn = self.ws.connected_count();
                let total = self.ws.sessions.len();
                ui.label(
                    RichText::new(format!(
                        "{total} {} ({conn} {})",
                        tr(lang, "Sessions", "sessions"),
                        tr(lang, "aktiv", "active")
                    ))
                    .size(11.0)
                    .color(p.text_muted),
                );
                if let Some(s) = self.ws.session(active_id) {
                    ui.separator();
                    ui.label(RichText::new(s.cfg.encoding.label()).size(11.0).color(p.text_muted));
                }
            });
        });

        if let Some(s) = self.ws.session_mut(active_id) {
            if follow_again {
                s.view_mut().to_end();
            }
            if cancel_send
                && let Some(link) = &s.link
            {
                link.send(Command::CancelSend);
            }
            if stop_macro {
                s.stop_macro();
            }
            if clear_session_notice {
                s.notice.clear();
            }
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        let awake = self.settings.keep_awake && self.ws.any_connected();
        if awake != self.awake {
            #[cfg(windows)]
            {
                use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
                let flags = if awake { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
                // SAFETY: only changes the power request of this thread.
                unsafe { SetThreadExecutionState(flags) };
            }
            self.awake = awake;
        }
        let connected = self.ws.connected_count();
        let title = if connected > 1 {
            format!("TermOLine ({connected} active)")
        } else if let Some(s) = self.ws.active_session() {
            match &s.link {
                Some(_) if s.link_state == State::Connected => format!("{} — TermOLine", s.display_title()),
                Some(_) => format!("{} (waiting) — TermOLine", s.display_title()),
                None => "TermOLine".to_string(),
            }
        } else {
            "TermOLine".to_string()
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
    /// Also runs while the window is minimised, so logging, triggers, and macros never pause.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut fast_repaint = false;
        let triggers_enabled = self.settings.triggers_enabled;
        let rules = &self.settings.triggers;
        for s in &mut self.ws.sessions {
            if s.receive_and_tick(triggers_enabled, rules, &mut self.trigger_hits) {
                fast_repaint = true;
            }
        }
        self.housekeeping(ctx);
        // Smooth 100ms animation while RX bars decay or macros/triggers are scheduled; 500ms when idle.
        let delay = if fast_repaint { Duration::from_millis(100) } else { Duration::from_millis(500) };
        ctx.request_repaint_after(delay);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.render_ui(ui);
        let ctx = ui.ctx().clone();
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_settings();
        }
        #[cfg(debug_assertions)]
        crate::screenshot::tick(self, &ctx);
    }

    fn on_exit(&mut self) {
        self.ws.disconnect_all();
        self.save_settings();
    }
}

impl App {
    fn render_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.theme_applied_dark != Some(self.settings.dark) {
            theme::apply(&ctx, self.settings.dark);
            self.theme_applied_dark = Some(self.settings.dark);
        }
        let p = Palette::for_mode(self.settings.dark);

        // Close active session's search bar on Escape when not focused in terminal
        if let Some(active_id) = self.ws.active_session_id() {
            let tid = terminal_id(active_id);
            if ctx.input(|i| i.key_pressed(Key::Escape))
                && !ctx.memory(|m| m.has_focus(tid))
                && let Some(s) = self.ws.session_mut(active_id)
                && s.search.open
            {
                s.search.open = false;
                s.focus_terminal = true;
            }
        }

        self.keyboard(&ctx);

        // Update incremental search for every session with an open search bar
        let ids: Vec<u64> = self.ws.sessions.iter().map(|s| s.id).collect();
        for sid in ids {
            let changed = self.ws.session_mut(sid).is_some_and(|s| {
                s.search.update(&s.session, s.hex_mode, self.settings.time_format)
            });
            if changed {
                self.jump_to_match(sid, true);
            }
        }

        // 1. Top Menu Bar
        egui::Panel::top("menubar")
            .frame(theme::bar_frame(&p, 8, 3))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.menu_bar(ui, &p);
                theme::draw_bottom_border(ui, &p);
            });

        // 2. Main Toolbar
        egui::Panel::top("toolbar")
            .frame(theme::bar_frame(&p, 10, 6))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.toolbar(ui, &p);
                theme::draw_bottom_border(ui, &p);
            });

        // 3. Bottom Status Bar
        egui::Panel::bottom("status")
            .frame(theme::bar_frame(&p, 10, 4))
            .show_separator_line(false)
            .show(ui, |ui| {
                theme::draw_top_border(ui, &p);
                self.status_bar(ui, &p);
            });

        // 4. Optional Bottom Send Composer Panel
        if self.send_open {
            egui::Panel::bottom("send")
                .resizable(true)
                .default_size(165.0)
                .min_size(110.0)
                .frame(theme::bar_frame(&p, 10, 8))
                .show(ui, |ui| {
                    theme::draw_top_border(ui, &p);
                    self.send_panel(ui, &p);
                });
        }

        // 5. Left Collapsible Sessions Sidebar (with Live RX Activity Bars)
        if self.settings.sidebar_open {
            egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(252.0)
                .min_size(195.0)
                .max_size(390.0)
                .frame(
                    egui::Frame::new()
                        .fill(p.surface)
                        .inner_margin(Margin::symmetric(8, 8)),
                )
                .show(ui, |ui| {
                    self.sidebar(ui, &p);
                });
        }

        // 6. Central Multi-Pane Split + Tabbed Workspace
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.canvas))
            .show(ui, |ui| {
                self.workspace_area(ui, &p);
            });

        // 7. Modals
        modals::port_settings_window(
            &ctx,
            &mut self.modals.show_port_settings,
            &mut self.ws,
            &mut self.settings,
            &self.devices,
            &p,
        );

        let (active_lbl, active_port, active_conn, active_mac) = self
            .ws
            .active_session()
            .map(|s| {
                (
                    s.display_title(),
                    s.port.clone(),
                    s.is_connected_or_connecting(),
                    s.macro_runner
                        .as_ref()
                        .map(|r| (r.macro_def.name.clone(), r.progress_label())),
                )
            })
            .unwrap_or_else(|| ("—".into(), String::new(), false, None));
        let active_info = ActiveSessionInfo {
            label: &active_lbl,
            port: &active_port,
            connected: active_conn,
            running_macro: active_mac.as_ref().map(|(n, prog)| (n.as_str(), prog.clone())),
        };
        if let Some(m_act) = modals::macro_window(
            &ctx,
            &mut self.modals,
            &mut self.settings,
            &self.recorder,
            &active_info,
            &p,
        ) {
            match m_act {
                MacroModalAction::StartRecording => self.start_recording(),
                MacroModalAction::StopRecordingAndSave => self.stop_recording_and_save(),
                MacroModalAction::DiscardRecording => self.recorder = None,
                MacroModalAction::PlayOnActive(mac) => {
                    if let Some(s) = self.ws.active_session_mut() {
                        s.start_macro(mac);
                    }
                }
                MacroModalAction::StopActiveMacro => {
                    if let Some(s) = self.ws.active_session_mut() {
                        s.stop_macro();
                    }
                }
            }
        }

        let avail_ports = self.available_port_names();
        if let Some(t_act) = modals::trigger_window(
            &ctx,
            &mut self.modals,
            &mut self.settings,
            &mut self.trigger_hits,
            &avail_ports,
            &active_info,
            &p,
        ) {
            match t_act {
                TriggerModalAction::TestRule(rule) => {
                    if let Some(active_id) = self.ws.active_session_id()
                        && let Some(encoding) = self.ws.session(active_id).map(|s| s.cfg.encoding)
                    {
                        match rule.response_bytes(encoding) {
                            Ok(bytes) if !bytes.is_empty() => {
                                if self.ws.session_mut(active_id).is_some_and(|s| s.transmit(bytes)) {
                                    *self.trigger_hits.entry(rule.id.clone()).or_insert(0) += 1;
                                    if let Some(s) = self.ws.session_mut(active_id) {
                                        s.session.event(
                                            Local::now(),
                                            format!("Trigger '{}' (Test) → {}", rule.name, rule.response_summary()),
                                        );
                                    }
                                }
                            }
                            Ok(_) => {}
                            Err(e) => self.notice = format!("Trigger: {e}"),
                        }
                    }
                }
            }
        }

        modals::settings_window(
            &ctx,
            &mut self.modals.show_settings,
            &mut self.settings,
            &self.fonts,
            &p,
            &mut self.notice,
        );

        let active_dev = self.devices.iter().find(|d| d.port == active_port);
        modals::info_window(&ctx, &mut self.modals.show_info, &active_port, active_dev, self.settings.language);
        modals::help_window(&ctx, &mut self.modals.show_help, self.settings.language, &p);
        modals::rename_window(&ctx, &mut self.modals, &mut self.ws, self.settings.language, &p);
        if let Some(confirmed_sid) = modals::confirm_close_window(&ctx, &mut self.modals, &self.ws, self.settings.language, &p) {
            self.force_close_session(confirmed_sid);
        }
    }
}

/// Lets the debug screenshot drive the window.
#[cfg(debug_assertions)]
impl App {
    pub fn show_for_screenshot(&mut self, what: &str) {
        if what.contains("split") {
            let port = self.default_next_port();
            let cfg = Self::port_cfg_for(&self.settings, &self.devices, &port);
            self.ws.set_layout(SplitLayout::Columns2, &port, &cfg);
        }
        if let Some(s) = self.ws.active_session_mut() {
            s.hex_mode = what.contains("hex");
            if what.contains("send") {
                self.send_open = true;
                s.send.as_hex = true;
                s.send.hex = "50 49 4E 47 0D 0A".into();
            }
        }
        self.modals.show_info = what.contains("info");
        self.modals.show_macros = what.contains("macro");
        self.modals.show_triggers = what.contains("trigger");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let settings = Settings::default();
        let cfg = PortSettings::default();
        let mut ws = Workspace::new("COM3".into(), cfg.clone());
        let s2 = ws.add_session(0, "COM7".into(), cfg.clone());
        ws.split_session_right(s2, "COM9", &cfg);
        ws.sessions[0].activity.record_at(Instant::now(), 128);
        ws.sessions[0].session.push(Local::now(), Kind::Rx, b"PING\r\n", true);
        ws.sessions[0].search.open = true;

        App {
            theme_applied_dark: None,
            settings,
            saved: String::new(),
            devices: vec![
                Device { port: "COM3".into(), friendly_name: "USB-SERIAL CH340 (COM3)".into(), ..Device::default() },
                Device { port: "COM7".into(), friendly_name: "ESP32-S3 JTAG (COM7)".into(), ..Device::default() },
            ],
            ws,
            send_open: true,
            fonts: vec![BUILT_IN_FONT.into()],
            modals: ModalState {
                show_port_settings: true,
                show_macros: true,
                show_triggers: true,
                show_info: true,
                show_settings: true,
                show_help: true,
                confirm_close_session: Some(1),
                ..ModalState::default()
            },
            notice: String::new(),
            recorder: Some(MacroRecorder::start(1)),
            trigger_hits: HashMap::new(),
            awake: false,
            title: String::new(),
            ports_section_open: true,
            macros_section_open: true,
        }
    }

    #[test]
    fn headless_ui_renders_all_layouts_themes_and_modals() {
        let ctx = egui::Context::default();
        let cfg = PortSettings::default();
        let mut app = test_app();

        for (dark, lang, layout) in [
            (true, Language::De, SplitLayout::Columns2),
            (false, Language::En, SplitLayout::Grid2x2),
            (true, Language::De, SplitLayout::Columns3),
            (false, Language::De, SplitLayout::Single),
        ] {
            app.settings.dark = dark;
            app.settings.language = lang;
            app.ws.set_layout(layout, "COM9", &cfg);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.render_ui(ui));
            out.textures_delta.clear();
            assert!(!out.shapes.is_empty(), "expected painted UI shapes for {layout:?}");
        }
    }

    #[test]
    fn closing_disconnected_tab_removes_immediately_without_prompt() {
        let mut app = test_app();
        app.modals.confirm_close_session = None;
        assert_eq!(app.ws.sessions.len(), 2);

        let second_id = app.ws.sessions[1].id;
        app.request_close_session(second_id);
        assert!(app.modals.confirm_close_session.is_none());
        assert_eq!(app.ws.sessions.len(), 1);
    }
}
