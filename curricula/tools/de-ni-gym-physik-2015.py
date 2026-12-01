"""Builds de-ni-gym-physik-2015.json from the Niedersachsen KC Naturwissenschaften.

Usage: python3 -I curricula/tools/de-ni-gym-physik-2015.py nw_gym_si_kc_druck.pdf > curricula/de-ni-gym-physik-2015.json

The PDF comes from https://cuvo.nibis.de/index.php?p=detail_view&docid=1061
(download "nw_gym_si_kc_druck.pdf"). Requires pdftotext (poppler).

The tree follows chapter 2.3.3 "Zusammenführung der Kompetenzbereiche":
Doppeljahrgang › Themenbereich › Fachwissen-Kompetenz. Bullets that only make
sense together with the previous one ("wenden diese Kenntnisse … an") are
joined to it with a semicolon. Ids are stable hashes of the label path.
"""
import collections, hashlib, html, json, re, subprocess, sys

EDITION = "de-ni-gym-physik-2015"
PAGES = range(30, 43)  # PDF pages of chapter 2.3.3
FACHWISSEN = (85, 258)  # x range of the first table column incl. bullets
FOLLOW_UP = re.compile(r"\b(diese[rsnm]?|damit|zugehörigen|auf diese Weise|dieser Grundlage)\b")


def words(pdf, page):
    xml = subprocess.run(["pdftotext", "-f", str(page), "-l", str(page), "-bbox", "-enc", "UTF-8", pdf, "-"],
                         capture_output=True, text=True, check=True).stdout
    found = re.findall(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="[\d.]+" yMax="[\d.]+">([^<]*)</word>', xml)
    return sorted(((float(y), float(x), html.unescape(w)) for x, y, w in found))


def lines(page_words):
    rows, top = {}, None
    for y, x, w in page_words:
        if top is None or y - top > 3:
            top = y
        rows.setdefault(top, []).append((x, w))
    return {y: " ".join(w for _, w in sorted(row)) for y, row in rows.items()}


def bullets(pdf):
    grade = topic = None
    for page in PAGES:
        page_words = words(pdf, page)
        rows = lines(page_words)
        for text in rows.values():
            if m := re.match(r"Doppel ?jahrgang (\d+/\d+): (.+)", text):
                grade, topic = m.group(1), m.group(2).strip()
        header = max(y for y, text in rows.items() if "Fachwissen" in text)
        current = None
        for y, x, w in page_words:
            if y <= header + 25 or not FACHWISSEN[0] <= x < FACHWISSEN[1]:
                continue
            if x < 100:  # bullet glyph
                current = []
                yield grade, topic, current
            elif current is not None:
                current.append(w)


def clean(parts):
    text = ""
    for w in parts:
        if text.endswith("-") and w[:1].islower() and not w.startswith(("und", "oder", "bzw")):
            text = text[:-1] + w
        else:
            text = f"{text} {w}".strip()
    text = re.sub(r"^[^a-zA-ZäöüÄÖÜ]+", "", text.rstrip("."))
    text = re.sub(r"(\w)- (?=[A-ZÄÖÜ])", r"\1-", text)
    return re.sub(r"/ (?=\w)", "/", text)


def ident(*path):
    return "outline-entry-" + hashlib.sha256("/".join((EDITION,) + path).encode()).hexdigest()[:16]


def main(pdf):
    tree = collections.OrderedDict()
    for grade, topic, parts in list(bullets(pdf)):
        items = tree.setdefault(grade, collections.OrderedDict()).setdefault(topic, [])
        text = clean(parts)
        if items and FOLLOW_UP.search(" ".join(text.split()[:4])):
            items[-1] += "; " + text
        else:
            items.append(text)
    entries = []
    for g, (grade, topics) in enumerate(tree.items()):
        entries.append({"id": ident(grade), "parent": None, "position": g, "label": "Doppelschuljahrgang " + grade,
                        "short": grade})
        for t, (topic, items) in enumerate(topics.items()):
            entries.append({"id": ident(grade, topic), "parent": ident(grade), "position": t, "label": topic})
            for i, item in enumerate(items):
                entries.append({"id": ident(grade, topic, item), "parent": ident(grade, topic), "position": i, "label": item})
    json.dump({
        "id": EDITION,
        "curriculum": "de-ni-gym-physik",
        "title": "Kerncurriculum Naturwissenschaften",
        "issuer": "Niedersächsisches Kultusministerium",
        "region": "DE-NI",
        "state": "Niedersachsen",
        "subject": "Physik",
        "schoolType": "Gymnasium",
        "levels": "Jahrgang",
        "label": "Niedersachsen · Physik · Gymnasium 5–10 · 2015 · Zusammenführung der Kompetenzbereiche (Kapitel 2.3.3)",
        "source": "https://cuvo.nibis.de/index.php?p=detail_view&docid=1061",
        "entries": entries,
    }, sys.stdout, ensure_ascii=False, indent=2)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main(sys.argv[1])
