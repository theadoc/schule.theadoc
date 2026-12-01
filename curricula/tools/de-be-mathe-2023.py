"""Builds de-be-mathe-2023.json from the Rahmenlehrplan 1–10 Berlin/Brandenburg, Teil C Mathematik.

Usage: python3 -I curricula/tools/de-be-mathe-2023.py Teil_C_Mathematik.pdf > curricula/de-be-mathe-2023.json

The PDF ("Fachteil C Mathematik, amtliche Fassung 2023") is linked from
https://bildungsserver.berlin-brandenburg.de/rlp-online/c-faecher/mathematik/
(Teil_C_Mathematik_2015_10_13_Ma_14.08.2023_Berlin_23_11.pdf). Requires
pdftotext and pdftocairo (poppler).

The tree follows chapter 3 "Themen und Inhalte": Niveaustufe › Themenbereich ›
column of the table ("Zahlvorstellungen: Zahlen ordnen") › Inhalt. The tables
have no bullets, so the grey table cells drawn in the PDF give rows
(Niveaustufen) and columns, and a wider line gap separates two Inhalte. Lines
starting with a dash continue the Inhalt above. The Wahlpflichtfach (3.6) is
left out. Ids are stable hashes of the label path.
"""
import collections, hashlib, html, json, re, subprocess, sys

EDITION = "de-be-mathe-2023"
PAGES = range(38, 66)  # PDF pages of chapter 3.1–3.5
GREY = "85.490417%"  # fill of the table's header and Niveaustufe cells
LETTERS = (60, 90)  # x range of the Niveaustufe column
ITEM_GAP = 13  # line distance above which a new Inhalt starts (lines are ~11.5 apart)
# Inhalte whose formulas are typeset apart from the text, by their garbled start.
FORMULAS = {
    "Beschreiben von Aufgabenfamilien 5 + 3": "Beschreiben von Aufgabenfamilien (z. B. 5 + 3 = 8 | 3 + 5 = 8 | 8 – 5 = 3 | 8 – 3 = 5) unter Nutzung der Umkehroperationen und des Vertauschungsgesetzes (Kommutativgesetz) bei der Addition und Multiplikation",
    "Beschreiben des Messens als multiplikativen Vergleich": "Beschreiben des Messens als multiplikativen Vergleich (z. B. 5 cm = 5 ∙ 1 cm)",
    "Lösen einfacher Gleichungen mit Platzhaltern": "Lösen einfacher Gleichungen mit Platzhaltern (inhaltlich und unter Nutzung der Umkehroperationen) (z. B. □ + 5 = 8)",
    "Finden und Beschreiben von Zahlentermen mit gleichen Werten mithilfe der bekannten Rechengesetze": "Finden und Beschreiben von Zahlentermen mit gleichen Werten mithilfe der bekannten Rechengesetze (Kommutativ-, Assoziativ- und Distributivgesetz) (z. B. 12 ∙ 7 = 10 ∙ 7 + 2 ∙ 7)",
    "Wechseln der Darstellungsform für 1": "Wechseln der Darstellungsform für Ausdrücke der Form a⁻ⁿ = 1/aⁿ",
    "1 Nutzen des Zusammenhangs": "Nutzen des Zusammenhangs a⁻ⁿ = 1/aⁿ, um Potenzen mit negativen Exponenten auf bekannte Strukturen zurückzuführen",
    "Wechseln der Darstellungsform für c": "Wechseln der Darstellungsform für Ausdrücke der Form a^(c/d) = ᵈ√aᶜ",
    "Lösen von Gleichungen (auch quadratische Gleichungen der Form d = ax² + bx + c )": "Lösen von Gleichungen (auch quadratische Gleichungen der Form d = ax² + bx + c) durch systematisches Probieren, rechnerisch und grafisch",
}


