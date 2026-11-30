# Übungsvorschau direkt im Chat (MCP Apps)

Stand: November 2026. Noch nicht umgesetzt.

## Ziel

Die Lehrkraft sieht und bedient den aktuellen Entwurf direkt in der Unterhaltung mit Claude oder ChatGPT, ohne in den Workshop zu wechseln. Heute schreibt der Assistent Dateien über MCP, und die Lehrkraft öffnet die Vorschau in einem zweiten Tab.

Das Werkzeug `preview` (Bildschirmfoto und Elementzustände aus einem Headless-Chromium auf dem Server) gibt dem *Modell* Augen. Dieser Schritt gibt der *Lehrkraft* die Vorschau im Chat. Beide ergänzen sich, keiner ersetzt den anderen.

## Mechanik

MCP Apps ist die UI-Erweiterung des Model Context Protocol. Claude.ai und ChatGPT unterstützen sie; ChatGPT hat sein Apps SDK darauf umgestellt.

1. Ein Werkzeug (z. B. `preview` oder ein eigenes `show_preview`) verweist in seinen `_meta` auf eine UI-Ressource mit `ui://`-URI.
2. Der Server liefert diese Ressource über `resources/list` und `resources/read` als HTML mit dem MIME-Typ für MCP Apps. Dafür braucht `initialize` die Fähigkeit `resources`.
3. Der Host rendert das HTML in einem eigenen, sandboxed iframe im Chatverlauf und übergibt das Werkzeugergebnis per `postMessage` (JSON-RPC) an die App.
4. Die App kann über den Host Server-Werkzeuge aufrufen, eine Nachricht in den Chat schreiben und Kontext für das Modell aktualisieren.

Feldnamen und MIME-Typ vor der Umsetzung in der aktuellen Spezifikation nachlesen; sie haben sich während der Einführung geändert.

## Entwurf für Thia

- Die UI-Ressource ist eine kleine, statische Wirtsseite, ähnlich `web/player.js`: Sie erhält aus dem Werkzeugergebnis eine signierte Vorschau-URL (`lesson::preview_url`) und bettet den bestehenden Übungsrahmen ein. So bleiben Sanitizer, Worker-Isolation und CSP genau wie in Workshop und Unterricht.
- Laufzeitfehler (`thia:failed`) meldet die Wirtsseite über den Host an das Modell zurück (Modellkontext aktualisieren) und speichert sie wie der Workshop als Diagnose des Entwurfs.
- Fortschritt (`thia:save`) wird in der Chat-Vorschau nicht gespeichert.
- Keine Bearbeitungsfunktionen in der Chat-Vorschau; veröffentlichen bleibt im Workshop.

## Offene Punkte

- **Verschachtelte Rahmen und CSP.** Der Host lädt die App selbst in einem sandboxed iframe. Die App muss dort wiederum einen iframe auf dem Übungs-Origin öffnen dürfen. Dafür die CSP-Angaben der Ressource (`frameDomains` o. ä.) setzen und prüfen, ob beide Hosts das erlauben. `frame-ancestors` des Übungsrahmens erlaubt heute nur den Workshop-Origin und müsste die Host-Origins von Claude und ChatGPT zusätzlich zulassen – oder die App liefert den Übungsrahmen nicht über URL, sondern als `srcdoc` aus dem Werkzeugergebnis aus.
- **Worker im verschachtelten Sandkasten.** `frame.js` startet das Übungsskript als Blob-Worker. In beiden Hosts testen, ob das in der verschachtelten Sandbox erlaubt ist.
- **Ablauf der Vorschau-URL.** Signierte URLs gelten fünf Minuten. Ältere Chat-Nachrichten zeigen danach eine Fehlermeldung; die App sollte dann neu laden über einen Werkzeugaufruf an den Server.
- **Bildschirmfoto an das Modell.** Ob ein Host Bilder aus der App als Modellkontext annimmt, ist uneinheitlich. Deshalb bleibt `preview` die Quelle für das, was das Modell sieht.
- **Clients ohne MCP Apps** (z. B. Claude Code) ignorieren `_meta.ui` und zeigen nur das Textergebnis. Das Werkzeug muss ohne App weiterhin sinnvoll antworten.

## Aufwand

Etwa ein bis zwei Tage: Ressourcen-Endpunkte in `src/mcp.rs`, eine Wirtsseite (rund 100 Zeilen JavaScript), Anpassung von `frame-ancestors`, Tests in beiden Hosts.
