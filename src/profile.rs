//! A teacher's own settings: the public name for catalog listings and the
//! curricula ("Meine Kerncurricula") the workshop offers first. Later, school
//! and teacher curricula join the same selection.

use axum::{Json, Router, extract::State, http::HeaderMap, routing::get};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{
    App, Error, Result,
    auth::{self, Teacher},
    curriculum,
};

#[derive(Serialize)]
pub struct Profile {
    /// Public name shown on catalog listings.
    pub byline: String,
    /// Edition ids in bundle order.
    pub editions: Vec<String>,
    /// False while the teacher has not chosen editions yet and `editions` is a guess.
    pub chosen: bool,
}

pub fn load(db: &Connection, teacher: &str) -> Result<Profile> {
    let byline: Option<String> = db
        .query_row("SELECT byline FROM teachers WHERE id=?1", [teacher], |r| {
            r.get(0)
        })
        .optional()?
        .flatten();
    let mut query = db.prepare("SELECT edition FROM teacher_editions WHERE teacher=?1")?;
    let mut mine: Vec<String> = query
        .query_map([teacher], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let chosen = !mine.is_empty();
    if !chosen {
        // Until the teacher chooses: the curricula of their placed drafts, else all.
        let mut query = db.prepare(
            "SELECT DISTINCT e.edition FROM draft_curriculum_entries p
             JOIN drafts d ON d.id=p.draft JOIN curriculum_entries e ON e.id=p.entry
             WHERE d.teacher=?1",
        )?;
        mine = query
            .query_map([teacher], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    let editions = curriculum::editions()
        .iter()
        .filter(|e| mine.is_empty() || mine.contains(&e.id))
        .map(|e| e.id.clone())
        .collect();
    Ok(Profile {
        byline: byline.unwrap_or_default(),
        editions,
        chosen,
    })
}

/// A trimmed public name of 1–100 characters.
pub fn valid_byline(byline: &str) -> Result<&str> {
    let byline = byline.trim();
    if byline.is_empty() || byline.chars().count() > 100 {
        return Err(Error::bad(
            "Der öffentliche Name braucht 1 bis 100 Zeichen.",
        ));
    }
    Ok(byline)
}

pub fn set_byline(db: &Connection, teacher: &str, byline: &str) -> Result<()> {
    db.execute(
        "UPDATE teachers SET byline=?1 WHERE id=?2",
        params![valid_byline(byline)?, teacher],
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct Update {
    byline: Option<String>,
    editions: Option<Vec<String>>,
}

async fn show(State(app): State<App>, Teacher(teacher): Teacher) -> Result<Json<Profile>> {
    Ok(Json(load(&app.db.conn(), &teacher)?))
}

/// Changes the given fields; an empty byline clears it.
async fn update(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Json(data): Json<Update>,
) -> Result<Json<Profile>> {
    auth::cookie_mutation(&app, &headers)?;
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match data.byline.as_deref().map(str::trim) {
        Some("") => {
            tx.execute("UPDATE teachers SET byline=NULL WHERE id=?1", [&teacher])?;
        }
        Some(byline) => set_byline(&tx, &teacher, byline)?,
        None => {}
    }
    if let Some(editions) = data.editions {
        if editions.is_empty() {
            return Err(Error::bad("Wähle mindestens ein Kerncurriculum."));
        }
        tx.execute("DELETE FROM teacher_editions WHERE teacher=?1", [&teacher])?;
        for edition in editions {
            if !curriculum::editions().iter().any(|e| e.id == edition) {
                return Err(Error::bad(format!("Unbekanntes Kerncurriculum: {edition}")));
            }
            tx.execute(
                "INSERT OR IGNORE INTO teacher_editions VALUES (?1,?2)",
                params![teacher, edition],
            )?;
        }
    }
    tx.commit()?;
    Ok(Json(load(&db, &teacher)?))
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/profile", get(show).put(update))
}
