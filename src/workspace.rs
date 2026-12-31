//! Multi-session and multi-pane (side-by-side + tabbed) workspace model.

use crate::activity::RxActivity;
use crate::autolog::AutoLog;
use crate::devices::Device;
use crate::link::{Command, Link, Message, State};
use crate::macros::{MacroDef, MacroRunner, MacroTick};
use crate::search::Search;
use crate::session::{Kind, Session};
use crate::settings::{LineEnding, PortSettings, Settings};
use crate::triggers::{ScheduledSend, TriggerRule, evaluate_hex_triggers, evaluate_text_triggers};
use crate::view::ScrollView;
use chrono::{DateTime, Local};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Default)]
pub struct SendPanelState {
    pub as_hex: bool,
    pub text: String,
    pub hex: String,
    pub append: Option<LineEnding>,
    pub status: String,
}

impl SendPanelState {
    pub fn new() -> Self {
        Self {
            append: Some(LineEnding::CrLf),
            ..Self::default()
        }
    }
}

/// One independent serial terminal session (tab).
pub struct TerminalSession {
    pub id: u64,
    /// Optional user-defined tab alias; if empty, displays the port name.
    pub custom_title: String,
    pub port: String,
    pub cfg: PortSettings,
    pub link: Option<Link>,
    pub link_state: State,
    pub session: Session,
    pub log: Option<AutoLog>,
    pub terminal: ScrollView,
    pub hexview: ScrollView,
    pub hex_mode: bool,
    pub search: Search,
    pub send: SendPanelState,
    pub pending: usize,
    pub notice: String,
    pub connected_once: bool,
    pub lost_at: Option<DateTime<Local>>,
    pub focus_terminal: bool,
    pub focus_search: bool,
    pub activity: RxActivity,
    pub macro_runner: Option<MacroRunner>,
    pub scheduled_sends: Vec<ScheduledSend>,
    pub trigger_last_fired: HashMap<String, Instant>,
    /// Index of the next completed line to scan for text triggers.
    trigger_next_line: usize,
    /// Rule IDs that already fired on the currently open (unterminated) line.
    trigger_open_line_fired: HashSet<String>,
    /// Rolling RX byte tail for split-packet HEX trigger matching.
    trigger_rx_tail: Vec<u8>,
}

impl TerminalSession {
    pub fn new(id: u64, port: String, cfg: PortSettings) -> Self {
        let encoding = cfg.encoding;
        Self {
            id,
            custom_title: String::new(),
            port,
            cfg,
            link: None,
            link_state: State::Stopped(None),
            session: Session::new(encoding),
            log: None,
            terminal: ScrollView::default(),
            hexview: ScrollView::default(),
            hex_mode: false,
            search: Search::default(),
            send: SendPanelState::new(),
            pending: 0,
            notice: String::new(),
            connected_once: false,
            lost_at: None,
            focus_terminal: true,
            focus_search: false,
            activity: RxActivity::default(),
            macro_runner: None,
            scheduled_sends: Vec::new(),
            trigger_last_fired: HashMap::new(),
            trigger_next_line: 0,
            trigger_open_line_fired: HashSet::new(),
            trigger_rx_tail: Vec::new(),
        }
    }

    pub fn display_title(&self) -> String {
        if !self.custom_title.trim().is_empty() {
            self.custom_title.trim().to_string()
        } else if !self.port.is_empty() {
            self.port.clone()
        } else {
            format!("Session {}", self.id)
        }
    }

    pub fn is_connected_or_connecting(&self) -> bool {
        self.link.is_some()
    }

    pub fn view_mut(&mut self) -> &mut ScrollView {
        if self.hex_mode {
            &mut self.hexview
        } else {
            &mut self.terminal
        }
    }

    pub fn view(&self) -> &ScrollView {
        if self.hex_mode {
            &self.hexview
        } else {
            &self.terminal
        }
    }

    pub fn select_port(&mut self, port: String, settings: &Settings, devices: &[Device]) {
        self.port = port;
        self.cfg = settings.ports.get(&self.port).cloned().unwrap_or_else(|| {
            let mut cfg = PortSettings::default();
            if devices
                .iter()
                .find(|d| d.port == self.port)
                .is_some_and(|d| d.is_bluetooth() && !d.bluetooth_incoming)
            {
                cfg.silence_timeout_s = 15;
            }
            cfg
        });
        self.session.set_encoding(self.cfg.encoding);
    }

