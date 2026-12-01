# Thia Interaktiv

Lehrkräfte beschreiben eine Übung im Workshop und lassen die Projektdateien über einen Web-Agenten mit MCP erstellen. Sie prüfen die Vorschau und geben einen Link frei. Lernende öffnen den Link direkt. Antworten und Lernfortschritt bleiben auf dem Gerät.

## Lokal starten

Voraussetzungen sind mise, Rust ab 1.91, Node.js mit npm und ein C-Compiler für das eingebundene SQLite. Die Werkstatt ist in Preact und TypeScript geschrieben (`web/workshop`); `build.rs` bündelt sie beim Kompilieren mit esbuild aus `node_modules`, deshalb installiert `mise run setup` zuerst die npm-Pakete.

```sh
mise run setup
mise run dev
```

Lehrkräfte können sich unter `/signup` selbst mit E-Mail-Adresse und Passwort registrieren. Eine Bestätigungsmail gibt es noch nicht. Alternativ legt der Betreiber Konten mit `cargo run --locked -- teacher lehrkraft@example.org` an. Der Befehl fragt das Passwort verdeckt ab und erwartet mindestens zwölf Zeichen. Öffne [den Workshop](http://localhost:3000/workshop) und melde dich an. Eine Seite unter einer anderen Adresse als `THIA_TEACHER_ORIGIN` (etwa `127.0.0.1` statt `localhost`) leitet dorthin weiter. Unter **Einstellungen** legst du deinen öffentlichen Namen für den Übungskatalog und deine Kerncurricula fest; andere Kerncurricula bleiben beim Zuordnen über „Weitere …“ erreichbar. Veröffentlichte Katalogeinträge findest du im [Übungskatalog](http://localhost:3000/catalog). Einzelne Übungen öffnest du über ihre Freigabelinks.

Lege einen Entwurf mit einem Titel an. Unter **Web-Agent verbinden** findest du die MCP-Adresse. Bei einem Web-Agenten mit Remote-MCP und OAuth fügst du sie als benutzerdefinierten Connector hinzu und bestätigst den Zugriff im Workshop. Claude im Web braucht dafür eine öffentlich erreichbare HTTPS-Adresse. Lokal startet `mise run tunnel` den Dienst hinter zwei Cloudflare-Quick-Tunneln (`cloudflared` nötig) und zeigt die MCP-Adresse an; sie ändert sich bei jedem Start. [Claude-Hilfe zu Remote-MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)

Beschreibe dem Agenten im Chat, was die Übung leisten soll, und nenne den Titel des Entwurfs. Der Agent liest den [Dateivertrag](web/contract.md) über `open_draft`, bearbeitet die Dateien und prüft sie mit `check`. Der Server meldet jede Änderung per Server-Sent Events, und der Workshop lädt die Vorschau sofort neu. Nach **Veröffentlichen** kann die Lehrkraft den Link kopieren oder deaktivieren. **Erneut veröffentlichen** übernimmt den neuen Stand unter derselben Adresse. Eine deaktivierte Übung liefert beim Öffnen und Neuladen einen Hinweis.

## Deployment

`cargo build --release --locked` erstellt ein Binärprogramm mit eingebetteten Webdateien. Starte es als Dienst mit Zugriff auf eine dauerhafte SQLite-Datei. Für zwei öffentliche HTTPS-Hostnamen terminiert beispielsweise Caddy TLS und leitet Workshop und Übungen an die jeweiligen Listener weiter. Verwende den konfigurierten Workshop-Host auch als OAuth- und MCP-Adresse.

| Variable | Lokaler Standard | Einstellung im Deployment |
| --- | --- | --- |
| `THIA_DATABASE` | `data/interaktiv.sqlite3` | Pfad im dauerhaften Datenverzeichnis |
| `THIA_TEACHER_ORIGIN` | `http://localhost:3000` | `https://workshop.example.org` |
| `THIA_LESSON_ORIGIN` | `http://127.0.0.1:3001` | `https://uebungen.example.net` |
| `THIA_TEACHER_BIND` | `127.0.0.1:3000` | Interner Listener für den Workshop-Host |
| `THIA_LESSON_BIND` | `127.0.0.1:3001` | Interner Listener für den Übungs-Host |
| `THIA_PREVIEW_BROWSER` | neueste `chromium-headless-shell` aus dem Playwright-Cache | Pfad zu Chrome Headless Shell; leer schaltet die Browser-Vorschau ab |
| `THIA_PREVIEW_NO_SANDBOX` | – (lokal ohne Sandbox, wie Playwright) | `1` nur, falls die Chromium-Sandbox nicht startet |
| `THIA_CHAT_HOSTS` | `https://claude.ai https://*.claudemcpcontent.com https://chatgpt.com https://*.oaiusercontent.com` | Origins der Chat-Apps, die die Vorschau einbetten dürfen; leer schaltet die Chat-Vorschau ab |

Das MCP-Werkzeug `preview` startet Entwürfe in einem Headless-Chromium, führt Eingaben aus und liefert dem Modell Bildschirmfoto, Elementzustände und Laufzeitfehler. Der Dienst steuert den Browser über eine Pipe; der Browser löst keine Namen auf und bekommt jede Antwort aus dem Speicher des Dienstes. Er startet beim ersten Aufruf, bearbeitet höchstens zwei Vorschauen gleichzeitig und beendet sich nach fünf Minuten ohne Aufruf. Lokal genügt `npx playwright install chromium-headless-shell`.

Das MCP-Werkzeug `show_preview` zeigt der Lehrkraft den Entwurf direkt im Chat (MCP Apps, z. B. Claude und ChatGPT). Die eingebettete Seite lädt den gewohnten Übungsrahmen vom Übungs-Host; Laufzeitfehler landen wie im Workshop beim Entwurf. Fortschritt wird dort nicht gespeichert, veröffentlicht wird weiterhin im Workshop. Chats ohne MCP Apps erhalten nur einen Hinweis auf den Workshop.

Die Hosts müssen verschieden sein, damit der veröffentlichte Übungscode nie auf der Origin mit der Workshop-Sitzung läuft. Die Datenbank enthält Lehrkraftkonten, Entwürfe, unveränderliche Veröffentlichungen und Freigaben. Sichere sie per SQLite-Backup. Eine gemeinsame Quelle oder Laufzeit aus einem anderen Produkt-Repository ist nicht erforderlich.

### Ubuntu-VPS

Der Dienst läuft derzeit neben Olymp auf `64.226.75.240`: Workshop unter `https://thia.koljasam.com`, Übungen unter `https://uebungen.koljasam.com`. Beide A-Records zeigen auf den VPS. Für ein neues Deployment führst du im Repository Folgendes aus:

```sh
bash deploy/deploy.sh root@64.226.75.240 thia.koljasam.com uebungen.koljasam.com
```

Das Skript installiert die npm-Pakete in einem Container mit `node:24-bookworm` und baut das Binärprogramm in einem Container mit `rust:1.91.1-bookworm`, weil der VPS zu wenig Speicher zum Kompilieren hat. Danach kopiert es das Programm per SSH und führt `deploy/ubuntu.sh` aus. Dieses Skript installiert den systemd-Dienst `thia-interaktiv` mit eigenem Systembenutzer und Einstellungen in `/etc/thia-interaktiv.env`. Die Datenbank liegt in `/var/lib/thia-interaktiv`. Außerdem lädt es eine festgelegte Version von Chrome Headless Shell nach `/opt/thia-interaktiv` und erlaubt ihr per AppArmor-Profil die Benutzer-Namespaces, die ihre Sandbox unter Ubuntu ab 24.04 braucht. Caddy bekommt eine eigene Datei `/etc/caddy/conf.d/thia-interaktiv.caddy`. Andere Sites im `Caddyfile` bleiben erhalten. Lehrkraftkonten legst du auf dem VPS mit `thia-interaktiv-teacher lehrkraft@example.org` an.

## Tests

```sh
npm ci
cargo test --locked
npm run check
node --test tests/progress.mjs
npx playwright install chromium
npm test
```

Der Playwright-Test startet den Dienst mit zwei Loopback-Listenern und temporären Lehrkraftkonten. `npm test` baut vorher mit `cargo build --locked` und verwendet standardmäßig `target/debug/thia-interaktiv`. `npm run check` prüft die Typen der Werkstatt. `THIA_BINARY` und `THIA_BROWSER` können eigene Pfade für Dienst und Chromium angeben. Die durchgeführten Prüfungen stehen im [Implementierungsplan](implementation_plan.md).

## Übungskatalog und Demos

Die Werkstatt ordnet Entwürfe Themen aus Kerncurricula und Rahmenlehrplänen
zu und filtert danach:

| Land | Fach | Lehrplan | Gliederung |
| --- | --- | --- | --- |
| Berlin-Brandenburg | Mathematik | [Rahmenlehrplan 1–10, Teil C Mathematik, Fassung 2023](https://bildungsserver.berlin-brandenburg.de/rlp-online/c-faecher/mathematik/) | Niveaustufe A–H › Themenbereich › Tabellenspalte › Inhalt (Kapitel 3) |
| Niedersachsen | Französisch | [Kerncurriculum Französisch Sek I 2025](https://cuvo.nibis.de/index.php?p=detail_view&docid=2235) | Schuljahrgänge 6/7, 8/9, 10 › Themenfeld oder Kompetenzbereich › Kompetenz (Kapitel 2.2 und 3) |
| Niedersachsen | Mathematik | [Kerncurriculum Mathematik Gymnasium 2015](https://cuvo.nibis.de/index.php?p=detail_view&docid=1779) | Lernbereiche (Kapitel 3.3), Aufbereitung aus Gestalts |
| Niedersachsen | Physik | [Kerncurriculum Naturwissenschaften Gymnasium 2015](https://cuvo.nibis.de/index.php?p=detail_view&docid=1061) | Doppeljahrgang › Themenbereich › Fachwissen (Kapitel 2.3.3) |

Jeder Lehrplan liegt als eigenständige Datei in `curricula/`, mit Metadaten
(Land, Fach, Quelle, Bezeichnung, Art der obersten Stufe) und Themenbaum. Die
obersten Einträge tragen eine Kurzform (`short`, etwa „5/6“ oder „D“) für Pfade
und Filter. Teilen sich zwei Lehrpläne ein Fach, nennt die Werkstatt das Land
mit („Mathematik · Berlin-Brandenburg“). `src/curriculum.rs` bettet die Dateien
ein und gleicht sie beim Start mit der Datenbank ab. Ein weiterer Lehrplan
braucht nur eine neue Datei und einen Eintrag in `SOURCES`. Die Skripte in
`curricula/tools/` erzeugen die Dateien für Physik, Französisch und Berlin aus
den PDFs der Lehrpläne (`pdftotext`, `pdftocairo`); die Quelle steht jeweils im
Skript. Die IDs der Einträge bleiben dabei stabil.

Eine Katalogfreigabe enthält eine Auswahl der gespeicherten Themen sowie einen
öffentlichen Namen. Lehrkräfte übernehmen den veröffentlichten Stand in ihre
Werkstatt und erstellen dort bei Bedarf einen eigenen Link für Lernende.

Die Demos unter `demos/` sind ins Binärprogramm eingebettet. Lege zuerst ein
reguläres Konto mit dem `teacher`-Kommando an und veröffentliche die Demos dann
in einem Schritt:

```sh
cargo run --locked -- seed-demos lehrkraft@example.org   # lokal
thia-interaktiv-seed-demos lehrkraft@example.org         # auf dem VPS
```

Das Kommando legt pro Demo einen Entwurf dieses Kontos an, ordnet den
Lehrplaneintrag aus `draft.json` zu und veröffentlicht ihn im Katalog unter
**Thia Interaktiv**. Ein erneuter Aufruf aktualisiert die vorhandenen Entwürfe
und Katalogeinträge, statt neue anzulegen. Der Weg über Agent und Vorschau
entfällt dabei; für einen vollständigen Durchlauf auf Staging bleibt er von Hand
möglich.
