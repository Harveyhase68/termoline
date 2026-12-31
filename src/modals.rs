//! Clean modal windows for Port Settings, Macro Manager, Trigger Manager,
//! Device Info, App Settings, and Shortcuts/About.

use crate::devices::Device;
use crate::encoding::Encoding;
use crate::hex;
use crate::i18n::{Language, tr};
use crate::link::Command;
use crate::macros::{MacroDef, MacroRecorder, MacroStep};
use crate::settings::{Flow, LineEnding, Parity, Settings, TimeFormat};
use crate::theme::{self, Palette};
use crate::triggers::{TriggerMatchMode, TriggerRule};
use crate::workspace::Workspace;
use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Ui};
use std::collections::HashMap;

pub const BAUD_RATES: [u32; 16] = [
    110, 300, 600, 1200, 2400, 4800, 9600, 14400, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 2_000_000,
];

#[derive(Default)]
pub struct ModalState {
    pub show_port_settings: bool,
    pub show_macros: bool,
    pub show_triggers: bool,
    pub show_info: bool,
    pub show_settings: bool,
    pub show_help: bool,
    pub selected_macro_idx: usize,
    pub selected_trigger_idx: usize,
    pub rename_session_id: Option<u64>,
    pub rename_buffer: String,
    pub confirm_close_session: Option<u64>,
}

fn choice<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, all: &[T], label: impl Fn(T) -> String) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*value))
        .width(120.0)
        .show_ui(ui, |ui| {
            for &item in all {
                ui.selectable_value(value, item, label(item));
            }
        });
}