    pub fn connect(&mut self, ctx: &egui::Context, settings: &mut Settings, devices: &[Device]) {
        if self.port.is_empty() {
            return;
        }
        self.disconnect();
        let name = devices
            .iter()
            .find(|d| d.port == self.port)
            .map(Device::label)
            .unwrap_or_else(|| self.port.clone());
        settings.remember(&self.port, &name);
        settings.ports.insert(self.port.clone(), self.cfg.clone());
        self.connected_once = false;
        self.lost_at = None;
        self.notice.clear();
        if settings.auto_log {
            match AutoLog::create(&self.port, self.session.lines.len()) {
                Ok(log) => self.log = Some(log),
                Err(e) => self.notice = format!("Auto-Log nicht möglich: {e}"),
            }
        }
        let ctx_clone = ctx.clone();
        self.link_state = State::Connecting;
        self.link = Some(Link::open(
            self.port.clone(),
            self.cfg.clone(),
            move || ctx_clone.request_repaint(),
        ));
        self.terminal.to_end();
        self.hexview.to_end();
        self.focus_terminal = true;
    }

    pub fn disconnect(&mut self) {
        if self.link.is_none() {
            return;
        }
        self.drain_only();
        self.link = None;
        self.link_state = State::Stopped(None);
        self.pending = 0;
        self.macro_runner = None;
        self.scheduled_sends.clear();
        self.session
            .event(Local::now(), format!("Disconnected from {}", self.port));
        self.close_log();
    }

    pub fn close_log(&mut self) {
        if let Some(mut log) = self.log.take()
            && let Err(e) = log.finish(&self.session)
        {
            self.notice = format!("Auto-Log Fehler: {e}");
        }
    }

    pub fn clear_view(&mut self) {
        if let Some(log) = self.log.as_mut() {
            let _ = log.finish(&self.session);
        }
        self.session.clear();
        if self.log.is_some() {
            self.log = AutoLog::create(&self.port, 0).ok();
        }
        self.terminal.clear();
        self.hexview.clear();
        self.trigger_next_line = 0;
        self.trigger_open_line_fired.clear();
        self.trigger_rx_tail.clear();
        self.activity.reset();
    }

