# TermOLine

A lightweight multi-session serial terminal for Windows (Rust + egui) featuring the **Slate & Signal** design, automatic reconnection, side-by-side tabbed split panes, live RX activity bars, macros, and auto-triggers.

![TermOLine](images/TermOLine.jpeg)

```powershell
cargo build --release
```

Output: `target\release\termoline.exe` (a single executable file).

Optionally, specify a serial port on startup:

```powershell
termoline.exe COM7
```

## Highlights

- **Structured UI**: Full top menu bar (`File`, `Connection`, `View`, `Macros`, `Triggers`, `Help`), clean toolbar, Dark & Light **Slate & Signal** themes, and live **German / English** language switching.
- **Multi-Pane Splits with Tabs**: 1, 2, or 3 side-by-side columns plus 2×2 grid layout, resizable dividers, and an independent tab bar in every pane.
- **Sessions Sidebar with Live RX Activity Bars**: View all open sessions at a glance with a live activity bar per session (**100%** when data arrived within ≤1 s, smoothly decaying to **0%** after 30 s of silence).
- **Macros**: Record outgoing commands and timings live, edit Text/HEX steps, save, and replay once, N times, or in a loop.
- **Auto-Triggers**: Automatically reply to incoming text lines or HEX byte sequences (e.g. `PING` → `PONG`) with optional port filter, delay, and cooldown.

## Usage

| Action | Key / Location |
|---|---|
| New session (tab) | `Ctrl+T` |
| Close active session | `Ctrl+W` |
| Toggle sessions sidebar | `Ctrl+B` |
| Search / Jump to timestamp | `Ctrl+F` or `Ctrl+G` |
| Next / Previous match | `F3` / `Shift+F3` |
| Jump to end (resume live scrolling) / beginning | `Ctrl+End` / `Ctrl+Home` |
| Scroll | `PageUp` / `PageDown` |
| Copy selection (without a selection: sends Ctrl+C) | `Ctrl+C` |
| Send clipboard contents | Right mouse button or `Ctrl+V` |
| Submit input field | `Ctrl+Enter` |
| Change font size | `Ctrl` + Mouse Wheel |
| Horizontal scrolling | `Shift` + Mouse Wheel |

Typing is sent to the connected device when the terminal pane has the teal focus border.

## Automatic Reconnection

- **USB adapters:** Disconnecting the device is detected immediately.
- **Bluetooth SPP:** Windows often does not report an error when a device disappears. To handle this, the serial port is reopened if no data is received for longer than the configured **Silence timeout** interval. The default for Bluetooth is 15 seconds; setting it to `0` disables this feature.

## Files

- **Automatic logs:** `Documents\TermOLine\logs` (`.txt` files with timestamps and `.bin` files containing raw data). Logs are continuously written.
- **Settings:** `%APPDATA%\TermOLine\settings.json` (per-COM-port settings, macros, triggers, and UI preferences).

## Tests

Run the test suite:

```powershell
cargo test
```

Hardware test (does not transmit anything; the connected device must periodically send data):

```powershell
$env:TERMOLINE_PORT='COM7'; cargo test reopens -- --ignored --nocapture
```