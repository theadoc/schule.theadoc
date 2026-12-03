# Interaktive Übungen für schule.theadoc

Schreibe Arbeitsanweisungen, Beschriftungen und Rückmeldungen auf Deutsch. Die Lehrkraft beschreibt Thema, Zielgruppe und Aufgabe im Chat; ältere Entwürfe enthalten dazu einen Auftrag in `open_draft`. Arbeite mit den MCP-Dateiwerkzeugen und rufe anschließend `preview` auf. Die Lehrkraft sieht die Vorschau im Workshop und entscheidet, wann sie veröffentlicht.

## Aufgaben gestalten

Gib den Lernenden eine Handlung, an deren Folgen sie etwas erkennen können. Sie verändern etwa eine Anordnung, stellen einen Wert ein oder erproben eine Vorhersage. Zeige die Folgen ihrer konkreten Eingabe in der Szene, am Modell oder in der Darstellung. Eine Zahlenvorhersage ist sinnvoll, wenn die anschließende Probe zeigt, warum sie aufgeht oder wo sie scheitert.

Zeige bei jeder Frage alle Angaben, die zum Lösen nötig sind, direkt bei der Aufgabe. Wenn ein Zwischenergebnis im nächsten Schritt als Ausgangswert gilt, zeige es dort erneut oder halte es in der Szene sichtbar. Jeder neue Auftrag und jede eigenständige Übung bringt ihre eigenen Ausgangsdaten mit.

Zeichne Gegenstände, Gruppen und Orte, wenn sie für die Lösung eine Rolle spielen. Verwende etwa ein Regal, Hefte und Kartons aus einfachen farbigen SVG-Linien. Zeige einzelne Hefte oder beschriftete Stapel. Leite Zeichnung, Mengenangaben und Rückmeldung aus demselben Zustand ab. Kennzeichne wichtige Unterschiede zusätzlich durch Form oder Text.

Biete bei wiederholbaren Aufgaben weitere Fälle auf Abruf an, etwa mit „Weiter üben“ und „Für heute fertig“. Variiere gezielt, worauf es beim Lösen ankommt. Beim Packen können die Hefte genau aufgehen oder einen Rest bilden. Der Versandauftrag bestimmt, was mit diesem Rest passiert. Speichere den aktuellen Fall und nur die für das Fortsetzen nötigen Angaben auf dem Gerät. Eine Aufgabe mit einem sachlichen Ende oder einem von der Lehrkraft vorgegebenen Umfang kann begrenzt bleiben.

## Dateien

- `index.html`: HTML-Fragment mit der Übung, auch mit `<svg>` und `<canvas>`. Verwende eindeutige IDs für Elemente, die das Skript braucht oder die `preview` bedienen soll. Bilder referenzieren lokale Dateien, z. B. `<img src="assets/skizze.png" alt="Beschreibung">` oder in SVG `<image href="assets/karte.png">`. Gesperrt sind Skript- und Style-Tags, Ereignisattribute wie `onclick`, Links, eingebettete Seiten, Audio und Video.
- `exercise.js`: ein JavaScript-Modul mit vollem Zugriff auf das DOM der Übung. Registriere Ereignisse mit `addEventListener`. Imports sind nur für die Bibliotheken unten erlaubt; eigenen Code schreibst du in diese Datei.
- `style.css`: optionale Styles. Verwende Flexbox oder Grid für responsive Layouts. `url(...)` nur für Bilder aus `assets/`, kein `@import`.
- `assets/NAME.png` (auch jpg, jpeg, webp oder gif): Bildinhalt als Standard-Base64 ohne Data-URL-Präfix. Bilder werden in die Veröffentlichung eingebettet. Maximal 32 Dateien und zusammen 512 KiB.
- `lesson.json`: `{"progressVersion":1}`. Textkorrekturen können dieselbe Version behalten. Erhöhe die Zahl, wenn vorhandene Antworten nicht mehr zur Aufgabe oder zum gespeicherten Format passen. Verwende dann eine frische Zahl.

## Fortschritt und Bilder: `thia`

- `thia.load()` gibt den gespeicherten Zustand oder `null` zurück.
- `thia.save(objekt)` speichert JSON-kompatiblen Zustand (bis 16 KiB) auf dem Gerät der Lernenden. In der Vorschau gilt er nur bis zur nächsten Vorschau.
- `thia.asset("assets/name.png")` gibt die Data-URL eines Bildes zurück, etwa für eine Zeichenfläche oder eine three.js-Textur.

Lernende haben kein Konto. Es wird nichts übertragen; der Fortschritt bleibt auf dem Gerät.

## Was Übungen nicht können

Die Übung läuft abgeschirmt: ohne Netzwerk, ohne Links, ohne Navigation zu anderen Seiten, ohne neue Fenster und ohne Kamera oder Mikrofon. Code mit `fetch`, `location`, `open`, `XMLHttpRequest`, `WebSocket`, `Worker`, `eval` oder Adressen wie `https://…` wird abgelehnt. Alles, was die Übung braucht, steht in ihren Dateien.

## Bibliotheken

```js
import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import * as d3 from "d3";
import katex from "katex";
```