    pub fn transmit(&mut self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return false;
        }
        match &self.link {
            Some(link) => {
                link.send(Command::Send(bytes));
                true
            }
            None => {
                self.notice = "Nicht verbunden – nichts gesendet".into();
                false
            }
        }
    }

    pub fn encode_text(&self, text: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (i, part) in text.replace("\r\n", "\n").replace('\r', "\n").split('\n').enumerate() {
            if i > 0 {
                bytes.extend_from_slice(self.cfg.enter.bytes());
            }
            bytes.extend(self.cfg.encoding.encode(part));
        }
        bytes
    }

    pub fn start_macro(&mut self, macro_def: MacroDef) {
        let now = Instant::now();
        if let Some(runner) = MacroRunner::start(macro_def, now) {
            self.session.event(
                Local::now(),
                format!("Macro '{}' started", runner.macro_def.name),
            );
            self.macro_runner = Some(runner);
        }
    }

    pub fn stop_macro(&mut self) {
        if let Some(runner) = self.macro_runner.take() {
            self.session.event(
                Local::now(),
                format!("Macro '{}' stopped", runner.macro_def.name),
            );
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
                        format!(
                            "Reconnected to {} after {}",
                            self.port,
                            duration_text(time - lost)
                        )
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
                        format!(
                            "Connection lost ({why}), {} - trying to reconnect",
                            self.last_data_text()
                        )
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

    /// Drains pending messages without firing triggers (used right before disconnect).
    fn drain_only(&mut self) {
        let mut dummy_hits = HashMap::new();
        self.receive_and_tick(false, &[], &mut dummy_hits);
    }

    /// Processes incoming Link messages, evaluates triggers, and ticks scheduled sends & macros.
    /// Returns true if high-frequency repainting is needed (macro/delayed trigger/active RX decay).
    pub fn receive_and_tick(
        &mut self,
        triggers_enabled: bool,
        rules: &[TriggerRule],
        trigger_hits: &mut HashMap<String, u64>,
    ) -> bool {
        let now = Instant::now();
        let mut got_rx = false;

        for _ in 0..5000 {
            let Some(message) = self.link.as_ref().and_then(|l| l.messages.try_recv().ok()) else {
                break;
            };
            match message {
                Message::State(time, state) => self.on_state(time, state),
                Message::Rx(time, bytes) => {
                    if let Some(Err(e)) = self.log.as_mut().map(|l| l.raw(&bytes)) {
                        self.notice = format!("Auto-Log Fehler: {e}");
                        self.log = None;
                    }
                    self.activity.record_at(now, bytes.len());
                    self.session.push(time, Kind::Rx, &bytes, true);
                    got_rx = true;

                    if triggers_enabled && !rules.is_empty() && self.link.is_some() {
                        let hex_fired = evaluate_hex_triggers(
                            rules,
                            &self.port,
                            &bytes,
                            &mut self.trigger_rx_tail,
                            self.cfg.encoding,
                            &mut self.trigger_last_fired,
                            now,
                        );
                        self.scheduled_sends.extend(hex_fired);
                    }
                }
                Message::Tx(time, bytes) => {
                    self.session.push(time, Kind::Tx, &bytes, self.cfg.local_echo);
                }
                Message::Info(time, text) => self.session.event(time, text),
                Message::Pending(n) => self.pending = n,
            }
        }

        // Evaluate text triggers on newly completed lines and the live open line.
        if got_rx && triggers_enabled && !rules.is_empty() && self.link.is_some() {
            let complete = self.session.complete_lines();
            while self.trigger_next_line < complete {
                let line = &self.session.lines[self.trigger_next_line];
                if line.kind == Kind::Rx {
                    let fired = evaluate_text_triggers(
                        rules,
                        &self.port,
                        &line.text,
                        self.cfg.encoding,
                        &mut self.trigger_last_fired,
                        now,
                    );
                    for s in fired {
                        if !self.trigger_open_line_fired.contains(&s.trigger_id) {
                            self.scheduled_sends.push(s);
                        }
                    }
                }
                self.trigger_next_line += 1;
                self.trigger_open_line_fired.clear();
            }
            // Also check an unterminated trailing RX line (e.g. "PING" without CR/LF).
            if self.trigger_next_line < self.session.lines.len() {
                let line = &self.session.lines[self.trigger_next_line];
                if line.kind == Kind::Rx {
                    let fired = evaluate_text_triggers(
                        rules,
                        &self.port,
                        &line.text,
                        self.cfg.encoding,
                        &mut self.trigger_last_fired,
                        now,
                    );
                    for s in fired {
                        if self.trigger_open_line_fired.insert(s.trigger_id.clone()) {
                            self.scheduled_sends.push(s);
                        }
                    }
                }
            }
        } else if !triggers_enabled {
            self.trigger_next_line = self.session.complete_lines();
        }

        // Dispatch due scheduled trigger responses.
        if !self.scheduled_sends.is_empty() {
            let mut remaining = Vec::new();
            let pending = std::mem::take(&mut self.scheduled_sends);
            for item in pending {
                if now >= item.send_at {
                    if let Some(link) = &self.link {
                        link.send(Command::Send(item.bytes));
                        *trigger_hits.entry(item.trigger_id).or_insert(0) += 1;
                        self.session.event(
                            Local::now(),
                            format!("Trigger '{}' fired", item.trigger_name),
                        );
                    }
                } else {
                    remaining.push(item);
                }
            }
            self.scheduled_sends = remaining;
        }

        // Tick running macro (if any).
        let mut finish_macro = false;
        if let Some(runner) = self.macro_runner.as_mut() {
            if runner.is_done() {
                finish_macro = true;
            } else {
                match runner.tick(now, self.cfg.encoding) {
                    MacroTick::Waiting => {}
                    MacroTick::Send(bytes) => {
                        if let Some(link) = &self.link {
                            if !bytes.is_empty() {
                                link.send(Command::Send(bytes));
                            }
                        } else {
                            self.notice = "Makro gestoppt: nicht verbunden".into();
                            finish_macro = true;
                        }
                        if runner.is_done() {
                            finish_macro = true;
                        }
                    }
                    MacroTick::Error(e) => {
                        self.notice = format!("Makro-Fehler: {e}");
                        finish_macro = true;
                    }
                    MacroTick::Finished => {
                        finish_macro = true;
                    }
                }
            }
        }
        if finish_macro
            && let Some(runner) = self.macro_runner.take()
        {
            self.session.event(
                Local::now(),
                format!("Macro '{}' finished", runner.macro_def.name),
            );
        }

        if let Some(Err(e)) = self.log.as_mut().map(|l| l.sync(&self.session)) {
            self.notice = format!("Auto-Log Fehler: {e}");
            self.log = None;
        }

        self.activity.is_animating_at(now)
            || self.macro_runner.is_some()
            || !self.scheduled_sends.is_empty()
    }
}

/// Arrangement of side-by-side / grid terminal panes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SplitLayout {
    #[default]
    Single,
    Columns2,
    Columns3,
    Grid2x2,
}