def words(pdf, page):
    xml = subprocess.run(["pdftotext", "-f", str(page), "-l", str(page), "-bbox", "-enc", "UTF-8", pdf, "-"],
                         capture_output=True, text=True, check=True).stdout
    found = re.findall(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>', xml)
    return [(float(x0), float(y0), float(x1), float(y1), html.unescape(w)) for x0, y0, x1, y1, w in found]


def cells(pdf, page):
    """Grey rectangles of the page as (x0, y0, x1, y1)."""
    svg = subprocess.run(["pdftocairo", "-svg", "-f", str(page), "-l", str(page), pdf, "-"],
                         capture_output=True, text=True, check=True).stdout
    out = []
    for d in re.findall(r'<path[^>]*fill="rgb\(' + GREY + r'[^"]*"[^>]*d="([^"]*)"', svg):
        nums = [float(n) for n in re.findall(r"-?[\d.]+", d)]
        xs, ys = nums[0::2], nums[1::2]
        out.append((min(xs), min(ys), max(xs), max(ys)))
    return out


def clean(parts):
    text = ""
    for w in parts:
        if text.endswith("-") and w[:1].islower() and not w.startswith(("und", "oder", "bzw", "sowie")):
            text = text[:-1] + w
        else:
            text = f"{text} {w}".strip()
    text = re.sub(r"(\w)- (?=[A-ZÄÖÜ])", r"\1-", text)
    text = re.sub(r"\s*−\s*", " − ", text).replace(": − ", ": ").replace(" − ", "; ")
    return re.sub(r"\s+", " ", text).strip()


def lines(ws):
    """Words of one cell grouped into lines: [(y, [words])]."""
    out = []
    for x0, y0, x1, y1, w in sorted(ws, key=lambda w: (w[1], w[0])):
        if out and y0 - out[-1][0] <= 3:
            out[-1][1].append((x0, w))
            out[-1] = (y0, out[-1][1])  # a taller dash glyph starts above its text
        else:
            out.append((y0, [(x0, w)]))
    return [(y, [w for _, w in sorted(row)]) for y, row in out]


def items(ws):
    """Splits the words of one table cell into Inhalte."""
    out, last = [], None
    for y, row in lines(ws):
        dash = row[0] in ("−", "-") and out
        if last is None or (y - last > ITEM_GAP and not dash):
            out.append([])
        out[-1].extend(row)
        last = y
    texts = [clean(parts) for parts in out]
    texts = [next((fixed for start, fixed in FORMULAS.items() if t.startswith(start)), t) for t in texts]
    return [t for t in texts if t.strip("-–") ]  # "---" marks an empty cell


def tables(pdf):
    """Yields (Themenbereich, Niveaustufe, column heading, Inhalt)."""
    area = level = None
    for page in PAGES:
        ws = words(pdf, page)
        text = " ".join(w for *_, w in sorted(ws, key=lambda w: (round(w[1]), w[0])))
        if m := re.search(r"Themenbereich „([^“]+)“", text):
            area = m.group(1)
        rects = cells(pdf, page)
        # Niveaustufe rows: tall grey cells in the letter column.
        rows = sorted((y0, y1) for x0, y0, x1, y1 in rects if x1 < LETTERS[1] + 2 and y1 - y0 > 20)
        # Columns: the lowest row of grey header cells right of the letter column.
        heads = [r for r in rects if r[0] > LETTERS[1] - 6 and r[3] - r[1] > 8]
        body_top = max(r[3] for r in heads)
        columns = sorted({(round(r[0]), round(r[2])) for r in heads if abs(r[3] - body_top) < 1})
        columns = [c for c in columns if not any(o != c and c[0] <= o[0] and o[1] <= c[1] for o in columns)]
        column_top = min(r[1] for r in heads if abs(r[3] - body_top) < 1 and (round(r[0]), round(r[2])) in columns)
        group_cells = sorted({(round(r[0]), round(r[2]), round(r[1])) for r in heads if r[3] <= column_top + 1})

        def inside(w, x0, x1, y0, y1):
            return x0 - 1 <= w[0] < x1 and y0 - 1 <= w[1] < y1

        names = []
        for c0, c1 in columns:
            heading = clean([w[4] for w in sorted(ws, key=lambda w: (round(w[1]), w[0]))
                             if inside(w, c0, c1, column_top, body_top)])
            group = [g for g in group_cells if g[0] <= c0 + 1 and c1 <= g[1] + 1]
            if group:
                g0, g1, gy = group[-1]
                title = clean([w[4] for w in sorted(ws, key=lambda w: (round(w[1]), w[0]))
                               if inside(w, g0, g1, gy, column_top)])
                if title and title != heading:
                    heading = f"{title}: {heading}"
            names.append(heading)
        for y0, y1 in rows:
            if y1 <= body_top + 1:
                continue
            letter = [w[4] for w in ws if w[0] < LETTERS[1] and y0 <= w[1] < y1 and re.fullmatch(r"[A-H]", w[4])]
            level = letter[0] if letter else level
            for (c0, c1), name in zip(columns, names):
                for item in items([w for w in ws if inside(w, c0, c1, y0, y1)]):
                    yield area, level, name, item


def ident(*path):
    return "outline-entry-" + hashlib.sha256("/".join((EDITION,) + path).encode()).hexdigest()[:16]


def main(pdf):
    tree = collections.OrderedDict()
    for area, level, column, item in tables(pdf):
        tree.setdefault(level, collections.OrderedDict()).setdefault(area, collections.OrderedDict()) \
            .setdefault(column, []).append(item)
    entries = []

    def add(path, label, position, short=None):
        entry = {"id": ident(*path), "parent": ident(*path[:-1]) if len(path) > 1 else None,
                 "position": position, "label": label}
        if short:
            entry["short"] = short
        entries.append(entry)

    for g, level in enumerate(sorted(tree)):
        root = "Niveaustufe " + level
        add((root,), root, g, level)
        for a, (area, columns) in enumerate(tree[level].items()):
            add((root, area), area, a)
            for c, (column, contents) in enumerate(columns.items()):
                add((root, area, column), column, c)
                for i, item in enumerate(contents):
                    add((root, area, column, item), item, i)
    json.dump({
        "id": EDITION,
        "curriculum": "de-be-mathe",
        "title": "Rahmenlehrplan Jahrgangsstufen 1–10, Teil C Mathematik",
        "issuer": "Senatsverwaltung für Bildung, Jugend und Familie Berlin; Ministerium für Bildung, Jugend und Sport des Landes Brandenburg",
        "region": "DE-BE",
        "state": "Berlin-Brandenburg",
        "subject": "Mathematik",
        "schoolType": "Jahrgangsstufen 1–10",
        "levels": "Niveaustufe",
        "label": "Berlin-Brandenburg · Mathematik · Jahrgangsstufen 1–10 · 2023 · Themen und Inhalte (Kapitel 3)",
        "source": "https://bildungsserver.berlin-brandenburg.de/rlp-online/c-faecher/mathematik/",
        "entries": entries,
    }, sys.stdout, ensure_ascii=False, indent=2)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main(sys.argv[1])