/// Port & connection settings modal for the active session.
pub fn port_settings_window(
    ctx: &egui::Context,
    open: &mut bool,
    ws: &mut Workspace,
    settings: &mut Settings,
    devices: &[Device],
    p: &Palette,
) {
    if !*open {
        return;
    }
    let lang = settings.language;
    let Some(active_id) = ws.active_session_id() else { return };
    let title = {
        let port = ws.session(active_id).map(|s| s.display_title()).unwrap_or_default();
        format!("⚙ {} — {}", tr(lang, "Port-Einstellungen", "Port Settings"), port)
    };
    let mut keep_open = *open;
    let mut close_clicked = false;
    let mut reconnect = false;

    egui::Window::new(title)
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .default_width(430.0)
        .show(ctx, |ui| {
            let Some(sess) = ws.session_mut(active_id) else { return };
            let before = sess.cfg.clone();

            egui::Grid::new("port_settings_grid")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .striped(false)
                .show(ui, |ui| {
                    ui.label(tr(lang, "Tab-Name (optional)", "Tab alias (optional)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut sess.custom_title)
                            .hint_text(&sess.port)
                            .desired_width(210.0),
                    );
                    ui.end_row();

                    ui.label(tr(lang, "Baudrate", "Baud rate"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut sess.cfg.baud)
                                .range(50..=4_000_000)
                                .speed(0.0),
                        );
                        ui.menu_button("▾", |ui| {
                            for rate in BAUD_RATES {
                                if ui.button(rate.to_string()).clicked() {
                                    sess.cfg.baud = rate;
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.end_row();

                    ui.label(tr(lang, "Datenbits", "Data bits"));
                    choice(ui, "ps_data", &mut sess.cfg.data_bits, &[5, 6, 7, 8], |v| v.to_string());
                    ui.end_row();

                    ui.label(tr(lang, "Parität", "Parity"));
                    choice(
                        ui,
                        "ps_parity",
                        &mut sess.cfg.parity,
                        &[Parity::None, Parity::Odd, Parity::Even],
                        |v| format!("{v:?}"),
                    );
                    ui.end_row();

                    ui.label(tr(lang, "Stoppbits", "Stop bits"));
                    choice(ui, "ps_stop", &mut sess.cfg.stop_bits, &[1, 2], |v| v.to_string());
                    ui.end_row();

                    ui.label(tr(lang, "Flusskontrolle", "Flow control"));
                    choice(ui, "ps_flow", &mut sess.cfg.flow, &Flow::ALL, |v| v.label().into());
                    ui.end_row();

                    ui.label(tr(lang, "Steuerleitungen", "Control lines"));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut sess.cfg.dtr, "DTR");
                        ui.add_enabled(sess.cfg.flow != Flow::RtsCts, egui::Checkbox::new(&mut sess.cfg.rts, "RTS"));
                    });
                    ui.end_row();

                    ui.label(tr(lang, "Zeichensatz", "Encoding"));
                    choice(ui, "ps_enc", &mut sess.cfg.encoding, &Encoding::ALL, |v| v.label().into());
                    ui.end_row();

                    ui.label(tr(lang, "Enter sendet", "Enter sends"));
                    choice(ui, "ps_enter", &mut sess.cfg.enter, &LineEnding::ALL, |v| v.label().into());
                    ui.end_row();

                    ui.label(tr(lang, "Lokales Echo", "Local echo"));
                    ui.checkbox(&mut sess.cfg.local_echo, tr(lang, "Gesendete Zeichen anzeigen", "Show transmitted text"));
                    ui.end_row();

                    ui.label(tr(lang, "Auto-Reconnect", "Auto reconnect"));
                    ui.checkbox(&mut sess.cfg.auto_reconnect, tr(lang, "Bei Verlust automatisch verbinden", "Reconnect automatically on loss"));
                    ui.end_row();

                    ui.label(tr(lang, "Stille-Timeout", "Silence timeout"));
                    ui.add_enabled_ui(sess.cfg.auto_reconnect, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut sess.cfg.silence_timeout_s)
                                .range(0..=3600)
                                .suffix(" s"),
                        )
                        .on_hover_text(tr(
                            lang,
                            "0 = aus. Öffnet den Port neu, wenn so lange keine Daten ankommen (wichtig für Bluetooth SPP).",
                            "0 = off. Reopens the port if silent for this many seconds (needed for Bluetooth SPP).",
                        ));
                    });
                    ui.end_row();
                });

            if sess.cfg != before {
                let old = &before;
                let new = &sess.cfg;
                sess.session.set_encoding(new.encoding);
                if let Some(link) = &sess.link {
                    link.send(Command::Lines { dtr: new.dtr, rts: new.rts });
                }
                settings.ports.insert(sess.port.clone(), new.clone());
                let needs_reopen = (old.baud, old.data_bits, old.parity, old.stop_bits, old.flow)
                    != (new.baud, new.data_bits, new.parity, new.stop_bits, new.flow)
                    || (old.auto_reconnect, old.silence_timeout_s) != (new.auto_reconnect, new.silence_timeout_s);
                if needs_reopen && sess.link.is_some() && !ctx.input(|i| i.pointer.any_down()) {
                    reconnect = true;
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::accent_button(ui, p, tr(lang, "Fertig", "Done")).clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    if close_clicked {
        keep_open = false;
    }

    if reconnect && let Some(sess) = ws.session_mut(active_id) {
        sess.connect(ctx, settings, devices);
    }
    *open = keep_open;
}

/// Snapshot of the currently active session passed into modal windows.
pub struct ActiveSessionInfo<'a> {
    pub label: &'a str,
    pub port: &'a str,
    pub connected: bool,
    pub running_macro: Option<(&'a str, String)>,
}

/// Actions returned by the Macro Manager modal to the main App.
pub enum MacroModalAction {
    StartRecording,
    StopRecordingAndSave,
    DiscardRecording,
    PlayOnActive(MacroDef),
    StopActiveMacro,
}

/// Macro recording, editing, and playback manager modal.
pub fn macro_window(
    ctx: &egui::Context,
    modals: &mut ModalState,
    settings: &mut Settings,
    recorder: &Option<MacroRecorder>,
    active: &ActiveSessionInfo<'_>,
    p: &Palette,
) -> Option<MacroModalAction> {
    if !modals.show_macros {
        return None;
    }
    let lang = settings.language;
    let mut keep_open = modals.show_macros;
    let mut action = None;

    egui::Window::new(format!("🎬 {}", tr(lang, "Makro-Manager", "Macro Manager")))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(true)
        .default_size([740.0, 470.0])
        .min_size([560.0, 360.0])
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.subtle)
                .stroke(Stroke::new(1.0, p.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                tr(lang, "Aktive Session", "Active session"),
                                active.label
                            ))
                            .strong(),
                        );
                        ui.separator();
                        if let Some(rec) = recorder {
                            ui.colored_label(
                                p.danger,
                                RichText::new(format!(
                                    "● {} ({} {})",
                                    tr(lang, "Aufnahme läuft", "Recording"),
                                    rec.step_count(),
                                    tr(lang, "Schritte", "steps")
                                ))
                                .strong(),
                            );
                            if theme::accent_button(ui, p, tr(lang, "■ Stoppen & Speichern", "■ Stop & Save")).clicked() {
                                action = Some(MacroModalAction::StopRecordingAndSave);
                            }
                            if ui.button(tr(lang, "Verwerfen", "Discard")).clicked() {
                                action = Some(MacroModalAction::DiscardRecording);
                            }
                        } else {
                            if theme::danger_button(ui, p, tr(lang, "● Makro aufnehmen", "● Record macro")).clicked() {
                                action = Some(MacroModalAction::StartRecording);
                            }
                            ui.label(
                                RichText::new(tr(
                                    lang,
                                    "Tippe oder sende im Terminal – alle gesendeten Befehle & Pausen werden mitgeschnitten.",
                                    "Type or send in the terminal – all outgoing commands & timings are captured.",
                                ))
                                .small()
                                .color(p.text_muted),
                            );
                        }
                        if let Some((name, progress)) = &active.running_macro {
                            ui.separator();
                            ui.colored_label(p.accent_text, format!("▶ {name} ({progress})"));
                            if theme::danger_button(ui, p, tr(lang, "■ Stopp", "■ Stop")).clicked() {
                                action = Some(MacroModalAction::StopActiveMacro);
                            }
                        }
                    });
                });

            ui.add_space(8.0);

            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(tr(lang, "Gespeicherte Makros", "Saved macros"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr(lang, "+ Neu", "+ New")).clicked() {
                                let name = format!(
                                    "{} {}",
                                    tr(lang, "Makro", "Macro"),
                                    settings.macros.len() + 1
                                );
                                settings.macros.push(MacroDef { name, ..Default::default() });
                                modals.selected_macro_idx = settings.macros.len() - 1;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("macro_list_scroll")
                        .max_height(330.0)
                        .show(ui, |ui| {
                            if settings.macros.is_empty() {
                                ui.add_space(20.0);
                                ui.colored_label(
                                    p.text_muted,
                                    tr(
                                        lang,
                                        "Noch keine Makros vorhanden.\nKlicke '+ Neu' oder starte eine Aufnahme.",
                                        "No macros yet.\nClick '+ New' or start recording.",
                                    ),
                                );
                            }
                            let mut delete_idx = None;
                            for (i, mac) in settings.macros.iter().enumerate() {
                                let selected = modals.selected_macro_idx == i;
                                let count = mac.steps.len();
                                let repeat = mac.repeat_count;

                                egui::Frame::new()
                                    .fill(if selected { p.accent_soft } else { p.subtle })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if selected { p.accent } else { p.border_subtle },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if ui.selectable_label(selected, RichText::new(&mac.name).strong()).clicked() {
                                                modals.selected_macro_idx = i;
                                            }
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui
                                                    .small_button("🗑")
                                                    .on_hover_text(tr(lang, "Löschen", "Delete"))
                                                    .clicked()
                                                {
                                                    delete_idx = Some(i);
                                                }
                                                let play_btn = ui
                                                    .add_enabled(
                                                        active.connected && count > 0,
                                                        egui::Button::new("▶").small(),
                                                    )
                                                    .on_hover_text(tr(lang, "Auf aktiver Session abspielen", "Play on active session"));
                                                if play_btn.clicked() {
                                                    action = Some(MacroModalAction::PlayOnActive(mac.clone()));
                                                }
                                            });
                                        });
                                        let rep_txt = match repeat {
                                            0 => tr(lang, "Endlos", "Loop").to_string(),
                                            1 => "1×".to_string(),
                                            n => format!("{n}×"),
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{count} {} · {rep_txt}",
                                                tr(lang, "Schritte", "steps")
                                            ))
                                            .small()
                                            .color(p.text_muted),
                                        );
                                    });
                                ui.add_space(4.0);
                            }
                            if let Some(idx) = delete_idx {
                                settings.macros.remove(idx);
                                if modals.selected_macro_idx >= settings.macros.len() {
                                    modals.selected_macro_idx = settings.macros.len().saturating_sub(1);
                                }
                            }
                        });
                });

                // Right column: Selected macro editor
                cols[1].vertical(|ui| {
                    if let Some(mac) = settings.macros.get_mut(modals.selected_macro_idx) {
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "Name", "Name"));
                            ui.add(egui::TextEdit::singleline(&mut mac.name).desired_width(f32::INFINITY));
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "Wiederholungen", "Repeats"));
                            ui.add(
                                egui::DragValue::new(&mut mac.repeat_count)
                                    .range(0..=9999)
                                    .speed(0.1),
                            )
                            .on_hover_text(tr(lang, "0 = Endlosschleife bis Stopp", "0 = loop until stopped"));
                            if mac.repeat_count == 0 {
                                theme::pill(ui, tr(lang, "∞ Endlos", "∞ Loop"), p.accent_soft, p.accent_text);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let can_play = active.connected && !mac.steps.is_empty();
                                if ui
                                    .add_enabled(
                                        can_play,
                                        egui::Button::new(
                                            RichText::new(tr(lang, "▶ Abspielen", "▶ Play"))
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(p.accent),
                                    )
                                    .clicked()
                                {
                                    action = Some(MacroModalAction::PlayOnActive(mac.clone()));
                                }
                            });
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(tr(lang, "Schritte", "Steps"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(tr(lang, "+ Schritt", "+ Step")).clicked() {
                                    mac.steps.push(MacroStep::default());
                                }
                            });
                        });

                        egui::ScrollArea::vertical()
                            .id_salt("macro_steps_scroll")
                            .max_height(260.0)
                            .show(ui, |ui| {
                                let mut remove_step = None;
                                let mut move_up = None;
                                for (si, step) in mac.steps.iter_mut().enumerate() {
                                    egui::Frame::new()
                                        .fill(p.subtle)
                                        .stroke(Stroke::new(1.0, p.border_subtle))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(format!("#{}", si + 1)).small().color(p.text_muted));
                                                ui.label(tr(lang, "Pause", "Delay"));
                                                ui.add(
                                                    egui::DragValue::new(&mut step.delay_ms)
                                                        .range(0..=300_000)
                                                        .suffix(" ms")
                                                        .speed(5.0),
                                                );
                                                ui.selectable_value(&mut step.as_hex, false, "TXT");
                                                ui.selectable_value(&mut step.as_hex, true, "HEX");
                                                if !step.as_hex {
                                                    egui::ComboBox::from_id_salt(("m_end", si))
                                                        .selected_text(step.append.label())
                                                        .width(58.0)
                                                        .show_ui(ui, |ui| {
                                                            for &le in &LineEnding::ALL {
                                                                ui.selectable_value(&mut step.append, le, le.label());
                                                            }
                                                        });
                                                }
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.small_button("✖").clicked() {
                                                        remove_step = Some(si);
                                                    }
                                                    if si > 0 && ui.small_button("▲").clicked() {
                                                        move_up = Some(si);
                                                    }
                                                });
                                            });
                                            let hint = if step.as_hex { "50 49 4E 47 0D 0A" } else { "AT+STATUS" };
                                            ui.add(
                                                egui::TextEdit::singleline(&mut step.data)
                                                    .hint_text(hint)
                                                    .font(egui::TextStyle::Monospace)
                                                    .desired_width(f32::INFINITY),
                                            );
                                            if step.as_hex
                                                && let Err(e) = hex::parse(&step.data)
                                            {
                                                ui.colored_label(p.danger, RichText::new(e).small());
                                            }
                                        });
                                    ui.add_space(4.0);
                                }
                                if let Some(idx) = remove_step {
                                    mac.steps.remove(idx);
                                } else if let Some(idx) = move_up {
                                    mac.steps.swap(idx - 1, idx);
                                }
                            });
                    } else {
                        ui.add_space(24.0);
                        ui.colored_label(
                            p.text_muted,
                            tr(lang, "Wähle links ein Makro aus oder erstelle ein neues.", "Select or create a macro on the left."),
                        );
                    }
                });
            });
        });

    modals.show_macros = keep_open;
    action
}