impl SplitLayout {
    pub fn pane_count(self) -> usize {
        match self {
            SplitLayout::Single => 1,
            SplitLayout::Columns2 => 2,
            SplitLayout::Columns3 => 3,
            SplitLayout::Grid2x2 => 4,
        }
    }
}

/// One pane in the split workspace, containing its own tab bar of session IDs.
#[derive(Clone, Debug)]
pub struct Pane {
    pub tabs: Vec<u64>,
    pub active_tab: usize,
}

impl Pane {
    pub fn active_session(&self) -> Option<u64> {
        self.tabs.get(self.active_tab).copied().or_else(|| self.tabs.first().copied())
    }

    pub fn clamp_active(&mut self) {
        if self.tabs.is_empty() {
            self.active_tab = 0;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
    }
}

/// Holds all open terminal sessions and arranges them into tabbed split panes.
pub struct Workspace {
    pub sessions: Vec<TerminalSession>,
    pub panes: Vec<Pane>,
    pub active_pane: usize,
    pub layout: SplitLayout,
    /// Relative horizontal weights for side-by-side columns (normalized on use).
    pub col_weights: Vec<f32>,
    /// Relative vertical weights for 2x2 grid rows.
    pub row_weights: [f32; 2],
    next_session_id: u64,
}

impl Workspace {
    pub fn new(initial_port: String, initial_cfg: PortSettings) -> Self {
        let first = TerminalSession::new(1, initial_port, initial_cfg);
        Self {
            sessions: vec![first],
            panes: vec![Pane { tabs: vec![1], active_tab: 0 }],
            active_pane: 0,
            layout: SplitLayout::Single,
            col_weights: vec![1.0],
            row_weights: [1.0, 1.0],
            next_session_id: 2,
        }
    }

    pub fn active_session_id(&self) -> Option<u64> {
        self.panes
            .get(self.active_pane)
            .and_then(Pane::active_session)
            .or_else(|| self.sessions.first().map(|s| s.id))
    }

    pub fn session(&self, id: u64) -> Option<&TerminalSession> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub fn session_mut(&mut self, id: u64) -> Option<&mut TerminalSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    pub fn active_session(&self) -> Option<&TerminalSession> {
        self.active_session_id().and_then(|id| self.session(id))
    }

    pub fn active_session_mut(&mut self) -> Option<&mut TerminalSession> {
        self.active_session_id().and_then(|id| self.session_mut(id))
    }

    /// Finds which pane index (0-based) currently owns `session_id`.
    pub fn pane_of(&self, session_id: u64) -> Option<usize> {
        self.panes.iter().position(|p| p.tabs.contains(&session_id))
    }

    /// Creates a new session and places it as the active tab of `pane_idx`.
    pub fn add_session(&mut self, pane_idx: usize, port: String, cfg: PortSettings) -> u64 {
        let id = self.next_session_id;
        self.next_session_id += 1;
        let session = TerminalSession::new(id, port, cfg);
        self.sessions.push(session);
        let idx = pane_idx.min(self.panes.len().saturating_sub(1));
        if let Some(pane) = self.panes.get_mut(idx) {
            pane.tabs.push(id);
            pane.active_tab = pane.tabs.len() - 1;
            self.active_pane = idx;
        }
        id
    }

