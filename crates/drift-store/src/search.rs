//! Finds conversations by title and by what was said in them, for the one search box: titles first, ranked, then
//! conversations whose text holds the query, newest first, each with the message that matched. Subagents' own
//! conversations are left out; their work is reached through their parent. What was said is
//! looked up in the index of [`super::spoken`].

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::Store;
use super::spoken::runs;

/// Conversations returned for each kind of match.
const MAX_RESULTS: usize = 40;
/// Titles read before ranking.
const MAX_TITLES: i64 = 400;
/// Parts read for a query too short for the index.
const MAX_UNINDEXED: i64 = 3_000;
/// How many batches a search indexes first, so what was just said is found.
const CATCH_UP: usize = 5;
/// Characters kept on each side of a match.
const EXCERPT_RADIUS: usize = 70;
const MIN_QUERY_CHARS: usize = 2;
const MAX_QUERY_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub session_id: String,
    pub workspace_id: String,
    pub title: String,
    pub updated_at: i64,
    pub archived: bool,
    /// For a match in the text: the message it is in, and one line around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
}

/// Escapes the wildcards `LIKE` would read, so a query matches as typed.
fn escape_like(query: &str) -> String {
    let mut escaped = String::with_capacity(query.len());
    for character in query.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// The prose of a part's JSON, or `None` for a part that carries none.
pub(super) fn part_text(data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let object = value.as_object()?;
    match object.get("type")?.as_str()? {
        "text" | "reasoning" => Some(object.get("text")?.as_str()?.to_string()),
        _ => None,
    }
}

/// One line around the first case-insensitive occurrence of `query`.
fn excerpt(text: &str, query: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let found = collapsed.to_lowercase().find(&query.to_lowercase());
    let Some(found) = found else {
        return collapsed.chars().take(EXCERPT_RADIUS * 2).collect();
    };
    // Lowercasing can change a character's width, so the match is mapped back before cropping.
    let mut lowered = 0;
    let start = collapsed
        .chars()
        .position(|character| {
            lowered += character.to_lowercase().map(char::len_utf8).sum::<usize>();
            lowered > found
        })
        .unwrap_or(0);
    let begin = start.saturating_sub(EXCERPT_RADIUS);
    let length = query.chars().count() + EXCERPT_RADIUS * 2;
    let mut window: String = collapsed.chars().skip(begin).take(length).collect();
    if begin > 0 {
        window.insert(0, '\u{2026}');
    }
    if start + query.chars().count() + EXCERPT_RADIUS < collapsed.chars().count() {
        window.push('\u{2026}');
    }
    window
}

/// A title that starts with the query first, then one with a word starting with it, then any other.
fn rank(title: &str, query: &str) -> u8 {
    let title = title.to_lowercase();
    if title.starts_with(query) {
        return 0;
    }
    let at_word = title.match_indices(query).any(|(at, _)| {
        title[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric())
    });
    if at_word { 1 } else { 2 }
}

impl Store {
    /// Conversations whose title or text holds `query`, in one workspace or in every one on the sidebar.
    pub fn search(&self, query: &str, workspace_id: Option<&str>) -> rusqlite::Result<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.chars().count() < MIN_QUERY_CHARS {
            return Ok(Vec::new());
        }
        let needle: String = trimmed.chars().take(MAX_QUERY_CHARS).collect();
        for _ in 0..CATCH_UP {
            if !self.index_spoken()? {
                break;
            }
        }
        let conn = self.read();
        let mut hits = titles(&conn, &needle, workspace_id)?;
        let titled: Vec<String> = hits.iter().map(|hit| hit.session_id.clone()).collect();
        hits.extend(
            said(&conn, &needle, workspace_id)?
                .into_iter()
                .filter(|hit| !titled.contains(&hit.session_id)),
        );
        Ok(hits)
    }
}

