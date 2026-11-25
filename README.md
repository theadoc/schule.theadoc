# Thia Interaktiv

Lehrkräfte beschreiben eine Übung im Workshop und lassen die Projektdateien über einen Web-Agenten mit MCP erstellen. Sie prüfen die Vorschau und geben einen Link frei. Lernende öffnen den Link direkt. Antworten und Lernfortschritt bleiben auf dem Gerät.

## Lokal starten

Voraussetzungen sind Rust ab 1.91 und ein C-Compiler für das eingebundene SQLite.

```sh
cargo build --locked
target/debug/thia-interaktiv teacher lehrkraft@example.org
target/debug/thia-interaktiv
```

Die Konten werden vom Betreiber angelegt. Der Befehl fragt das Passwort verdeckt ab und erwartet mindestens zwölf Zeichen. Öffne [den Workshop](http://localhost:3000/workshop) und melde dich an. Die Übungsseiten liegen lokal auf `http://127.0.0.1:3001`.

Lege einen Entwurf mit Titel und Auftrag an. Unter **Web-Agent verbinden** findest du die MCP-Adresse. Bei einem Web-Agenten mit Remote-MCP und OAuth fügst du sie als benutzerdefinierten Connector hinzu und bestätigst den Zugriff im Workshop. Claude im Web braucht dafür eine öffentlich erreichbare HTTPS-Adresse. [Claude-Hilfe zu Remote-MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)

Kopiere den Auftrag in den Chat des Agenten. Der Agent liest den [Dateivertrag](web/contract.md) über `open_draft`, bearbeitet die Dateien und prüft sie mit `check`. Der Workshop lädt die Vorschau nach Änderungen neu. Nach **Veröffentlichen** kann die Lehrkraft den Link kopieren oder deaktivieren. **Erneut veröffentlichen** übernimmt den neuen Stand unter derselben Adresse. Eine deaktivierte Übung liefert beim Öffnen und Neuladen einen Hinweis.

## Deployment

`cargo build --release --locked` erstellt ein Binärprogramm mit eingebetteten Webdateien. Starte es als Dienst mit Zugriff auf eine dauerhafte SQLite-Datei. Für zwei öffentliche HTTPS-Hostnamen terminiert beispielsweise Caddy TLS und leitet Workshop und Übungen an die jeweiligen Listener weiter. Verwende den konfigurierten Workshop-Host auch als OAuth- und MCP-Adresse.

| Variable | Lokaler Standard | Einstellung im Deployment |
| --- | --- | --- |
| `THIA_DATABASE` | `data/interaktiv.sqlite3` | Pfad im dauerhaften Datenverzeichnis |
| `THIA_TEACHER_ORIGIN` | `http://localhost:3000` | `https://workshop.example.org` |
| `THIA_LESSON_ORIGIN` | `http://127.0.0.1:3001` | `https://uebungen.example.net` |
| `THIA_TEACHER_BIND` | `127.0.0.1:3000` | Interner Listener für den Workshop-Host |
| `THIA_LESSON_BIND` | `127.0.0.1:3001` | Interner Listener für den Übungs-Host |

Die Hosts müssen verschieden sein. Die Datenbank enthält Lehrkraftkonten, Entwürfe, unveränderliche Veröffentlichungen und Freigaben. Sichere sie per SQLite-Backup. Eine gemeinsame Quelle oder Laufzeit aus einem anderen Produkt-Repository ist nicht erforderlich.

## Tests

```sh
cargo test --locked
node --test tests/progress.mjs
cargo build --locked
npm ci
npx playwright install chromium
npm test
```

Der Playwright-Test startet den Dienst mit zwei Loopback-Listenern und temporären Lehrkraftkonten. Er verwendet standardmäßig `target/debug/thia-interaktiv`. `THIA_BINARY` und `THIA_BROWSER` können eigene Pfade für Dienst und Chromium angeben. Die durchgeführten Prüfungen stehen im [Implementierungsplan](implementation_plan.md).