    /// Focuses `session_id` in whichever pane holds it.
    pub fn focus_session(&mut self, session_id: u64) {
        if let Some(pane_idx) = self.pane_of(session_id) {
            if let Some(tab_idx) = self.panes[pane_idx].tabs.iter().position(|&id| id == session_id) {
                self.panes[pane_idx].active_tab = tab_idx;
            }
            self.active_pane = pane_idx;
            if let Some(s) = self.session_mut(session_id) {
                s.focus_terminal = true;
            }
        }
    }

    /// Switches to the target split layout, preserving all open sessions.
    pub fn set_layout(&mut self, layout: SplitLayout, default_port: &str, default_cfg: &PortSettings) {
        let target = layout.pane_count();
        self.layout = layout;

        // Expand panes if needed.
        while self.panes.len() < target {
            self.panes.push(Pane { tabs: Vec::new(), active_tab: 0 });
        }

        // Collapse excess panes by moving their tabs into the last kept pane.
        while self.panes.len() > target {
            let removed = self.panes.pop().unwrap();
            if let Some(last) = self.panes.last_mut() {
                last.tabs.extend(removed.tabs);
                last.clamp_active();
            }
        }

        // Populate any newly created empty panes: first pull spare tabs from panes with >1 tab,
        // otherwise create a fresh session so every pane is immediately usable!
        for i in 0..self.panes.len() {
            if self.panes[i].tabs.is_empty() {
                let donor = self.panes.iter().position(|p| p.tabs.len() > 1);
                if let Some(d_idx) = donor {
                    let moved = self.panes[d_idx].tabs.pop().unwrap();
                    self.panes[d_idx].clamp_active();
                    self.panes[i].tabs.push(moved);
                    self.panes[i].active_tab = 0;
                } else {
                    self.add_session(i, default_port.to_string(), default_cfg.clone());
                }
            }
        }

        if self.active_pane >= self.panes.len() {
            self.active_pane = self.panes.len().saturating_sub(1);
        }
        self.sync_weights();
    }

    /// Moves `session_id` into the pane to the right, automatically expanding the split layout if needed.
    pub fn split_session_right(&mut self, session_id: u64, default_port: &str, default_cfg: &PortSettings) {
        let Some(src_pane) = self.pane_of(session_id) else { return };
        let next_pane = src_pane + 1;
        if next_pane >= self.panes.len() {
            let next_layout = match self.layout {
                SplitLayout::Single => SplitLayout::Columns2,
                SplitLayout::Columns2 => SplitLayout::Columns3,
                SplitLayout::Columns3 => SplitLayout::Grid2x2,
                SplitLayout::Grid2x2 => SplitLayout::Grid2x2,
            };
            if next_layout == self.layout {
                return;
            }
            // If source pane only has 1 tab, create a new tab in the new pane instead of emptying source.
            if self.panes[src_pane].tabs.len() <= 1 {
                self.set_layout(next_layout, default_port, default_cfg);
                self.active_pane = self.panes.len() - 1;
                return;
            }
            self.layout = next_layout;
            self.panes.push(Pane { tabs: Vec::new(), active_tab: 0 });
            self.sync_weights();
        }
        self.move_tab_to_pane(session_id, next_pane.min(self.panes.len() - 1));
    }

    /// Moves a tab from its current pane into `target_pane`.
    pub fn move_tab_to_pane(&mut self, session_id: u64, target_pane: usize) {
        let Some(src_pane) = self.pane_of(session_id) else { return };
        if src_pane == target_pane || target_pane >= self.panes.len() {
            return;
        }
        self.panes[src_pane].tabs.retain(|&id| id != session_id);
        self.panes[src_pane].clamp_active();

        self.panes[target_pane].tabs.push(session_id);
        self.panes[target_pane].active_tab = self.panes[target_pane].tabs.len() - 1;
        self.active_pane = target_pane;

        // If source pane became empty and there are multiple panes, collapse it cleanly.
        if self.panes[src_pane].tabs.is_empty() && self.panes.len() > 1 {
            self.panes.remove(src_pane);
            self.layout = match self.panes.len() {
                1 => SplitLayout::Single,
                2 => SplitLayout::Columns2,
                3 => SplitLayout::Columns3,
                _ => SplitLayout::Grid2x2,
            };
            if self.active_pane >= self.panes.len() {
                self.active_pane = self.panes.len() - 1;
            } else if src_pane < self.active_pane {
                self.active_pane -= 1;
            }
            self.sync_weights();
        }
    }

