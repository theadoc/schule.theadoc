"""Builds de-ni-sek1-franzoesisch-2025.json from the Niedersachsen KC Französisch Sek I.

Usage: python3 -I curricula/tools/de-ni-sek1-franzoesisch-2025.py kc_franzoesisch.pdf > curricula/de-ni-sek1-franzoesisch-2025.json

The PDF comes from https://cuvo.nibis.de/index.php?p=detail_view&docid=2235
("KC Französisch_Sek I_6-10_2025.pdf", gültig ab 01.08.2025). Requires pdftotext (poppler).

The KC sets target levels for the end of Schuljahrgang 7 (A1), 9 (A2) and
10 (A2, in Teilen B1); these are the roots. Below each root:
- the Themenfelder of chapter 2.2 › Thema › inhaltliche Aspekte (the column
  "Schuljahrgänge 8 bis 10" appears under both 8/9 and 10),
- the competence tables of chapter 3.1 and 3.2.2 (one column per level),
- the Lexiko-Grammatik tables of chapter 3.2.1 (one page per level, one
  column each for Wortschatz, lexiko-grammatische Einheiten, Grammatik).
Lernstrategien, Textsorten and the ungraded chapters 3.3–3.7 are left out.
Ids are stable hashes of the label path.
"""
import collections, hashlib, html, json, re, subprocess, sys

EDITION = "de-ni-sek1-franzoesisch-2025"
THEMES = range(8, 10)  # PDF pages of the Themenfelder (chapter 2.2)
COMPETENCES = range(14, 31)  # PDF pages of chapter 3.1–3.2.2
LEVELS = {"7": ("Schuljahrgänge 6/7 (A1)", "6/7"), "9": ("Schuljahrgänge 8/9 (A2)", "8/9"),
          "10": ("Schuljahrgang 10 (A2, in Teilen B1)", "10")}
SECTIONS = {"3.1.1": "Hörverstehen und audiovisuelles Verstehen", "3.1.2": "Leseverstehen",
            "3.1.3": "Sprechen", "3.1.4": "Schreiben", "3.1.5": "Sprachmittlung",
            "3.2.1": "Lexiko-Grammatik", "3.2.2": "Aussprache und Intonation", "3.2.3": None}
SPEAKING = {"An Gesprächen teilnehmen": "Sprechen: an Gesprächen teilnehmen",
            "Zusammenhängendes monologisches Sprechen": "Sprechen: zusammenhängendes monologisches Sprechen"}
LEXICO = ["Wortschatz", "Lexiko-grammatische Einheiten", "Grammatik"]
STOP = re.compile(r"^(Mögliche Textsorten|Lernstrategien|Digitale Lernstrategien)")


