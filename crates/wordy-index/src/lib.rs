//! wordy-index: a derived SQLite index over a project. Safe to delete; rebuilt
//! from the Loro document. Holds per-node word counts, backlinks (explicit
//! link marks and auto-detected mentions) and an FTS5 index of bodies
//! and sheet details.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use rusqlite::{params, Connection};
use wordy_doc::{Matcher, Node, Paragraphs, Project, TreeID};

pub const FILE_NAME: &str = "index.sqlite";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Explicit,
    Auto,
}

impl LinkKind {
    fn as_str(self) -> &'static str {
        match self {
            LinkKind::Explicit => "explicit",
            LinkKind::Auto => "auto",
        }
    }
    fn parse(s: &str) -> LinkKind {
        if s == "explicit" {
            LinkKind::Explicit
        } else {
            LinkKind::Auto
        }
    }
}

/// One node that references an entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlink {
    pub node: TreeID,
    pub title: String,
    pub space: String,
    pub kind: LinkKind,
    /// How often the text names the entity: links plus unlinked mentions.
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub node: TreeID,
    pub title: String,
    pub space: String,
    pub snippet: String,
}

pub struct Index {
    conn: Connection,
}

/// Raise when a table in [`SCHEMA`] changes shape, so older files get the new one.
const SCHEMA_VERSION: i64 = 1;

/// Not "nodes": that table had more columns once, and an older Wordy
/// opening the same file still expects them.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pages (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    space TEXT NOT NULL,
    title TEXT NOT NULL,
    words INTEGER NOT NULL,
    updated INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS backlinks (
    entity_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (entity_id, node_id, kind)
);
CREATE INDEX IF NOT EXISTS backlinks_node ON backlinks(node_id);
CREATE VIRTUAL TABLE IF NOT EXISTS fts_body USING fts5(id UNINDEXED, title, body, details, tokenize='unicode61');
";

impl Index {
    pub fn open(dir: &Path) -> Result<Self> {
        let conn = Connection::open(dir.join(FILE_NAME))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        Self::with_conn(conn)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with_conn(Connection::open_in_memory()?)
    }

