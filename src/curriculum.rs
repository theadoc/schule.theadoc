//! Bundled curricula (Kerncurricula) as read-only reference data.
//!
//! Each file in `curricula/` describes one edition of a curriculum and its
//! topic tree. The files are compiled into the binary and indexed in memory.
//! `sync` mirrors them into SQLite so that placements keep referential
//! integrity; all lookups and tree walks use the in-memory index.

use std::{collections::HashMap, sync::LazyLock};

use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

const SOURCES: [&str; 4] = [
    include_str!("../curricula/de-be-mathe-2023.json"),
    include_str!("../curricula/de-ni-gym-mathe-2015.json"),
    include_str!("../curricula/de-ni-gym-physik-2015.json"),
    include_str!("../curricula/de-ni-sek1-franzoesisch-2025.json"),
];

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edition {
    pub id: String,
    #[serde(skip_serializing)]
    pub curriculum: String,
    #[serde(skip_serializing)]
    pub title: String,
    #[serde(skip_serializing)]
    pub issuer: String,
    #[serde(skip_serializing)]
    pub region: String,
    /// The Land as teachers name it: "Niedersachsen", "Berlin-Brandenburg".
    pub state: String,
    pub subject: String,
    pub school_type: String,
    /// What the top-level entries are: "Jahrgang", "Niveaustufe".
    pub levels: String,
    /// Subject, plus the Land when another curriculum has the same subject.
    #[serde(skip_deserializing)]
    pub name: String,
    pub label: String,
    pub source: String,
    #[serde(skip_serializing)]
    pub entries: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
pub struct Entry {
    pub id: String,
    #[serde(default)]
    pub edition: String,
    pub parent: Option<String>,
    pub position: u32,
    pub label: String,
    /// Short label for breadcrumbs, e.g. "5/6" for "Doppelschuljahrgang 5/6".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
}

impl Entry {
    pub fn short(&self) -> &str {
        self.short.as_deref().unwrap_or(&self.label)
    }
}

pub struct Index {
    editions: Vec<Edition>,
    entries: HashMap<String, (usize, usize)>,
    children: HashMap<String, Vec<(usize, usize)>>,
}

static INDEX: LazyLock<Index> = LazyLock::new(|| {
    let mut editions: Vec<Edition> = SOURCES
        .iter()
        .map(|source| serde_json::from_str(source).expect("bundled curriculum is valid JSON"))
        .collect();
    editions.sort_by(|a, b| (&a.subject, &a.state).cmp(&(&b.subject, &b.state)));
    let subjects: Vec<String> = editions.iter().map(|e| e.subject.clone()).collect();
    for edition in &mut editions {
        let shared = subjects.iter().filter(|s| **s == edition.subject).count() > 1;
        edition.name = if shared {
            format!("{} · {}", edition.subject, edition.state)
        } else {
            edition.subject.clone()
        };
    }
    let mut entries = HashMap::new();
    let mut children: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (e, edition) in editions.iter_mut().enumerate() {
        for (i, entry) in edition.entries.iter_mut().enumerate() {
            entry.edition = edition.id.clone();
            let previous = entries.insert(entry.id.clone(), (e, i));
            assert!(
                previous.is_none(),
                "duplicate curriculum entry {}",
                entry.id
            );
            let parent = entry.parent.clone().unwrap_or_else(|| edition.id.clone());
            children.entry(parent).or_default().push((e, i));
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|&(e, i)| editions[e].entries[i].position);
    }
    Index {
        editions,
        entries,
        children,
    }
});

pub fn editions() -> &'static [Edition] {
    &INDEX.editions
}

pub fn entry(id: &str) -> Option<&'static Entry> {
    INDEX
        .entries
        .get(id)
        .map(|&(e, i)| &INDEX.editions[e].entries[i])
}

/// The edition with this id, or the edition an entry belongs to.
pub fn edition(id: &str) -> Option<&'static Edition> {
    INDEX
        .editions
        .iter()
        .find(|e| e.id == id)
        .or_else(|| INDEX.entries.get(id).map(|&(e, _)| &INDEX.editions[e]))
}

/// Child entries of an edition (its roots) or of an entry, in curriculum order.
pub fn children(id: &str) -> impl Iterator<Item = &'static Entry> {
    INDEX
        .children
        .get(id)
        .into_iter()
        .flatten()
        .map(|&(e, i)| &INDEX.editions[e].entries[i])
}

/// Every entry in tree order (editions by subject, then pre-order).
pub fn all() -> Vec<&'static Entry> {
    fn walk(id: &str, out: &mut Vec<&'static Entry>) {
        for child in children(id) {
            out.push(child);
            walk(&child.id, out);
        }
    }
    let mut out = Vec::new();
    for edition in editions() {
        walk(&edition.id, &mut out);
    }
    out
}

/// The entry itself, then its parents up to the root.
pub fn ancestors(id: &str) -> impl Iterator<Item = &'static Entry> {
    std::iter::successors(entry(id), |e| e.parent.as_deref().and_then(entry))
}

/// Whether `id` lies within `scope`, which is an edition or an entry id.
pub fn within(id: &str, scope: &str) -> bool {
    ancestors(id).any(|e| e.id == scope || e.edition == scope)
}

/// "Physik › 5/6 › Dauermagnete" for an entry, or the edition's name.
pub fn breadcrumb(id: &str) -> Option<String> {
    let edition = edition(id)?;
    let mut parts: Vec<&str> = ancestors(id).map(Entry::short).collect();
    parts.push(&edition.name);
    parts.reverse();
    Some(parts.join(" › "))
}

/// Entries whose breadcrumb contains every word of `query` (case-insensitive),
/// optionally limited to a scope (edition or entry), in curriculum order.
pub fn search(query: &str, scope: Option<&str>) -> Vec<&'static Entry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all()
        .into_iter()
        .filter(|e| scope.is_none_or(|s| e.id != s && within(&e.id, s)))
        .filter(|e| {
            let path = breadcrumb(&e.id).unwrap_or_default().to_lowercase();
            words.iter().all(|w| path.contains(w.as_str()))
        })
        .collect()
}

/// Mirrors the bundled curricula into SQLite. Labels and positions follow the
/// bundled files; entries that disappeared from them stay so that existing
/// placements remain valid.
pub fn sync(db: &mut Connection) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for edition in editions() {
        tx.execute(
            "INSERT INTO curricula VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET
            title=excluded.title, issuer=excluded.issuer, region=excluded.region,
            subject=excluded.subject, school_type=excluded.school_type",
            params![
                edition.curriculum,
                edition.title,
                edition.issuer,
                edition.region,
                edition.subject,
                edition.school_type
            ],
        )?;
        tx.execute(
            "INSERT INTO curriculum_editions VALUES (?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET
            curriculum=excluded.curriculum, label=excluded.label, source=excluded.source",
            params![
                edition.id,
                edition.curriculum,
                edition.label,
                edition.source
            ],
        )?;
    }
    // Parents before children so that the foreign key on `parent` holds.
    for entry in all() {
        tx.execute(
            "INSERT INTO curriculum_entries VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET
            edition=excluded.edition, parent=excluded.parent,
            position=excluded.position, label=excluded.label",
            params![
                entry.id,
                entry.edition,
                entry.parent,
                entry.position,
                entry.label
            ],
        )?;
    }
    tx.commit()
}