/// Actions returned by the Trigger Manager modal.
pub enum TriggerModalAction {
    TestRule(TriggerRule),
}

/// Auto-Trigger management modal (e.g. receive "PING" -> reply "PONG").
pub fn trigger_window(
    ctx: &egui::Context,
    modals: &mut ModalState,
    settings: &mut Settings,
    trigger_hits: &mut HashMap<String, u64>,
    available_ports: &[String],
    active: &ActiveSessionInfo<'_>,
    p: &Palette,
) -> Option<TriggerModalAction> {
    if !modals.show_triggers {
        return None;
    }
    let lang = settings.language;
    let de = lang == Language::De;
    let mut keep_open = modals.show_triggers;
    let mut action = None;

    egui::Window::new(format!("⚡ {}", tr(lang, "Auto-Trigger", "Auto-Triggers")))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(true)
        .default_size([780.0, 500.0])
        .min_size([600.0, 380.0])
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.subtle)
                .stroke(Stroke::new(1.0, p.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut settings.triggers_enabled,
                            RichText::new(tr(lang, "⚡ Trigger global aktiv", "⚡ Triggers enabled globally")).strong(),
                        );
                        ui.separator();
                        if theme::accent_button(ui, p, tr(lang, "+ Neuer Trigger", "+ New Trigger")).clicked() {
                            let name = format!("Trigger {}", settings.triggers.len() + 1);
                            settings.triggers.push(TriggerRule { name, ..Default::default() });
                            modals.selected_trigger_idx = settings.triggers.len() - 1;
                        }
                        if ui.button(tr(lang, "+ PING → PONG Beispiel", "+ PING → PONG Example")).clicked() {
                            settings.triggers.push(TriggerRule::ping_pong_example(true));
                            modals.selected_trigger_idx = settings.triggers.len() - 1;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(tr(lang, "Zähler zurücksetzen", "Reset counters")).clicked() {
                                trigger_hits.clear();
                            }
                        });
                    });
                });

            ui.add_space(8.0);

            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    ui.strong(tr(lang, "Definierte Trigger", "Configured triggers"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("trigger_list_scroll")
                        .max_height(355.0)
                        .show(ui, |ui| {
                            if settings.triggers.is_empty() {
                                ui.add_space(20.0);
                                ui.colored_label(
                                    p.text_muted,
                                    tr(
                                        lang,
                                        "Keine Trigger definiert.\nKlicke '+ PING → PONG Beispiel' zum Starten.",
                                        "No triggers configured.\nClick '+ PING → PONG Example' to start.",
                                    ),
                                );
                            }
                            let mut delete_idx = None;
                            for i in 0..settings.triggers.len() {
                                let selected = modals.selected_trigger_idx == i;
                                let id = settings.triggers[i].id.clone();
                                let hits = trigger_hits.get(&id).copied().unwrap_or(0);
                                egui::Frame::new()
                                    .fill(if selected { p.accent_soft } else { p.subtle })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if selected { p.accent } else { p.border_subtle },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut settings.triggers[i].enabled, "");
                                            if ui
                                                .selectable_label(selected, RichText::new(&settings.triggers[i].name).strong())
                                                .clicked()
                                            {
                                                modals.selected_trigger_idx = i;
                                            }
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button("🗑").clicked() {
                                                    delete_idx = Some(i);
                                                }
                                                if hits > 0 {
                                                    theme::pill(ui, &format!("{hits}×"), p.accent_soft, p.accent_text);
                                                }
                                            });
                                        });
                                        let pat = if settings.triggers[i].pattern.is_empty() {
                                            "—".to_string()
                                        } else {
                                            settings.triggers[i].pattern.clone()
                                        };
                                        let rep = if settings.triggers[i].response.is_empty() {
                                            "—".to_string()
                                        } else {
                                            settings.triggers[i].response.clone()
                                        };
                                        let scope = if settings.triggers[i].port_filter.trim().is_empty() {
                                            tr(lang, "Alle Ports", "All ports").to_string()
                                        } else {
                                            settings.triggers[i].port_filter.clone()
                                        };
                                        ui.label(
                                            RichText::new(format!("\"{pat}\" → \"{rep}\"  ·  {scope}"))
                                                .small()
                                                .color(p.text_muted),
                                        );
                                    });
                                ui.add_space(4.0);
                            }
                            if let Some(idx) = delete_idx {
                                settings.triggers.remove(idx);
                                if modals.selected_trigger_idx >= settings.triggers.len() {
                                    modals.selected_trigger_idx = settings.triggers.len().saturating_sub(1);
                                }
                            }
                        });
                });

                cols[1].vertical(|ui| {
                    if let Some(rule) = settings.triggers.get_mut(modals.selected_trigger_idx) {
                        egui::Grid::new("trigger_edit_grid")
                            .num_columns(2)
                            .spacing([10.0, 7.0])
                            .show(ui, |ui| {
                                ui.label(tr(lang, "Aktiv", "Enabled"));
                                ui.checkbox(&mut rule.enabled, tr(lang, "Regel aktiv", "Rule active"));
                                ui.end_row();

                                ui.label(tr(lang, "Name", "Name"));
                                ui.add(egui::TextEdit::singleline(&mut rule.name).desired_width(f32::INFINITY));
                                ui.end_row();

                                ui.label(tr(lang, "Port-Filter", "Port filter"));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut rule.port_filter)
                                            .hint_text(tr(lang, "Leer = alle Ports", "Empty = all ports"))
                                            .desired_width(135.0),
                                    );
                                    ui.menu_button("▾", |ui| {
                                        if ui.button(tr(lang, "Alle Ports", "All ports")).clicked() {
                                            rule.port_filter.clear();
                                            ui.close();
                                        }
                                        if !available_ports.is_empty() {
                                            ui.separator();
                                            for port in available_ports {
                                                if ui.button(port).clicked() {
                                                    rule.port_filter = port.clone();
                                                    ui.close();
                                                }
                                            }
                                        }
                                    });
                                });
                                ui.end_row();

                                ui.label(tr(lang, "Erkennung", "Match mode"));
                                egui::ComboBox::from_id_salt("trg_mode")
                                    .selected_text(rule.match_mode.label(de))
                                    .width(150.0)
                                    .show_ui(ui, |ui| {
                                        for &m in &TriggerMatchMode::ALL {
                                            ui.selectable_value(&mut rule.match_mode, m, m.label(de));
                                        }
                                    });
                                ui.end_row();

                                ui.label(tr(lang, "Wenn empfangen", "When received"));
                                let pat_hint = if rule.match_mode == TriggerMatchMode::HexBytes {
                                    "50 49 4E 47"
                                } else {
                                    "PING"
                                };
                                ui.add(
                                    egui::TextEdit::singleline(&mut rule.pattern)
                                        .hint_text(pat_hint)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY),
                                );
                                ui.end_row();

                                if rule.match_mode != TriggerMatchMode::HexBytes {
                                    ui.label(tr(lang, "Groß/Klein", "Case"));
                                    ui.checkbox(&mut rule.case_sensitive, tr(lang, "Groß-/Kleinschreibung beachten", "Case sensitive"));
                                    ui.end_row();
                                }

                                ui.label(tr(lang, "Antwort-Format", "Reply format"));
                                ui.horizontal(|ui| {
                                    ui.selectable_value(&mut rule.response_as_hex, false, "Text");
                                    ui.selectable_value(&mut rule.response_as_hex, true, "HEX");
                                });
                                ui.end_row();

                                ui.label(tr(lang, "Dann senden", "Then send"));
                                let rep_hint = if rule.response_as_hex { "50 4F 4E 47 0D 0A" } else { "PONG" };
                                ui.add(
                                    egui::TextEdit::singleline(&mut rule.response)
                                        .hint_text(rep_hint)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY),
                                );
                                ui.end_row();

                                if !rule.response_as_hex {
                                    ui.label(tr(lang, "Zeilenende", "Line ending"));
                                    choice(ui, "trg_end", &mut rule.response_ending, &LineEnding::ALL, |v| v.label().into());
                                    ui.end_row();
                                }

                                ui.label(tr(lang, "Verzögerung", "Delay"));
                                ui.add(egui::DragValue::new(&mut rule.delay_ms).range(0..=60_000).suffix(" ms"));
                                ui.end_row();

                                ui.label(tr(lang, "Sperrzeit", "Cooldown"));
                                ui.add(egui::DragValue::new(&mut rule.cooldown_ms).range(0..=60_000).suffix(" ms"))
                                    .on_hover_text(tr(
                                        lang,
                                        "Mindestabstand zwischen zwei Auslösungen auf derselben Session.",
                                        "Minimum gap between firings on the same session.",
                                    ));
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        if rule.match_mode == TriggerMatchMode::HexBytes
                            && !rule.pattern.is_empty()
                            && let Err(e) = hex::parse(&rule.pattern)
                        {
                            ui.colored_label(p.danger, format!("Pattern: {e}"));
                        }
                        match rule.response_bytes(Encoding::Utf8) {
                            Ok(bytes) => {
                                let preview = &bytes[..bytes.len().min(16)];
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {} Bytes ({})",
                                        tr(lang, "Antwort-Vorschau", "Reply preview"),
                                        bytes.len(),
                                        hex::format(preview)
                                    ))
                                    .small()
                                    .color(p.text_muted),
                                );
                            }
                            Err(e) => {
                                ui.colored_label(p.danger, format!("Antwort: {e}"));
                            }
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if !active.port.is_empty() {
                                if !settings.triggers_enabled || !rule.enabled {
                                    ui.colored_label(p.warning, RichText::new(format!("⚠ {}", tr(lang, "Deaktiviert", "Disabled"))).small());
                                } else if rule.pattern.is_empty() || rule.response.is_empty() {
                                    ui.colored_label(p.warning, RichText::new(format!("⚠ {}", tr(lang, "Muster oder Antwort leer", "Pattern or reply empty"))).small());
                                } else if rule.applies_to_port(active.port) {
                                    ui.colored_label(p.success, RichText::new(format!("✔ {} {}", tr(lang, "Aktiv für", "Active for"), active.port)).small());
                                } else {
                                    ui.colored_label(p.warning, RichText::new(format!("⚠ {} {}", tr(lang, "Filter passt nicht zu", "Filter excludes"), active.port)).small());
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let can_test = active.connected && !rule.response.is_empty();
                                if ui
                                    .add_enabled(can_test, egui::Button::new(tr(lang, "▶ Antwort testen", "▶ Test reply")).small())
                                    .on_hover_text(tr(
                                        lang,
                                        "Sendet die konfigurierte Antwort testweise an die aktive Session",
                                        "Sends the configured reply once to the active session",
                                    ))
                                    .clicked()
                                {
                                    action = Some(TriggerModalAction::TestRule(rule.clone()));
                                }
                            });
                        });
                    } else {
                        ui.add_space(24.0);
                        ui.colored_label(
                            p.text_muted,
                            tr(lang, "Wähle links einen Trigger aus oder lege einen neuen an.", "Select or create a trigger on the left."),
                        );
                    }
                });
            });
        });

    modals.show_triggers = keep_open;
    action
}

