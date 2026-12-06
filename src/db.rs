use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, MutexGuard},
};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use crate::{Error, Result, project, token};

pub struct Db {
    conn: Mutex<Connection>,
    changes: tokio::sync::broadcast::Sender<Change>,
}

/// A draft, its placements, link or catalog listing changed. The workshop
/// subscribes to these so it follows edits made over MCP without polling.
#[derive(Clone, Debug)]
pub struct Change {
    pub teacher: String,
    pub draft: String,
}

const SCHEMA: &str = "
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
CREATE TABLE IF NOT EXISTS teachers (
    id TEXT PRIMARY KEY, email TEXT UNIQUE NOT NULL, password TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS invites (
    hash TEXT PRIMARY KEY, expires INTEGER NOT NULL, used_by TEXT REFERENCES teachers(id)
);
CREATE TABLE IF NOT EXISTS sessions (
    hash TEXT PRIMARY KEY, teacher TEXT NOT NULL REFERENCES teachers(id), expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS drafts (
    id TEXT PRIMARY KEY, teacher TEXT NOT NULL REFERENCES teachers(id),
    title TEXT NOT NULL, brief TEXT NOT NULL, files TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1, diagnostics TEXT
);
CREATE TABLE IF NOT EXISTS revisions (
    id TEXT PRIMARY KEY, draft TEXT NOT NULL REFERENCES drafts(id), title TEXT NOT NULL,
    progress_version INTEGER NOT NULL, package TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS links (
    id TEXT PRIMARY KEY, draft TEXT UNIQUE NOT NULL REFERENCES drafts(id),
    revision TEXT NOT NULL REFERENCES revisions(id),
    draft_version INTEGER NOT NULL, enabled INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS oauth_clients (
    id TEXT PRIMARY KEY, auth_method TEXT NOT NULL, secret_hash TEXT, name TEXT NOT NULL,
    redirects TEXT NOT NULL, created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS oauth_codes (
    hash TEXT PRIMARY KEY, client TEXT NOT NULL REFERENCES oauth_clients(id),
    teacher TEXT NOT NULL REFERENCES teachers(id), redirect TEXT NOT NULL,
    challenge TEXT NOT NULL, expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS oauth_tokens (
    hash TEXT PRIMARY KEY, kind TEXT NOT NULL, client TEXT NOT NULL REFERENCES oauth_clients(id),
    teacher TEXT NOT NULL REFERENCES teachers(id), expires INTEGER NOT NULL
);
";

pub type Files = BTreeMap<String, String>;

#[derive(Serialize)]
pub struct Draft {
    pub id: String,
    pub title: String,
    pub brief: String,
    pub version: i64,
    #[serde(skip)]
    pub files: Files,
    pub diagnostics: Option<String>,
}
#[derive(Serialize)]
pub struct Link {
    pub id: String,
    pub draft_version: i64,
    pub enabled: bool,
}

impl Db {
    pub fn open(path: &str) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        if let Some(parent) = Path::new(path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(SCHEMA)?;
        // Public name for catalog listings, added after the first deployments.
        let byline: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('teachers') WHERE name='byline')",
            [],
            |r| r.get(0),
        )?;
        if !byline {
            db.execute_batch("ALTER TABLE teachers ADD COLUMN byline TEXT")?;
        }
        crate::catalog::initialize(&mut db)?;
        Ok(Self {
            conn: Mutex::new(db),
            changes: tokio::sync::broadcast::channel(256).0,
        })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap()
    }

    /// Announces a change to the teacher's open workshops.
    pub fn changed(&self, teacher: &str, draft: &str) {
        // No receivers is fine: nobody has the workshop open.
        let _ = self.changes.send(Change {
            teacher: teacher.into(),
            draft: draft.into(),
        });
    }

    pub fn changes(&self) -> tokio::sync::broadcast::Receiver<Change> {
        self.changes.subscribe()
    }

    pub fn list(&self, teacher: &str) -> Result<Vec<Draft>> {
        let db = self.conn();
        let mut query = db.prepare(
            "SELECT id, title, brief, version, '{}' AS files, NULL AS diagnostics
                                    FROM drafts WHERE teacher = ?1 ORDER BY rowid DESC",
        )?;
        Ok(query
            .query_map([teacher], draft_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn draft(&self, teacher: &str, id: &str) -> Result<Draft> {
        self.conn().query_row(
            "SELECT id, title, brief, version, files, diagnostics FROM drafts WHERE teacher = ?1 AND id = ?2",
            params![teacher, id], draft_row,
        ).optional()?.ok_or_else(Error::missing)
    }

    pub fn create(
        &self,
        teacher: &str,
        title: &str,
        brief: &str,
        topic: Option<&str>,
    ) -> Result<String> {
        let title = title.trim();
        let brief = brief.trim();
        if title.is_empty() || title.chars().count() > 120 || brief.len() > 20_000 {
            return Err(Error::bad(
                "Der Titel braucht 1 bis 120 Zeichen, ein Auftrag höchstens 20.000 Byte.",
            ));
        }
        let id = token();
        let mut db = self.conn();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO drafts (id, teacher, title, brief, files) VALUES (?1, ?2, ?3, ?4, '{}')",
            params![id, teacher, title, brief],
        )?;
        if let Some(entry) = topic {
            if crate::curriculum::entry(entry).is_none()
                || crate::curriculum::children(entry).next().is_some()
            {
                return Err(Error::bad(
                    "Bitte wähle ein Lehrplanthema ohne Unterthemen.",
                ));
            }
            tx.execute(
                "INSERT INTO draft_curriculum_entries (draft, entry) VALUES (?1, ?2)",
                params![id, entry],
            )?;
        }
        tx.commit()?;
        self.changed(teacher, &id);
        Ok(id)
    }

    pub fn save_files(&self, teacher: &str, id: &str, version: i64, files: &Files) -> Result<i64> {
        let changed = self.conn().execute(
            "UPDATE drafts SET files = ?1, version = version + 1, diagnostics = NULL
             WHERE id = ?2 AND teacher = ?3 AND version = ?4",
            params![
                serde_json::to_string(files).map_err(Error::internal)?,
                id,
                teacher,
                version
            ],
        )?;
        if changed == 0 {
            return Err(stale());
        }
        self.changed(teacher, id);
        Ok(version + 1)
    }

    pub fn link(&self, teacher: &str, id: &str) -> Result<Option<Link>> {
        Ok(self.conn().query_row(
            "SELECT l.id, l.draft_version, l.enabled FROM links l JOIN drafts d ON d.id = l.draft
             WHERE d.teacher = ?1 AND d.id = ?2",
            params![teacher, id], |r| Ok(Link { id: r.get(0)?, draft_version: r.get(1)?, enabled: r.get(2)? }),
        ).optional()?)
    }

    pub fn publish(&self, teacher: &str, id: &str, version: i64) -> Result<String> {
        let draft = self.draft(teacher, id)?;
        if draft.version != version {
            return Err(stale());
        }
        if let Some(message) = draft.diagnostics {
            return Err(Error::bad(format!("Vorschau: {message}")));
        }
        let package = project::bundle(&draft.files).map_err(Error::bad)?;
        let packed = serde_json::to_string(&package).map_err(Error::internal)?;
        let mut db = self.conn();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: (i64, Option<String>) = tx.query_row(
            "SELECT version, diagnostics FROM drafts WHERE id = ?1 AND teacher = ?2",
            params![id, teacher],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if current.0 != version {
            return Err(stale());
        }
        if let Some(message) = current.1 {
            return Err(Error::bad(format!("Vorschau: {message}")));
        }
        let revision = token();
        tx.execute(
            "INSERT INTO revisions (id, draft, title, progress_version, package) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![revision, id, draft.title, package.progress_version, packed],
        )?;
        let link = tx.query_row(
            "INSERT INTO links (id, draft, revision, draft_version, enabled) VALUES (?1, ?2, ?3, ?4, 1)
             ON CONFLICT (draft) DO UPDATE SET revision = excluded.revision, draft_version = excluded.draft_version,
                 enabled = 1 RETURNING id",
            params![token(), id, revision, version], |r| r.get(0),
        )?;
        tx.commit()?;
        self.changed(teacher, id);
        Ok(link)
    }

    pub fn disable(&self, teacher: &str, id: &str) -> Result<()> {
        self.draft(teacher, id)?;
        self.conn()
            .execute("UPDATE links SET enabled = 0 WHERE draft = ?1", [id])?;
        self.changed(teacher, id);
        Ok(())
    }

    pub fn diagnostics(&self, teacher: &str, id: &str, version: i64, message: &str) -> Result<()> {
        if self.conn().execute(
            "UPDATE drafts SET diagnostics = ?1 WHERE id = ?2 AND teacher = ?3 AND version = ?4",
            params![message, id, teacher, version],
        )? == 0
        {
            self.draft(teacher, id)?;
            return Err(stale());
        }
        self.changed(teacher, id);
        Ok(())
    }
}

fn draft_row(r: &Row<'_>) -> rusqlite::Result<Draft> {
    let files = serde_json::from_str(&r.get::<_, String>(4)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Draft {
        id: r.get(0)?,
        title: r.get(1)?,
        brief: r.get(2)?,
        version: r.get(3)?,
        files,
        diagnostics: r.get(5)?,
    })
}

pub fn stale() -> Error {
    Error::conflict("Der Entwurf wurde geändert. Lade die aktuelle Version und versuche es erneut.")
}
