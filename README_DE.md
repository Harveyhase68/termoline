# TermOLine

Schnelles serielles Multi-Session-Terminal für Windows (Rust + egui) im **Slate & Signal**-Design – mit automatischem Wiederverbinden, Split-Ansicht mit Tabs, Live-RX-Aktivitätsbalken, Makros und Auto-Triggern.

```powershell
cargo build --release
```

Ergebnis: `target\release\termoline.exe` (eine einzelne Datei). Optional mit Port starten: `termoline.exe COM7`.

## Highlights

- **Aufgeräumte Oberfläche**: Menüleiste (`Datei`, `Verbindung`, `Ansicht`, `Makros`, `Trigger`, `Hilfe`), kompakte Toolbar, dunkles & helles **Slate & Signal**-Design sowie live umschaltbare Sprache (**Deutsch / English**).
- **Mehrere Terminals nebeneinander mit Tabs**: 1, 2 oder 3 Spalten nebeneinander sowie 2×2-Raster – jeder Bereich hat eine eigene Tab-Leiste und verschiebbare Trennlinien.
- **Sessions-Seitenleiste mit Live-RX-Aktivitätsbalken**: Alle offenen Sessions links im Überblick, mit farbigem Aktivitätsbalken je Session (**100%** bei Daten innerhalb der letzten Sekunde, fließend abklingend bis **0%** nach 30 Sekunden ohne Empfang).
- **Makros**: Ausgehende Befehle und Pausen live aufnehmen, als Text oder HEX bearbeiten, speichern und einmalig, mehrfach oder endlos abspielen.
- **Auto-Trigger**: Automatische Antworten auf empfangene Textzeilen oder HEX-Bytes (z. B. `PING` → `PONG`) mit Port-Filter, Verzögerung und Sperrzeit (Cooldown).
- **Terminal- & HEX-Ansicht**, Suche inkl. Zeitsprung, automatisches Logging und Bluetooth-SPP-Stille-Reconnect.

## Bedienung

| Aktion | Taste / Ort |
|---|---|
| Neue Session (Tab) | `Ctrl+T` |
| Aktive Session schließen | `Ctrl+W` |
| Sessions-Seitenleiste ein-/ausblenden | `Ctrl+B` |
| Suchen / zu Uhrzeit springen | `Ctrl+F` oder `Ctrl+G` |
| Nächster / voriger Treffer | `F3` / `Shift+F3` |
| Ans Ende (wieder mitlaufen) / an den Anfang | `Ctrl+End` / `Ctrl+Home` |
| Blättern | `PageUp` / `PageDown` |
| Markierung kopieren (ohne Markierung: sendet Ctrl+C) | `Ctrl+C` |
| Zwischenablage senden | rechte Maustaste oder `Ctrl+V` |
| Sendefeld abschicken | `Ctrl+Enter` |
| Schriftgröße | `Ctrl` + Mausrad |
| Seitwärts scrollen | `Shift` + Mausrad |

Tippen geht an das Gerät, wenn das jeweilige Terminal-Fenster den türkisen Fokus-Rahmen hat.

## Wiederverbinden

- USB-Adapter: Abziehen wird sofort erkannt.
- Bluetooth SPP: Windows meldet oft keinen Fehler, wenn das Gerät verschwindet. Deshalb wird der Port
  neu geöffnet, wenn länger als „Stille-Timeout“ nichts kommt (bei Bluetooth 15 s, 0 = aus).
  Der Wert muss größer sein als die längste normale Sendepause deines Geräts.

## Dateien

- Automatisches Log: `Dokumente\TermOLine\logs` (`.txt` mit Zeitstempel und `.bin` mit den Rohdaten),
  wird laufend geschrieben.
- Einstellungen (je COM-Port, Makros, Trigger, UI): `%APPDATA%\TermOLine\settings.json`.

## Tests

```powershell
cargo test
```

Test mit Hardware (sendet nichts, das Gerät muss selbst regelmäßig senden):

```powershell
$env:TERMOLINE_PORT='COM7'; cargo test reopens -- --ignored --nocapture
```