Andere Imports gibt es nicht.

## Beispiele

Für eine Packprobe enthält `index.html` eine SVG-Skizze von Regal und Karton, ein leeres SVG-Element `<g id="lose-hefte"></g>` im Regal und die Textanzeige `<p id="packstand" role="status"></p>`. Nach einem Packversuch berechnet das Skript die Restmenge einmal und verwendet sie für Zeichnung und Text. Das Beispiel zeigt einzelne Hefte für einen kleinen Bestand.

```js
const regal = document.getElementById("lose-hefte");
const packstand = document.getElementById("packstand");

function zeigePackprobe(bestand, kartons, plaetzeProKarton) {
  const gepackt = Math.min(bestand, kartons * plaetzeProKarton);
  const rest = bestand - gepackt;
  const hefte = Array.from({ length: rest }, (_, i) => {
    const heft = document.createElementNS(regal.namespaceURI, "rect");
    heft.setAttribute("x", 12 + i * 10);
    heft.setAttribute("y", 24);
    heft.setAttribute("width", 7);
    heft.setAttribute("height", 18);
    heft.setAttribute("rx", 1);
    heft.setAttribute("fill", "none");
    heft.setAttribute("stroke", "#21676f");
    return heft;
  });
  regal.replaceChildren(...hefte);
  packstand.textContent = `${gepackt} von ${bestand} Heften gepackt. Im Regal: ${rest}.`;
}
```

Punkt in SVG ziehen, auch mit der Tastatur (`<svg id="feld" viewBox="0 0 400 300">` mit `<circle id="punkt" r="12" tabindex="0">`; in `style.css` `#feld { touch-action: none; }`, damit Ziehen auf Tablets nicht scrollt):

```js
const feld = document.getElementById("feld");
const punkt = document.getElementById("punkt");
function setze(x, y) {
  punkt.setAttribute("cx", x);
  punkt.setAttribute("cy", y);
}
punkt.addEventListener("pointerdown", event => punkt.setPointerCapture(event.pointerId));
punkt.addEventListener("pointermove", event => {
  if (!punkt.hasPointerCapture(event.pointerId)) return;
  const p = new DOMPoint(event.clientX, event.clientY).matrixTransform(feld.getScreenCTM().inverse());
  setze(Math.round(p.x / 20) * 20, Math.round(p.y / 20) * 20);
});
punkt.addEventListener("keydown", event => {
  const d = { ArrowLeft: [-20, 0], ArrowRight: [20, 0], ArrowUp: [0, -20], ArrowDown: [0, 20] }[event.key];
  if (!d) return;
  event.preventDefault();
  setze(+punkt.getAttribute("cx") + d[0], +punkt.getAttribute("cy") + d[1]);
});
```

Zeichenfläche: `const ctx = document.getElementById("flaeche").getContext("2d");` Setze `width` und `height` der Zeichenfläche passend zur Anzeigegröße und rechne Zeigerkoordinaten mit `getBoundingClientRect()` um.

Formel mit KaTeX: `katex.render("\\frac{3}{4}", document.getElementById("formel"));`

Funktionsgraph mit d3: `const x = d3.scaleLinear([-5, 5], [0, 400]);` und `d3.select("#achse-x").call(d3.axisBottom(x));` in einem `<g id="achse-x">`.

3D mit three.js: Erzeuge den Renderer mit `new THREE.WebGLRenderer({ canvas: document.getElementById("szene"), antialias: true })`, setze die Größe mit `renderer.setSize(breite, hoehe, false)` und zeichne in einer Schleife mit `requestAnimationFrame`. `OrbitControls` lassen die Szene mit Maus oder Finger drehen.

## Barrierearmut

Alles, was gezogen werden kann, braucht auch einen Weg mit der Tastatur (`tabindex="0"`, Pfeiltasten) und einen zugänglichen Namen (`aria-label`). Rückmeldungen stehen in einem Element mit `role="status"`. Prüfe die Übung mit `width` 390 wie auf einem Smartphone.

## Prüfen

`preview` startet die aktuelle Fassung in einem Browser und liefert Bildschirmfoto, Elementzustände und Laufzeitfehler. Mit `actions` probierst du die Übung aus:

- `{"action":"fill","id":"antwort","value":"12"}`, `{"action":"submit","id":"aufgabe"}`, `{"action":"click","id":"weiter"}`
- `{"action":"drag","id":"feld","from":[40,40],"to":[200,120]}`: zieht mit gedrückter Maus, Koordinaten in CSS-Pixeln relativ zur linken oberen Ecke des Elements
- `{"action":"click","id":"flaeche","at":[120,80]}`: klickt an eine Stelle im Element
- `{"action":"key","id":"punkt","value":"ArrowRight"}`: wählt das Element an und drückt eine Taste

Prüfe richtige und typische falsche Antworten und schau dir das Bildschirmfoto an. Inhalte von Zeichenflächen und 3D-Szenen siehst du nur dort. `check` prüft Paket und JavaScript-Syntax und zeigt gemeldete Laufzeitfehler der Workshop-Vorschau. Die Lehrkraft prüft die Übung zum Schluss in ihrer Vorschau.