/// Global app preferences modal (appearance, language, font, logging, power).
pub fn settings_window(
    ctx: &egui::Context,
    open: &mut bool,
    settings: &mut Settings,
    fonts: &[String],
    p: &Palette,
    notice: &mut String,
) {
    if !*open {
        return;
    }
    let lang = settings.language;
    let mut keep_open = *open;
    let mut close_clicked = false;

    egui::Window::new(format!("⚙ {}", tr(lang, "Einstellungen", "Settings")))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .show(ctx, |ui| {
            egui::Grid::new("app_settings_grid")
                .num_columns(2)
                .spacing([14.0, 9.0])
                .show(ui, |ui| {
                    ui.label(tr(lang, "Sprache", "Language"));
                    ui.horizontal(|ui| {
                        for &l in &Language::ALL {
                            ui.selectable_value(&mut settings.language, l, l.label());
                        }
                    });
                    ui.end_row();

                    ui.label(tr(lang, "Farbschema", "Theme"));
                    ui.horizontal(|ui| {
                        if ui.selectable_label(settings.dark, tr(lang, "🌙 Dunkel (Slate)", "🌙 Dark (Slate)")).clicked() {
                            settings.dark = true;
                            theme::apply(ctx, true);
                        }
                        if ui.selectable_label(!settings.dark, tr(lang, "☀ Hell", "☀ Light")).clicked() {
                            settings.dark = false;
                            theme::apply(ctx, false);
                        }
                    });
                    ui.end_row();

                    ui.label(tr(lang, "Zeitstempel", "Timestamps"));
                    choice(ui, "set_time", &mut settings.time_format, &TimeFormat::ALL, |v| v.label().into());
                    ui.end_row();

                    ui.label(tr(lang, "Schriftart", "Font"));
                    egui::ComboBox::from_id_salt("set_font")
                        .selected_text(&settings.font)
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            for name in fonts {
                                ui.selectable_value(&mut settings.font, name.clone(), name);
                            }
                        });
                    ui.end_row();

                    ui.label(tr(lang, "Schriftgröße", "Font size"));
                    ui.add(egui::DragValue::new(&mut settings.font_size).range(8.0..=40.0).speed(0.2).suffix(" pt"));
                    ui.end_row();

                    ui.label(tr(lang, "Automatisches Log", "Auto logging"));
                    ui.checkbox(&mut settings.auto_log, tr(lang, "Beim Verbinden automatisch protokollieren", "Log automatically on connect"));
                    ui.end_row();

                    ui.label(tr(lang, "Energie", "Power"));
                    ui.checkbox(&mut settings.keep_awake, tr(lang, "PC bei aktiver Verbindung wachhalten", "Keep PC awake while connected"));
                    ui.end_row();
                });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(tr(lang, "📂 Log-Ordner öffnen", "📂 Open log folder")).clicked() {
                    open_log_folder(notice);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::accent_button(ui, p, tr(lang, "Schließen", "Close")).clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    if close_clicked {
        keep_open = false;
    }
    *open = keep_open;
}

/// Device info modal showing Windows Device Manager details for the active session's port.
pub fn info_window(ctx: &egui::Context, open: &mut bool, port: &str, device: Option<&Device>, lang: Language) {
    if !*open {
        return;
    }
    let mut keep_open = *open;
    let details = device.map(Device::details);
    egui::Window::new(format!("ℹ {} — {port}", tr(lang, "Geräte-Info", "Device Info")))
        .open(&mut keep_open)
        .collapsible(false)
        .show(ctx, |ui| {
            let Some(details) = details else {
                ui.label(tr(
                    lang,
                    "Dieser Port ist derzeit nicht vorhanden.",
                    "This port is currently not present.",
                ));
                return;
            };
            egui::Grid::new("info_grid").num_columns(2).striped(true).show(ui, |ui| {
                for (name, value) in &details {
                    ui.strong(*name);
                    ui.add(egui::Label::new(value).selectable(true));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            if ui.button(tr(lang, "Alles kopieren", "Copy all")).clicked() {
                let all: Vec<String> = details.iter().map(|(n, v)| format!("{n}: {v}")).collect();
                ui.ctx().copy_text(all.join("\r\n"));
            }
        });
    *open = keep_open;
}

/// Keyboard shortcuts & About modal.
pub fn help_window(ctx: &egui::Context, open: &mut bool, lang: Language, p: &Palette) {
    if !*open {
        return;
    }
    let mut keep_open = *open;
    egui::Window::new(format!("TermOLine — {}", tr(lang, "Hilfe & Tastenkürzel", "Help & Shortcuts")))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .default_width(430.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new("TermOLine")
                    .size(16.0)
                    .strong()
                    .color(p.accent_text),
            );
            ui.label(
                RichText::new(tr(
                    lang,
                    "Multi-Session Serielles Terminal mit Split-Panes, RX-Aktivitätsbalken, Makros & Auto-Triggern.",
                    "Multi-session serial terminal with split panes, RX activity bars, macros & auto-triggers.",
                ))
                .color(p.text_secondary),
            );
            ui.add_space(8.0);
            egui::Grid::new("shortcuts_grid").num_columns(2).striped(true).spacing([16.0, 5.0]).show(ui, |ui| {
                let rows = [
                    ("Ctrl+T", tr(lang, "Neue Session (Tab)", "New session (tab)")),
                    ("Ctrl+W", tr(lang, "Aktive Session schließen", "Close active session")),
                    ("Ctrl+B", tr(lang, "Seitenleiste ein-/ausblenden", "Toggle sidebar")),
                    ("Ctrl+F / Ctrl+G", tr(lang, "Suchen / Zu Uhrzeit springen", "Search / Go to time")),
                    ("F3 / Shift+F3", tr(lang, "Nächster / Voriger Treffer", "Next / Previous match")),
                    ("Ctrl+Enter", tr(lang, "Sende-Panel abschicken", "Send panel transmit")),
                    ("Ctrl+End / Ctrl+Home", tr(lang, "Ans Ende (mitlaufen) / Anfang", "Jump to end (follow) / start")),
                    ("Ctrl + Mausrad", tr(lang, "Schriftgröße ändern", "Change font size")),
                    ("Shift + Mausrad", tr(lang, "Horizontal scrollen", "Horizontal scroll")),
                    ("Rechtsklick (Terminal)", tr(lang, "Zwischenablage senden", "Paste & send clipboard")),
                ];
                for (key, desc) in rows {
                    ui.label(RichText::new(key).monospace().strong());
                    ui.label(desc);
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr(
                    lang,
                    "RX-Aktivitätsbalken (Seitenleiste): 100% = Daten innerhalb der letzten Sekunde, 0% = >30 Sekunden ohne Daten.",
                    "RX activity bar (sidebar): 100% = data within the last second, 0% = >30 seconds with no data.",
                ))
                .small()
                .color(p.text_muted),
            );
        });
    *open = keep_open;
}

/// Confirmation dialog when closing a tab that has an open connection.
/// Returns `Some(session_id)` once the user confirms closing.
pub fn confirm_close_window(
    ctx: &egui::Context,
    modals: &mut ModalState,
    ws: &Workspace,
    lang: Language,
    p: &Palette,
) -> Option<u64> {
    let sid = modals.confirm_close_session?;
    let title = ws.session(sid).map(|s| s.display_title()).unwrap_or_else(|| format!("Session {sid}"));
    let mut keep_open = true;
    let mut confirmed = false;
    let mut cancelled = false;

    egui::Window::new(format!("⚠ {}", tr(lang, "Verbindung schließen?", "Close Connection?")))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(360.0)
        .show(ctx, |ui| {
            ui.label(match lang {
                Language::De => format!("Möchtest du die offene Verbindung „{title}“ schließen und den Tab entfernen?"),
                Language::En => format!("Do you want to close the open connection \"{title}\"?"),
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::danger_button(
                        ui,
                        p,
                        tr(lang, "Verbindung schließen", "Close connection"),
                    )
                    .clicked()
                    {
                        confirmed = true;
                    }
                    if ui.button(tr(lang, "Abbrechen", "Cancel")).clicked() {
                        cancelled = true;
                    }
                });
            });
        });

    if confirmed {
        modals.confirm_close_session = None;
        Some(sid)
    } else if cancelled || !keep_open {
        modals.confirm_close_session = None;
        None
    } else {
        None
    }
}

/// Small inline rename dialog for a session tab.
pub fn rename_window(ctx: &egui::Context, modals: &mut ModalState, ws: &mut Workspace, lang: Language, p: &Palette) {
    let Some(sid) = modals.rename_session_id else { return };
    let mut keep_open = true;
    let mut confirm = false;
    egui::Window::new(tr(lang, "Session umbenennen", "Rename Session"))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut modals.rename_buffer)
                    .hint_text(tr(lang, "Leer lassen für Port-Namen", "Leave empty for port name"))
                    .desired_width(240.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                confirm = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::accent_button(ui, p, tr(lang, "Übernehmen", "Apply")).clicked() {
                    confirm = true;
                }
                if ui.button(tr(lang, "Abbrechen", "Cancel")).clicked() {
                    modals.rename_session_id = None;
                }
            });
        });
    if confirm {
        if let Some(s) = ws.session_mut(sid) {
            s.custom_title = modals.rename_buffer.trim().to_string();
        }
        modals.rename_session_id = None;
    } else if !keep_open {
        modals.rename_session_id = None;
    }
}

pub fn open_log_folder(notice: &mut String) {
    let dir = crate::settings::log_dir();
    let result = std::fs::create_dir_all(&dir).and_then(|()| {
        #[cfg(windows)]
        let mut cmd = std::process::Command::new("explorer");
        #[cfg(not(windows))]
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(&dir).spawn().map(drop)
    });
    if let Err(e) = result {
        *notice = format!("{e}");
    }
}