    /// Closes a session cleanly. Keeps at least one open session in the workspace.
    pub fn close_session(&mut self, session_id: u64, fallback_port: &str, fallback_cfg: &PortSettings) {
        if let Some(pos) = self.sessions.iter().position(|s| s.id == session_id) {
            self.sessions[pos].disconnect();
            self.sessions.remove(pos);
        }
        if let Some(p_idx) = self.pane_of(session_id) {
            self.panes[p_idx].tabs.retain(|&id| id != session_id);
            self.panes[p_idx].clamp_active();
            if self.panes[p_idx].tabs.is_empty() {
                if self.panes.len() > 1 {
                    self.panes.remove(p_idx);
                    self.layout = match self.panes.len() {
                        1 => SplitLayout::Single,
                        2 => SplitLayout::Columns2,
                        3 => SplitLayout::Columns3,
                        _ => SplitLayout::Grid2x2,
                    };
                    if self.active_pane >= self.panes.len() {
                        self.active_pane = self.panes.len() - 1;
                    }
                    self.sync_weights();
                } else {
                    self.add_session(0, fallback_port.to_string(), fallback_cfg.clone());
                }
            }
        }
    }

    pub fn sync_weights(&mut self) {
        let cols = match self.layout {
            SplitLayout::Single => 1,
            SplitLayout::Columns2 | SplitLayout::Grid2x2 => 2,
            SplitLayout::Columns3 => 3,
        };
        if self.col_weights.len() != cols {
            self.col_weights = vec![1.0; cols];
        }
        if self.row_weights[0] <= 0.05 || self.row_weights[1] <= 0.05 {
            self.row_weights = [1.0, 1.0];
        }
    }

    pub fn any_connected(&self) -> bool {
        self.sessions.iter().any(|s| s.link.is_some())
    }

    pub fn connected_count(&self) -> usize {
        self.sessions.iter().filter(|s| s.link_state == State::Connected).count()
    }

    pub fn disconnect_all(&mut self) {
        for s in &mut self.sessions {
            s.disconnect();
        }
    }
}

pub fn duration_text(d: chrono::TimeDelta) -> String {
    let s = d.num_seconds().max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_collapse_preserves_all_sessions() {
        let cfg = PortSettings::default();
        let mut ws = Workspace::new("COM1".into(), cfg.clone());
        let s2 = ws.add_session(0, "COM2".into(), cfg.clone());
        assert_eq!(ws.sessions.len(), 2);
        assert_eq!(ws.panes.len(), 1);

        ws.split_session_right(s2, "COM1", &cfg);
        assert_eq!(ws.layout, SplitLayout::Columns2);
        assert_eq!(ws.panes.len(), 2);
        assert_eq!(ws.pane_of(1), Some(0));
        assert_eq!(ws.pane_of(s2), Some(1));

        // Collapsing back to Single keeps both tabs in pane 0.
        ws.set_layout(SplitLayout::Single, "COM1", &cfg);
        assert_eq!(ws.panes.len(), 1);
        assert_eq!(ws.panes[0].tabs.len(), 2);
        assert_eq!(ws.sessions.len(), 2);
    }

    #[test]
    fn closing_last_session_spawns_clean_replacement() {
        let cfg = PortSettings::default();
        let mut ws = Workspace::new("COM3".into(), cfg.clone());
        ws.close_session(1, "COM3", &cfg);
        assert_eq!(ws.sessions.len(), 1);
        assert_eq!(ws.panes.len(), 1);
        assert_eq!(ws.panes[0].tabs.len(), 1);
        assert_ne!(ws.sessions[0].id, 1);
    }
}
