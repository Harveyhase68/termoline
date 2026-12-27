# TermOLine

Kleines serielles Terminal für Windows (Rust + egui), mit automatischem Wiederverbinden.

```powershell
cargo build --release
```

Ergebnis: `target\release\termoline.exe` (eine einzelne Datei). Optional mit Port starten: `termoline.exe COM7`.

## Bedienung

| Aktion | Taste / Ort |
|---|---|
| Suchen / zu Uhrzeit springen | `Ctrl+F` oder `Ctrl+G` |
| Nächster / voriger Treffer | `F3` / `Shift+F3` |
| Ans Ende (wieder mitlaufen) / an den Anfang | `Ctrl+End` / `Ctrl+Home` |
| Blättern | `PageUp` / `PageDown` |
| Markierung kopieren (ohne Markierung: sendet Ctrl+C) | `Ctrl+C` |
| Zwischenablage senden | rechte Maustaste oder `Ctrl+V` |
| Sendefeld abschicken | `Ctrl+Enter` |
| Schriftgröße | `Ctrl` + Mausrad |
| Seitwärts scrollen | `Shift` + Mausrad |

Tippen geht an das Gerät, wenn das Terminal-Fenster den blauen Rahmen hat.

## Wiederverbinden

- USB-Adapter: Abziehen wird sofort erkannt.
- Bluetooth SPP: Windows meldet oft keinen Fehler, wenn das Gerät verschwindet. Deshalb wird der Port
  neu geöffnet, wenn länger als „reopen if silent for“ nichts kommt (bei Bluetooth 15 s, 0 = aus).
  Der Wert muss größer sein als die längste normale Sendepause deines Geräts.

## Dateien

- Automatisches Log: `Dokumente\TermOLine\logs` (`.txt` mit Zeitstempel und `.bin` mit den Rohdaten),
  wird laufend geschrieben.
- Einstellungen je COM-Port und letzte Verbindungen: `%APPDATA%\TermOLine\settings.json`.

## Nicht enthalten

TCP/IP, Makros, XMODEM/ZMODEM und VT100-Bildschirmsteuerung (ANSI-Farben werden angezeigt,
Cursor-Positionierung nicht).

## Tests

```powershell
cargo test
```

Test mit Hardware (sendet nichts, das Gerät muss selbst regelmäßig senden):

```powershell
$env:TERMOLINE_PORT='COM7'; cargo test reopens -- --ignored --nocapture
```