const SCOPE: &str = "session.visibility = 'sibling' AND workspace.removed_at IS NULL
                     AND (?1 IS NULL OR session.workspace_id = ?1)";

fn titles(conn: &Connection, needle: &str, workspace_id: Option<&str>) -> rusqlite::Result<Vec<SearchHit>> {
    let pattern = format!("%{}%", escape_like(needle));
    let mut statement = conn.prepare_cached(&format!(
        "SELECT session.id, session.workspace_id, session.title, session.updated_at, session.archived_at IS NOT NULL
         FROM session JOIN workspace ON workspace.id = session.workspace_id
         WHERE {SCOPE} AND session.title LIKE ?2 ESCAPE '\\'
         ORDER BY session.updated_at DESC LIMIT ?3"
    ))?;
    let rows = statement.query_map(rusqlite::params![workspace_id, pattern, MAX_TITLES], |row| {
        Ok(SearchHit {
            session_id: row.get(0)?,
            workspace_id: row.get(1)?,
            title: row.get(2)?,
            updated_at: row.get(3)?,
            archived: row.get(4)?,
            message_id: None,
            excerpt: None,
        })
    })?;
    let mut hits = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let lowered = needle.to_lowercase();
    hits.sort_by_key(|hit| rank(&hit.title, &lowered));
    hits.truncate(MAX_RESULTS);
    Ok(hits)
}

/// The parts that may hold `needle`, newest conversation first and each in its own order: those with every run of
/// characters it has, or, for one too short to have any, the newest ones.
fn candidates(conn: &Connection, needle: &str, workspace_id: Option<&str>) -> rusqlite::Result<Vec<(String, String)>> {
    let runs = runs(needle);
    let (from, limit) = match runs {
        Some(_) => ("spoken_runs(?3) JOIN spoken ON spoken.id = spoken_runs.rowid", i64::MAX),
        None => ("spoken", MAX_UNINDEXED),
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT session.id, spoken.part_id
         FROM {from}
         JOIN session ON session.id = spoken.session_id
         JOIN workspace ON workspace.id = session.workspace_id
         WHERE {SCOPE} AND ?3 IS ?3
         ORDER BY session.updated_at DESC, session.id, spoken.part_id
         LIMIT ?2"
    ))?;
    let rows = statement.query_map(rusqlite::params![workspace_id, limit, runs], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    rows.collect()
}

fn said(conn: &Connection, needle: &str, workspace_id: Option<&str>) -> rusqlite::Result<Vec<SearchHit>> {
    let lowered = needle.to_lowercase();
    let mut part = conn.prepare_cached(
        "SELECT session.id, session.workspace_id, session.title, session.updated_at, session.archived_at IS NOT NULL,
                part.message_id, part.json
         FROM part JOIN session ON session.id = part.session_id WHERE part.id = ?1",
    )?;
    let mut hits: Vec<SearchHit> = Vec::new();
    for (session, id) in candidates(conn, needle, workspace_id)? {
        if hits.last().is_some_and(|found| found.session_id == session) {
            continue;
        }
        let read = part.query_row([&id], |row| {
            let hit = SearchHit {
                session_id: row.get(0)?,
                workspace_id: row.get(1)?,
                title: row.get(2)?,
                updated_at: row.get(3)?,
                archived: row.get(4)?,
                message_id: row.get(5)?,
                excerpt: None,
            };
            Ok((hit, row.get::<_, String>(6)?))
        });
        let Some((mut hit, json)) = read.optional()? else {
            continue;
        };
        // Having every run is not having them in a row.
        let Some(text) = part_text(&json).filter(|text| text.to_lowercase().contains(&lowered)) else {
            continue;
        };
        hit.excerpt = Some(excerpt(&text, needle));
        hits.push(hit);
        if hits.len() >= MAX_RESULTS {
            break;
        }
    }
    Ok(hits)
}

#[cfg(test)]
#[path = "tests/search.rs"]
mod tests;