    fn with_conn(conn: Connection) -> Result<Self> {
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            conn.execute_batch("DROP TABLE IF EXISTS fts_body;")?;
        }
        conn.execute_batch("DROP TABLE IF EXISTS nodes; DROP TABLE IF EXISTS tags; DROP TABLE IF EXISTS daily_words;")?;
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self { conn })
    }

    /// Drop everything derived and re-index every live node.
    pub fn rebuild(&mut self, project: &Project, matcher: &Matcher) -> Result<()> {
        let started = std::time::Instant::now();
        let tx = self.conn.transaction()?;
        tx.execute_batch("DELETE FROM pages; DELETE FROM backlinks; DELETE FROM fts_body;")?;
        let mut n = 0usize;
        for id in project.all_nodes() {
            if let Ok(node) = project.node(id) {
                index_node(&tx, project, &node, matcher)?;
                n += 1;
            }
        }
        tx.commit()?;
        tracing::debug!("index rebuilt: {n} nodes in {:?}", started.elapsed());
        Ok(())
    }

    /// Re-index one node (after its body or metadata changed).
    pub fn update_node(&mut self, project: &Project, id: TreeID, matcher: &Matcher) -> Result<()> {
        let tx = self.conn.transaction()?;
        remove_node(&tx, id)?;
        if project.is_live(id) {
            if let Ok(node) = project.node(id) {
                index_node(&tx, project, &node, matcher)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_node(&mut self, id: TreeID) -> Result<()> {
        let tx = self.conn.transaction()?;
        remove_node(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Nodes referencing `entity`, explicit links first, then by title.
    pub fn appears_in(&self, entity: TreeID) -> Result<Vec<Backlink>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.node_id, n.title, n.space, b.kind, b.count FROM backlinks b
             JOIN pages n ON n.id = b.node_id
             WHERE b.entity_id = ?1
             ORDER BY CASE b.kind WHEN 'explicit' THEN 0 ELSE 1 END, n.space, n.title",
        )?;
        let rows = stmt.query_map(params![entity.to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, space, kind, count) = row?;
            if let Ok(node) = TreeID::try_from(id.as_str()) {
                out.push(Backlink {
                    node,
                    title,
                    space,
                    kind: LinkKind::parse(&kind),
                    count,
                });
            }
        }
        // Merge explicit+auto rows for the same node into one entry.
        let mut merged: Vec<Backlink> = Vec::new();
        for b in out {
            if let Some(m) = merged.iter_mut().find(|m| m.node == b.node) {
                m.count += b.count;
                if b.kind == LinkKind::Explicit {
                    m.kind = LinkKind::Explicit;
                }
            } else {
                merged.push(b);
            }
        }
        Ok(merged)
    }

    /// Entities a node references (for "mentions" filters).
    pub fn entities_in(&self, node: TreeID) -> Result<Vec<TreeID>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT entity_id FROM backlinks WHERE node_id = ?1")?;
        let rows = stmt.query_map(params![node.to_string()], |r| r.get::<_, String>(0))?;
        Ok(rows
            .flatten()
            .filter_map(|s| TreeID::try_from(s.as_str()).ok())
            .collect())
    }

    /// Full-text search over titles, bodies and sheet details. Each term matches as a prefix.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let q = terms.join(" ");
        let mut stmt = self.conn.prepare(
            "SELECT f.id, n.title, n.space, snippet(fts_body, 2, '\u{1}', '\u{2}', '…', 14),
                    snippet(fts_body, 3, '\u{1}', '\u{2}', '…', 14)
             FROM fts_body f JOIN pages n ON n.id = f.id
             WHERE fts_body MATCH ?1
             ORDER BY bm25(fts_body) LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![q, limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                best_snippet(r.get(3)?, r.get(4)?),
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, space, snippet) = row?;
            if let Ok(node) = TreeID::try_from(id.as_str()) {
                out.push(SearchHit {
                    node,
                    title,
                    space,
                    snippet,
                });
            }
        }
        Ok(out)
    }

    pub fn word_count(&self, id: TreeID) -> Result<Option<i64>> {
        let mut stmt = self.conn.prepare("SELECT words FROM pages WHERE id = ?1")?;
        let mut rows = stmt.query(params![id.to_string()])?;
        Ok(match rows.next()? {
            Some(r) => Some(r.get(0)?),
            None => None,
        })
    }
}

/// The snippet that shows the match, else the start of whatever there is.
fn best_snippet(body: String, details: String) -> String {
    let details_match = details.contains('\u{1}') && !body.contains('\u{1}');
    if details_match || body.trim().is_empty() {
        matching_lines(&details)
    } else {
        body
    }
}

/// Only the sheet fields a search found, or all of them when none is marked.
fn matching_lines(details: &str) -> String {
    let found: Vec<&str> = details.lines().filter(|l| l.contains('\u{1}')).collect();
    if found.is_empty() {
        details.to_owned()
    } else {
        found.join("\n")
    }
}

/// What the writer put on an entity's sheet: other names, then every field.
fn details(node: &Node) -> String {
    let fields = node.fields().into_iter().map(|(_, value)| value);
    node.aliases().into_iter().chain(fields).collect::<Vec<_>>().join("\n")
}

fn remove_node(tx: &rusqlite::Transaction<'_>, id: TreeID) -> Result<()> {
    let s = id.to_string();
    tx.execute("DELETE FROM pages WHERE id = ?1", params![s])?;
    tx.execute("DELETE FROM backlinks WHERE node_id = ?1", params![s])?;
    tx.execute("DELETE FROM fts_body WHERE id = ?1", params![s])?;
    Ok(())
}

