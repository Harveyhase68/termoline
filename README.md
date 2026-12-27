# TermOLine

A lightweight serial terminal for Windows, built with Rust and egui, featuring automatic reconnection.

![Scoriet - Schema-to-Stack Studio](images/TermOLine.jpeg)

```powershell
cargo build --release
```

Output: `target\release\termoline.exe` (a single executable file).

Optionally, specify a serial port on startup:

```powershell
termoline.exe COM7
```

## Usage

| Action | Key / Location |
|---|---|
| Search / Jump to timestamp | `Ctrl+F` or `Ctrl+G` |
| Next / Previous match | `F3` / `Shift+F3` |
| Jump to end (resume live scrolling) / beginning | `Ctrl+End` / `Ctrl+Home` |
| Scroll | `PageUp` / `PageDown` |
| Copy selection (without a selection: sends Ctrl+C) | `Ctrl+C` |
| Send clipboard contents | Right mouse button or `Ctrl+V` |
| Submit input field | `Ctrl+Enter` |
| Change font size | `Ctrl` + Mouse Wheel |
| Horizontal scrolling | `Shift` + Mouse Wheel |

Typing is sent to the connected device when the terminal window has the blue focus border.

## Automatic Reconnection

- **USB adapters:** Disconnecting the device is detected immediately.
- **Bluetooth SPP:** Windows often does not report an error when a device disappears. To handle this, the serial port is reopened if no data is received for longer than the configured **"reopen if silent for"** interval. The default for Bluetooth is 15 seconds; setting it to `0` disables this feature.

  The timeout should be longer than the longest normal pause between transmissions from your device.

## Files

- **Automatic logs:** `Documents\TermOLine\logs` (`.txt` files with timestamps and `.bin` files containing raw data). Logs are continuously written.
- **Settings:** `%APPDATA%\TermOLine\settings.json` (per-COM-port settings and recent connections).

## Not Supported

TCP/IP, macros, XMODEM/ZMODEM, and VT100 screen control.

ANSI colors are supported, but cursor positioning is not.

## Tests

Run the test suite:

```powershell
cargo test
```

Hardware test (does not transmit anything; the connected device must periodically send data):

```powershell
$env:TERMOLINE_PORT='COM7'; cargo test reopens -- --ignored --nocapture
```# TermOLine

A lightweight serial terminal for Windows, built with Rust and egui, featuring automatic reconnection.

```powershell
cargo build --release
```

Output: `target\release\termoline.exe` (a single executable file).

Optionally, specify a serial port on startup:

```powershell
termoline.exe COM7
```

## Usage

| Action | Key / Location |
|---|---|
| Search / Jump to timestamp | `Ctrl+F` or `Ctrl+G` |
| Next / Previous match | `F3` / `Shift+F3` |
| Jump to end (resume live scrolling) / beginning | `Ctrl+End` / `Ctrl+Home` |
| Scroll | `PageUp` / `PageDown` |
| Copy selection (without a selection: sends Ctrl+C) | `Ctrl+C` |
| Send clipboard contents | Right mouse button or `Ctrl+V` |
| Submit input field | `Ctrl+Enter` |
| Change font size | `Ctrl` + Mouse Wheel |
| Horizontal scrolling | `Shift` + Mouse Wheel |

Typing is sent to the connected device when the terminal window has the blue focus border.

## Automatic Reconnection

- **USB adapters:** Disconnecting the device is detected immediately.
- **Bluetooth SPP:** Windows often does not report an error when a device disappears. To handle this, the serial port is reopened if no data is received for longer than the configured **"reopen if silent for"** interval. The default for Bluetooth is 15 seconds; setting it to `0` disables this feature.

  The timeout should be longer than the longest normal pause between transmissions from your device.

## Files

- **Automatic logs:** `Documents\TermOLine\logs` (`.txt` files with timestamps and `.bin` files containing raw data). Logs are continuously written.
- **Settings:** `%APPDATA%\TermOLine\settings.json` (per-COM-port settings and recent connections).

## Not Supported

TCP/IP, macros, XMODEM/ZMODEM, and VT100 screen control.

ANSI colors are supported, but cursor positioning is not.

## Tests

Run the test suite:

```powershell
cargo test
```

Hardware test (does not transmit anything; the connected device must periodically send data):

```powershell
$env:TERMOLINE_PORT='COM7'; cargo test reopens -- --ignored --nocapture
```