def words(pdf, page):
    xml = subprocess.run(["pdftotext", "-f", str(page), "-l", str(page), "-bbox", "-enc", "UTF-8", pdf, "-"],
                         capture_output=True, text=True, check=True).stdout
    found = re.findall(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="[\d.]+" yMax="[\d.]+">([^<]*)</word>', xml)
    # Bullet glyphs sit slightly lower than their text; lift them onto its line.
    return sorted((float(y) - (2 if w == "•" else 0), float(x), html.unescape(w))
                  for x, y, w in found if float(x) > 50)


def rows(page_words):
    """Words grouped into lines: [(y, [(x, word), …])]."""
    out, top = [], None
    for y, x, w in page_words:
        if top is None or y - top > 3:
            top = y
            out.append((y, []))
        out[-1][1].append((x, w))
    return [(y, sorted(row)) for y, row in out]


def column(x):
    return 0 if x < 295 else 1 if x < 525 else 2


def clean(parts):
    text = ""
    for w in parts:
        if text.endswith("-") and w[:1].islower() and not w.startswith(("und", "oder", "bzw")):
            text = text[:-1] + w
        else:
            text = f"{text} {w}".strip()
    text = re.sub(r"\s+([,.])", r"\1", text).strip()
    text = re.sub(r"(?<!z\. B)(?<!\.)[,.]$", "", text).strip()
    text = re.sub(r"(\w)- (?=[A-ZÄÖÜ])", r"\1-", text)
    return re.sub(r"/ (?=\w)", "/", text)


def competences(pdf):
    """Yields (level, area, item) from the tables of chapter 3."""
    section = level = None
    active, current = False, [None, None, None]
    items = []  # (level, area, parts, subitems)
    for page in COMPETENCES:
        for _, row in rows(words(pdf, page)):
            text = " ".join(w for _, w in row)
            if m := re.match(r"(3\.\d(?:\.\d)?) ", text):
                section, active = SECTIONS.get(m.group(1)), False
                continue
            if text in SPEAKING:
                section, active = SPEAKING[text], False
                continue
            if text.startswith("_____"):
                break  # footnotes until the end of the page; the table goes on
            if STOP.match(text):
                active = False
                continue
            if m := re.match(r"Am Ende von (?:Schul)?[Jj]ahrgang (\d+)$", text):
                level = m.group(1)  # Lexiko-Grammatik: one level per page
            if text.startswith(("Am Ende von", "Zielniveau")):
                active, current = section is not None, [None, None, None]
                continue
            if text.startswith(("Die Lernenden", "Repertoire an", "Wortschatz")):
                current = [None, None, None]
                continue
            if not active:
                continue
            for x, w in row:
                col = column(x)
                if w == "•":
                    if section == "Lexiko-Grammatik":
                        area, lvl = LEXICO[col], level
                    else:
                        area, lvl = section, ["7", "9", "10"][col]
                    current[col] = (lvl, area, [], [])
                    items.append(current[col])
                elif current[col] is None:
                    continue
                elif w == "o" and x == min(px for px, _ in row if column(px) == col):
                    current[col][3].append([])  # sub-bullet: first word of its column on the line
                elif current[col][3]:
                    current[col][3][-1].append(w)
                else:
                    current[col][2].append(w)
    for lvl, area, parts, subs in items:
        text = clean(parts)
        if subs:
            text += " " + "; ".join(clean(s) for s in subs)
        yield lvl, area, text


def themes(pdf):
    """Yields (Themenfeld, Thema, column, aspect) from chapter 2.2."""
    for page in THEMES:
        field = None
        lines = []  # (y, Thema words, [bullet starts/words per column])
        for y, row in rows(words(pdf, page)):
            text = " ".join(w for _, w in row)
            if m := re.match(r"Themenfeld \d: (.+)", text):
                if field:
                    yield from table(field, lines)
                field, lines = m.group(1), []
                continue
            if field is None or text.startswith(("inhaltliche", "Thema", "(verbindlich)", "Schuljahrgänge")):
                continue
            if text.startswith("_") or y > 700:
                break
            lines.append((y, row))
        if field:
            yield from table(field, lines)


def table(field, lines):
    """Splits one Themenfeld table into Themen by vertical gaps between rows."""
    groups, last = [], None
    for y, row in lines:
        if last is None or y - last > 18:
            groups.append([])
        groups[-1].append((y, row))
        last = y
    # Bullet glyphs can sit on their own line between text lines; merge such
    # groups into a neighbour so that each group holds one Thema.
    themed = []
    for group in groups:
        has_theme = any(x < 185 for _, row in group for x, _ in row)
        has_text = any(x >= 185 and w != "•" for _, row in group for x, w in row)
        if themed and not (has_theme and has_text and themed[-1][1]):
            themed[-1][0].extend(group)
            themed[-1][1] = themed[-1][1] or has_theme
        else:
            themed.append([group, has_theme])
    for group, _ in themed:
        thema = clean([w for _, row in group for x, w in row if x < 185])
        columns = [[], []]
        for _, row in group:
            for x, w in row:
                if x < 185:
                    continue
                col = 0 if x < 370 else 1
                if w == "•":
                    columns[col].append([])
                elif columns[col]:
                    columns[col][-1].append(w)
        for col, bullets in enumerate(columns):
            for parts in bullets:
                if parts:
                    yield field, thema, col, clean(parts)


def ident(*path):
    return "outline-entry-" + hashlib.sha256("/".join((EDITION,) + path).encode()).hexdigest()[:16]


def main(pdf):
    tree = collections.OrderedDict((level, collections.OrderedDict()) for level in LEVELS)
    for field, thema, col, aspect in themes(pdf):
        for level in (["7"] if col == 0 else ["9", "10"]):
            key = "Themenfeld: " + field
            tree[level].setdefault(key, collections.OrderedDict()).setdefault(thema, []).append(aspect)
    for level, area, item in competences(pdf):
        tree[level].setdefault(area, []).append(item)
    entries = []

    def add(path, label, position, short=None):
        entry = {"id": ident(*path), "parent": ident(*path[:-1]) if len(path) > 1 else None,
                 "position": position, "label": label}
        if short:
            entry["short"] = short
        entries.append(entry)

    for g, (level, areas) in enumerate(tree.items()):
        label, short = LEVELS[level]
        add((label,), label, g, short)
        for a, (area, content) in enumerate(areas.items()):
            add((label, area), area, a)
            if isinstance(content, dict):
                for t, (thema, aspects) in enumerate(content.items()):
                    add((label, area, thema), thema, t)
                    for i, aspect in enumerate(aspects):
                        add((label, area, thema, aspect), aspect, i)
            else:
                for i, item in enumerate(content):
                    add((label, area, item), item, i)
    json.dump({
        "id": EDITION,
        "curriculum": "de-ni-sek1-franzoesisch",
        "title": "Kerncurriculum Französisch für die Schulformen des Sekundarbereichs I",
        "issuer": "Niedersächsisches Kultusministerium",
        "region": "DE-NI",
        "state": "Niedersachsen",
        "subject": "Französisch",
        "schoolType": "Sekundarbereich I",
        "levels": "Jahrgang",
        "label": "Niedersachsen · Französisch · Sek I 6–10 · 2025 · Themenfelder (Kapitel 2.2) und erwartete Kompetenzen (Kapitel 3)",
        "source": "https://cuvo.nibis.de/index.php?p=detail_view&docid=2235",
        "entries": entries,
    }, sys.stdout, ensure_ascii=False, indent=2)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main(sys.argv[1])