fn index_node(tx: &rusqlite::Transaction<'_>, project: &Project, node: &Node, matcher: &Matcher) -> Result<()> {
    let id = node.id.to_string();
    let plain = node.plain_text();
    let words = wordy_doc::count_words(&plain) as i64;
    tx.execute(
        "INSERT INTO pages(id, kind, space, title, words, updated) VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            id,
            node.kind().as_str(),
            node.space().as_str(),
            project.display_title(node.id),
            words,
            node.created().unwrap_or(0),
        ],
    )?;
    if node.kind().has_body() {
        // A numbered scene's "Scene 2" is not something to find it by.
        let title = project.node(project.item(node.id))?.title();
        tx.execute(
            "INSERT INTO fts_body(id, title, body, details) VALUES (?1, ?2, ?3, ?4)",
            params![id, title, plain, details(node)],
        )?;
    }

    let paras = node
        .body_if_exists()
        .map(|b| Paragraphs::from_text(&b))
        .unwrap_or_default();
    let mut counts: HashMap<(String, LinkKind), i64> = HashMap::new();
    for (_, entity) in paras.link_spans() {
        *counts.entry((entity, LinkKind::Explicit)).or_default() += 1;
    }
    for candidates in matcher.scan_unlinked(&paras, Some(node.id)) {
        if let [entity] = candidates[..] {
            *counts.entry((entity.to_string(), LinkKind::Auto)).or_default() += 1;
        }
    }
    for ((entity, kind), count) in counts {
        tx.execute(
            "INSERT INTO backlinks(entity_id, node_id, kind, count) VALUES (?1,?2,?3,?4)",
            params![entity, id, kind.as_str(), count],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordy_doc::{NodeKind, Space};

    #[test]
    fn backlinks_and_search() {
        let p = Project::new_in_memory("t").unwrap();
        let world = p.root(Space::World);
        let anna = p.create_node(world, NodeKind::Entity, "Anna").unwrap();
        let bram = p.create_node(world, NodeKind::Entity, "Bram").unwrap();
        let ms = p.root(Space::Manuscript);
        let scene = p.create_node(ms, NodeKind::Scene, "Opening").unwrap();
        let body = p.node(scene).unwrap().body().unwrap();
        body.insert(0, "Anna met Bram. Then Anna left.\n").unwrap();
        // Explicit link on "Bram".
        body.mark(9..13, "link", bram.to_string()).unwrap();
        p.commit_meta();

        let matcher = Matcher::new(&p.entity_names());
        let mut ix = Index::in_memory().unwrap();
        ix.rebuild(&p, &matcher).unwrap();

        let a = ix.appears_in(anna).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].node, scene);
        assert_eq!(a[0].kind, LinkKind::Auto);
        assert_eq!(a[0].count, 2);
        let b = ix.appears_in(bram).unwrap();
        assert_eq!(b[0].kind, LinkKind::Explicit);
        assert_eq!(ix.word_count(scene).unwrap(), Some(6));

        let hits = ix.search("bra", 10).unwrap();
        assert_eq!(hits.len(), 2, "scene body and Bram's title");
        let hits = ix.search("left", 10).unwrap();
        assert_eq!(hits[0].node, scene);
        assert!(hits[0].snippet.contains("\u{1}left\u{2}"));

        // Trash the scene: incremental update removes it.
        p.trash_node(scene).unwrap();
        ix.update_node(&p, scene, &matcher).unwrap();
        assert!(ix.appears_in(anna).unwrap().is_empty());
        assert!(ix.search("left", 10).unwrap().is_empty());
    }

    #[test]
    fn counts_each_appearance_once() {
        let p = Project::new_in_memory("t").unwrap();
        let world = p.root(Space::World);
        let bram = p.create_node(world, NodeKind::Entity, "Bram").unwrap();
        let anna = p.create_node(world, NodeKind::Entity, "Anna").unwrap();
        let scene = p
            .create_node(p.root(Space::Manuscript), NodeKind::Scene, "Opening")
            .unwrap();
        let body = p.node(scene).unwrap().body().unwrap();
        body.insert(0, "Bram Bram Anna\nÉté, Bram left.\n").unwrap();
        // The first link is split by bold; "Anna" is linked to Bram.
        body.mark(0..4, "link", bram.to_string()).unwrap();
        body.mark(0..2, "bold", true).unwrap();
        body.mark(10..14, "link", bram.to_string()).unwrap();
        p.commit_meta();

        let mut ix = Index::in_memory().unwrap();
        ix.rebuild(&p, &Matcher::new(&p.entity_names())).unwrap();

        let b = ix.appears_in(bram).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].count, 4);
        assert!(ix.appears_in(anna).unwrap().is_empty());
    }

    fn scar_project() -> (Project, TreeID) {
        let p = Project::new_in_memory("t").unwrap();
        let world = p.root(Space::World);
        let anna = p.create_node(world, NodeKind::Entity, "Anna").unwrap();
        p.create_node(world, NodeKind::Entity, "Bram").unwrap();
        let node = p.node(anna).unwrap();
        node.add_alias("The Magpie").unwrap();
        node.set_field("physical", "A scar over the left eye").unwrap();
        node.set_field("favourite_food", "Pickled herring").unwrap();
        p.commit_meta();
        (p, anna)
    }

    #[test]
    fn search_covers_sheet_details() {
        let (p, anna) = scar_project();
        let mut ix = Index::in_memory().unwrap();
        ix.rebuild(&p, &Matcher::empty()).unwrap();
        for (query, found) in [
            ("scar", "\u{1}scar\u{2}"),
            ("magpie", "\u{1}Magpie\u{2}"),
            ("herring", "\u{1}herring\u{2}"),
        ] {
            let hits = ix.search(query, 10).unwrap();
            assert_eq!(hits.len(), 1, "{query}");
            assert_eq!(hits[0].node, anna);
            assert!(hits[0].snippet.contains(found), "{}", hits[0].snippet);
            assert_eq!(hits[0].snippet.lines().count(), 1, "{}", hits[0].snippet);
        }

        p.node(anna).unwrap().set_field("physical", "A limp").unwrap();
        p.commit_meta();
        ix.update_node(&p, anna, &Matcher::empty()).unwrap();
        assert!(ix.search("scar", 10).unwrap().is_empty());
        assert_eq!(ix.search("limp", 10).unwrap().len(), 1);
    }

    #[test]
    fn an_index_from_an_older_wordy_is_brought_up_to_date() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE fts_body USING fts5(id UNINDEXED, title, body, tokenize='unicode61');
             CREATE TABLE nodes (id TEXT PRIMARY KEY, status TEXT NOT NULL);
             CREATE TABLE tags (node_id TEXT NOT NULL, tag TEXT NOT NULL);
             CREATE TABLE daily_words (date TEXT PRIMARY KEY, words INTEGER NOT NULL);",
        )
        .unwrap();
        let mut ix = Index::with_conn(conn).unwrap();
        let (p, anna) = scar_project();
        ix.rebuild(&p, &Matcher::empty()).unwrap();
        assert_eq!(ix.search("scar", 10).unwrap()[0].node, anna);
        let leftovers: i64 = ix
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name IN ('nodes', 'tags', 'daily_words')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn a_page_is_found_by_its_chapter_and_a_number_finds_nothing() {
        let p = Project::new_in_memory("Book").unwrap();
        let chapter = p.create_chapter(p.root(Space::Manuscript)).unwrap();
        p.node(chapter).unwrap().set_title("Dawn").unwrap();
        let scene = p.page_scene(chapter).unwrap();
        p.node(scene).unwrap().body().unwrap().insert(0, "Rain fell.").unwrap();
        let mut ix = Index::in_memory().unwrap();
        ix.rebuild(&p, &Matcher::empty()).unwrap();
        for query in ["dawn", "rain"] {
            let hits = ix.search(query, 10).unwrap();
            assert_eq!(hits.len(), 1, "{query}");
            assert_eq!((hits[0].node, hits[0].title.as_str()), (scene, "Dawn"));
        }

        p.add_scene(chapter).unwrap();
        ix.rebuild(&p, &Matcher::empty()).unwrap();
        assert_eq!(ix.search("rain", 10).unwrap()[0].title, "Scene 1");
        assert!(ix.search("scene", 10).unwrap().is_empty());
    }
}
