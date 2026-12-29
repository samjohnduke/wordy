//! Momentum tools: writing goals, daily sessions and streaks,
//! scene versions, and the placeholder scan. All of it lives in the project
//! doc so it syncs with the manuscript.

use anyhow::{anyhow, Result};
use chrono::{Days, NaiveDate};
use loro::{
    ContainerTrait as _, ExportMode, Frontiers, LoroDoc, LoroMap, LoroText, LoroValue, TreeID, ValueOrContainer,
};

use crate::node::NodeKind;
use crate::project::{now_ms, Project};
use crate::schema;

// ---- helpers --------------------------------------------------------------

fn get_str(map: &LoroMap, key: &str) -> Option<String> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    }
}
fn get_i64(map: &LoroMap, key: &str) -> Option<i64> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::I64(i))) => Some(i),
        Some(ValueOrContainer::Value(LoroValue::Double(d))) => Some(d as i64),
        _ => None,
    }
}
fn get_bool(map: &LoroMap, key: &str) -> Option<bool> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::Bool(b))) => Some(b),
        _ => None,
    }
}
fn get_bytes(map: &LoroMap, key: &str) -> Option<Vec<u8>> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::Binary(b))) => Some(b.to_vec()),
        _ => None,
    }
}
fn child_map(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key) {
        Some(ValueOrContainer::Container(c)) => c.into_map().ok(),
        _ => None,
    }
}
/// Every child map of `map`, keyed.
fn child_maps(map: &LoroMap) -> Vec<(String, LoroMap)> {
    let keys: Vec<String> = map.keys().map(|k| k.to_string()).collect();
    keys.into_iter()
        .filter_map(|k| child_map(map, &k).map(|m| (k, m)))
        .collect()
}

pub fn date_str(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}
pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

const GOAL_HELP: &str = "Not saved. Type a whole number, such as 80,000 or 80k.";
const DEADLINE_HELP: &str = "Not saved. Write the month as a word, such as 31 December 2026, or use 2026-12-31.";
const NO_SUCH_DATE: &str = "Not saved. There is no such date.";

/// A word goal as people type it: `80000`, `80,000`, `80 000` or `80k`.
/// Empty or zero means no goal; the error says what to type instead.
pub fn parse_goal(s: &str) -> Result<Option<i64>, &'static str> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let (number, scale) = match s.strip_suffix(['k', 'K']) {
        Some(rest) => (rest.trim_end(), 1000),
        None => (s, 1),
    };
    let digits = match number.find(|c: char| c == ',' || c.is_whitespace()) {
        Some(at) => {
            let separator = number[at..].chars().next().unwrap_or(',');
            let groups: Vec<&str> = number.split(separator).collect();
            if !(1..=3).contains(&groups[0].len()) || groups[1..].iter().any(|g| g.len() != 3) {
                return Err(GOAL_HELP);
            }
            groups.concat()
        }
        None => number.to_string(),
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(GOAL_HELP);
    }
    let goal = digits.parse::<i64>().ok().and_then(|n| n.checked_mul(scale));
    goal.map(|n| Some(n).filter(|n| *n > 0)).ok_or(GOAL_HELP)
}

/// A deadline as people type it: year first in digits, or the month as a word.
/// `5/12/2026` is refused, since it is a different day in different countries.
pub fn parse_deadline(s: &str) -> Result<Option<NaiveDate>, &'static str> {
    let parts: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '/' | '-' | '.'))
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return if s.trim().is_empty() {
            Ok(None)
        } else {
            Err(DEADLINE_HELP)
        };
    }
    let [a, b, c] = parts[..] else {
        return Err(DEADLINE_HELP);
    };
    let year = |p: &str| number(p).filter(|_| p.len() == 4);
    let day = |p: &str| {
        let p = p.to_ascii_lowercase();
        let digits = ["st", "nd", "rd", "th"].iter().find_map(|end| p.strip_suffix(end));
        let digits = digits.unwrap_or(&p);
        number(digits).filter(|_| digits.len() <= 2)
    };
    let short = |p: &str| number(p).filter(|_| p.len() <= 2);
    let (y, m, d) = if let (Some(y), Some(m), Some(d)) = (year(a), short(b).or_else(|| month(b)), day(c)) {
        (y, m, d)
    } else if let (Some(d), Some(m), Some(y)) = (day(a), month(b), year(c)) {
        (y, m, d)
    } else if let (Some(m), Some(d), Some(y)) = (month(a), day(b), year(c)) {
        (y, m, d)
    } else {
        return Err(DEADLINE_HELP);
    };
    NaiveDate::from_ymd_opt(y as i32, m, d).map(Some).ok_or(NO_SUCH_DATE)
}

fn number(s: &str) -> Option<u32> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten()
}

/// `dec`, `sept` and `December` alike; under three letters is a guess.
fn month(s: &str) -> Option<u32> {
    const NAMES: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let s = s.to_ascii_lowercase();
    let ix = NAMES.iter().position(|name| s.len() >= 3 && name.starts_with(&s))?;
    Some(ix as u32 + 1)
}

// ---- settings -------------------------------------------------------------

/// Project-wide writing goals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Goals {
    /// Words per day; `None` means no daily goal.
    pub daily: Option<i64>,
    /// Target manuscript length.
    pub manuscript: Option<i64>,
    /// Date the manuscript should reach its goal.
    pub deadline: Option<NaiveDate>,
}

impl Goals {
    /// Words per day needed from `today` to hit `manuscript` by `deadline`.
    /// `None` without both a manuscript goal and a future deadline.
    pub fn required_pace(&self, manuscript_words: i64, today: NaiveDate) -> Option<i64> {
        let (goal, deadline) = (self.manuscript?, self.deadline?);
        let remaining = (goal - manuscript_words).max(0);
        let days = (deadline - today).num_days();
        if days < 0 {
            return None;
        }
        let days = days.max(0) + 1;
        Some((remaining + days - 1) / days)
    }
}

mod keys {
    pub const DAILY_GOAL: &str = "daily_goal";
    pub const MANUSCRIPT_GOAL: &str = "manuscript_goal";
    pub const DEADLINE: &str = "deadline";
    pub const SPELLCHECK: &str = "spellcheck";

    pub const WORDS_START: &str = "words_start";
    pub const WORDS_END: &str = "words_end";
    pub const SECONDS: &str = "seconds";

    pub const NODE: &str = "node";
    pub const CREATED: &str = "created";

    pub const LABEL: &str = "label";
    pub const FRONTIERS: &str = "frontiers";
}

/// One day's writing session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub date: NaiveDate,
    /// Manuscript word count when the day started.
    pub words_start: i64,
    /// Manuscript word count at the last save that day.
    pub words_end: i64,
    /// Seconds of active editing.
    pub seconds: i64,
}

impl Session {
    pub fn words(&self) -> i64 {
        self.words_end - self.words_start
    }
}

/// A bookmarked state of one node's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: String,
    pub node: TreeID,
    pub label: String,
    pub created: i64,
    frontiers: Vec<u8>,
}

impl Version {
    pub fn frontiers(&self) -> Result<Frontiers> {
        Frontiers::decode(&self.frontiers).map_err(|e| anyhow!("decode frontiers: {e}"))
    }
}

/// A placeholder left in the prose: `TK`, `[TODO ...]`, `[?]`, `XXX`, `TBD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    pub node: TreeID,
    pub title: String,
    /// Code point offset into the node's plain text.
    pub offset: usize,
    /// The placeholder text itself.
    pub marker: String,
    /// Surrounding text for display.
    pub snippet: String,
}

/// Scan `text` for placeholders. Offsets are code points.
pub fn scan_placeholders(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' {
            // Bracketed note: [TODO ...], [?], [fix this], up to 80 chars, same paragraph.
            if let Some(end) = (i + 1..chars.len().min(i + 82)).find(|&j| chars[j] == ']' || chars[j] == '\n') {
                if chars[end] == ']' {
                    let inner: String = chars[i + 1..end].iter().collect();
                    let t = inner.trim();
                    let upper = t.to_uppercase();
                    if t == "?"
                        || t == "??"
                        || upper.starts_with("TODO")
                        || upper.starts_with("TK")
                        || upper.starts_with("FIX")
                        || upper.starts_with("CHECK")
                        || upper.starts_with("NOTE")
                        || upper.starts_with("TBD")
                    {
                        out.push((i, chars[i..=end].iter().collect()));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if c.is_alphabetic() && (i == 0 || !is_word(chars[i - 1])) {
            let mut j = i;
            while j < chars.len() && is_word(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            if matches!(word.as_str(), "TK" | "TKTK" | "XXX" | "TBD" | "TODO") {
                out.push((i, word));
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Project {
    // ---- settings ---------------------------------------------------------

    pub fn goals(&self) -> Goals {
        let s = self.settings_map();
        Goals {
            daily: get_i64(&s, keys::DAILY_GOAL).filter(|g| *g > 0),
            manuscript: get_i64(&s, keys::MANUSCRIPT_GOAL).filter(|g| *g > 0),
            deadline: get_str(&s, keys::DEADLINE).and_then(|d| parse_date(&d)),
        }
    }

    /// Whether spelling is checked in this project (default on).
    pub fn spellcheck(&self) -> bool {
        get_bool(&self.settings_map(), keys::SPELLCHECK).unwrap_or(true)
    }

    pub fn set_spellcheck(&self, on: bool) -> Result<()> {
        let s = self.settings_map();
        if on {
            s.delete(keys::SPELLCHECK)?;
        } else {
            s.insert(keys::SPELLCHECK, false)?;
        }
        self.commit_meta();
        Ok(())
    }

    pub fn set_goals(&self, goals: &Goals) -> Result<()> {
        let s = self.settings_map();
        match goals.daily {
            Some(g) => s.insert(keys::DAILY_GOAL, g)?,
            None => s.delete(keys::DAILY_GOAL)?,
        }
        match goals.manuscript {
            Some(g) => s.insert(keys::MANUSCRIPT_GOAL, g)?,
            None => s.delete(keys::MANUSCRIPT_GOAL)?,
        }
        match goals.deadline {
            Some(d) => s.insert(keys::DEADLINE, date_str(d))?,
            None => s.delete(keys::DEADLINE)?,
        }
        self.commit_meta();
        Ok(())
    }

    /// Words in the manuscript that count toward goals (scenes included in compile).
    pub fn manuscript_word_count(&self) -> i64 {
        self.manuscript_scenes()
            .into_iter()
            .filter_map(|id| self.node(id).ok())
            .filter(|n| n.include_in_compile())
            .map(|n| n.word_count() as i64)
            .sum()
    }

    // ---- sessions ---------------------------------------------------------

    fn read_session(date: NaiveDate, m: &LoroMap) -> Session {
        let start = get_i64(m, keys::WORDS_START).unwrap_or(0);
        Session {
            date,
            words_start: start,
            words_end: get_i64(m, keys::WORDS_END).unwrap_or(start),
            seconds: get_i64(m, keys::SECONDS).unwrap_or(0),
        }
    }

    /// Every recorded day, oldest first.
    pub fn sessions(&self) -> Vec<Session> {
        let mut out: Vec<Session> = child_maps(&self.sessions_map())
            .into_iter()
            .filter_map(|(k, m)| parse_date(&k).map(|d| Self::read_session(d, &m)))
            .collect();
        out.sort_by_key(|s| s.date);
        out
    }

    pub fn session(&self, date: NaiveDate) -> Option<Session> {
        child_map(&self.sessions_map(), &date_str(date)).map(|m| Self::read_session(date, &m))
    }

    /// Make sure `date` has a session, starting from `words` if it is new.
    pub fn begin_session(&self, date: NaiveDate, words: i64) -> Result<Session> {
        let map = self.sessions_map();
        let key = date_str(date);
        if let Some(m) = child_map(&map, &key) {
            return Ok(Self::read_session(date, &m));
        }
        let m = map.insert_container(&key, LoroMap::new())?;
        m.insert(keys::WORDS_START, words)?;
        m.insert(keys::WORDS_END, words)?;
        m.insert(keys::SECONDS, 0i64)?;
        self.commit_meta();
        Ok(Self::read_session(date, &m))
    }

    /// `date`'s session; a new day starts where the last recorded one ended.
    pub fn begin_day(&self, date: NaiveDate, words: i64) -> Result<Session> {
        if let Some(s) = self.session(date) {
            return Ok(s);
        }
        let start = self.sessions().last().map(|s| s.words_end).unwrap_or(words);
        self.begin_session(date, start)
    }

    /// Run a `change` that moves whole scenes in or out of the manuscript, then
    /// shift today's session by the same amount: that is not writing.
    pub(crate) fn keeping_todays_words(&self, change: impl FnOnce() -> Result<()>) -> Result<()> {
        let before = self.manuscript_word_count();
        change()?;
        let moved = self.manuscript_word_count() - before;
        if moved == 0 {
            return Ok(());
        }
        let day = today();
        let session = self.begin_day(day, before)?;
        let m = child_map(&self.sessions_map(), &date_str(day)).ok_or_else(|| anyhow!("session vanished"))?;
        m.insert(keys::WORDS_START, session.words_start + moved)?;
        m.insert(keys::WORDS_END, session.words_end + moved)?;
        Ok(())
    }

    /// Record the current word count and add active seconds to `date`'s session.
    pub fn update_session(&self, date: NaiveDate, words: i64, add_seconds: i64) -> Result<Session> {
        self.begin_session(date, words)?;
        let m = child_map(&self.sessions_map(), &date_str(date)).ok_or_else(|| anyhow!("session vanished"))?;
        m.insert(keys::WORDS_END, words)?;
        if add_seconds > 0 {
            let secs = get_i64(&m, keys::SECONDS).unwrap_or(0) + add_seconds;
            m.insert(keys::SECONDS, secs)?;
        }
        self.commit_meta();
        Ok(Self::read_session(date, &m))
    }

    /// Words written on `date` (0 when nothing recorded).
    pub fn words_on(&self, date: NaiveDate) -> i64 {
        self.session(date).map(|s| s.words()).unwrap_or(0)
    }

    /// Consecutive days with net words written, ending today or yesterday.
    pub fn streak(&self, today: NaiveDate) -> u32 {
        let wrote = |d: NaiveDate| self.words_on(d) > 0;
        let mut day = if wrote(today) {
            today
        } else {
            match today.checked_sub_days(Days::new(1)) {
                Some(y) if wrote(y) => y,
                _ => return 0,
            }
        };
        let mut n = 0;
        while wrote(day) {
            n += 1;
            match day.checked_sub_days(Days::new(1)) {
                Some(d) => day = d,
                None => break,
            }
        }
        n
    }

    // ---- versions ---------------------------------------------------------

    fn read_version(id: String, m: &LoroMap) -> Option<Version> {
        let node = TreeID::try_from(get_str(m, keys::NODE)?.as_str()).ok()?;
        Some(Version {
            id,
            node,
            label: get_str(m, keys::LABEL).unwrap_or_default(),
            created: get_i64(m, keys::CREATED).unwrap_or(0),
            frontiers: get_bytes(m, keys::FRONTIERS)?,
        })
    }

    /// Bookmark the current state of `node`'s body under `label`.
    pub fn save_version(&self, node: TreeID, label: &str) -> Result<Version> {
        // Make sure everything pending is part of the recorded frontier.
        self.commit_meta();
        let frontiers = self.doc.state_frontiers().encode();
        let id = ulid::Ulid::new().to_string();
        let m = self.versions_map().insert_container(&id, LoroMap::new())?;
        m.insert(keys::NODE, node.to_string())?;
        m.insert(keys::LABEL, label)?;
        m.insert(keys::CREATED, now_ms())?;
        m.insert(keys::FRONTIERS, LoroValue::from(frontiers))?;
        self.commit_meta();
        Self::read_version(id, &m).ok_or_else(|| anyhow!("version not readable"))
    }

    pub(crate) fn versions(&self) -> impl Iterator<Item = Version> {
        child_maps(&self.versions_map())
            .into_iter()
            .filter_map(|(k, m)| Self::read_version(k, &m))
    }

    /// Versions of `node`, newest first.
    pub fn versions_for(&self, node: TreeID) -> Vec<Version> {
        let mut out: Vec<Version> = self.versions().filter(|v| v.node == node).collect();
        out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        out
    }

    pub fn version(&self, id: &str) -> Option<Version> {
        child_map(&self.versions_map(), id).and_then(|m| Self::read_version(id.to_string(), &m))
    }

    pub fn remove_version(&self, id: &str) -> Result<()> {
        self.versions_map().delete(id)?;
        self.commit_meta();
        Ok(())
    }

    /// A detached copy of the doc as it was when `v` was saved, with the
    /// node's body text in it. Read-only in practice: edits never come back.
    /// Fails if an older Wordy has trimmed the history that `v` points into.
    pub fn version_doc(&self, v: &Version) -> Result<(LoroDoc, LoroText)> {
        let frontiers = v.frontiers()?;
        // Not `fork_at`: it refuses every version once the history is trimmed.
        let state = self
            .doc
            .export(ExportMode::state_only(Some(&frontiers)))
            .map_err(|e| anyhow!("export version: {e}"))?;
        let fork = LoroDoc::new();
        schema::configure_text_styles(&fork);
        fork.import(&state).map_err(|e| anyhow!("import version: {e}"))?;
        let body = self.node(v.node)?.body()?;
        let text = fork.get_text(body.id());
        Ok((fork, text))
    }

    /// Plain text of the body as it was in version `v`.
    pub fn version_text(&self, v: &Version) -> Result<String> {
        let (_, text) = self.version_doc(v)?;
        Ok(text.to_string())
    }

    /// Word-level diff of version `v` against the live body: what changed
    /// between then and now.
    pub fn version_diff(&self, v: &Version) -> Result<Vec<crate::diff::DiffSpan>> {
        let old = self.version_text(v)?;
        let live = self.node(v.node)?.body()?.to_string();
        Ok(crate::diff::word_diff(&old, &live))
    }

    /// Replace the node's current body with the version's content, as one
    /// edit committed under `origin` (so the editor can undo it).
    pub fn restore_version(&self, v: &Version, origin: &str) -> Result<()> {
        let (_fork, old) = self.version_doc(v)?;
        let delta = old.to_delta();
        let body = self.node(v.node)?.body()?;
        let len = body.len_unicode();
        if len > 0 {
            body.delete(0, len)?;
        }
        body.apply_delta(&delta)?;
        self.doc.commit_with(loro::CommitOptions::default().origin(origin));
        Ok(())
    }

    // ---- placeholders -----------------------------------------------------

    /// Every placeholder in every live node with a body, in tree order.
    pub fn placeholders(&self) -> Vec<Placeholder> {
        let mut out = Vec::new();
        for id in self.all_nodes() {
            let Ok(n) = self.node(id) else { continue };
            if !n.kind().has_body() || n.kind() == NodeKind::Entity && n.body_if_exists().is_none() {
                continue;
            }
            let text = n.plain_text();
            if text.is_empty() {
                continue;
            }
            let chars: Vec<char> = text.chars().collect();
            for (offset, marker) in scan_placeholders(&text) {
                let end = offset + marker.chars().count();
                let lo = chars[..offset]
                    .iter()
                    .rposition(|c| *c == '\n')
                    .map(|p| p + 1)
                    .unwrap_or(0);
                let hi = chars[end..]
                    .iter()
                    .position(|c| *c == '\n')
                    .map(|p| end + p)
                    .unwrap_or(chars.len());
                let lo = lo.max(offset.saturating_sub(40));
                let hi = hi.min(end + 60);
                let mut snippet: String = chars[lo..hi].iter().collect();
                if lo > 0 && chars[lo - 1] != '\n' {
                    snippet.insert(0, '…');
                }
                if hi < chars.len() && chars[hi] != '\n' {
                    snippet.push('…');
                }
                out.push(Placeholder {
                    node: id,
                    title: n.title(),
                    offset,
                    marker,
                    snippet,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Space;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    #[test]
    fn goals_round_trip_and_pace() {
        let p = Project::new_in_memory("T").unwrap();
        assert_eq!(p.goals(), Goals::default());
        let g = Goals {
            daily: Some(500),
            manuscript: Some(80_000),
            deadline: Some(d("2026-12-31")),
        };
        p.set_goals(&g).unwrap();
        assert_eq!(p.goals(), g);
        // 10 days inclusive, 1000 words to go → 100/day.
        assert_eq!(g.required_pace(79_000, d("2026-12-22")), Some(100));
        assert_eq!(g.required_pace(80_000, d("2026-12-22")), Some(0));
        assert_eq!(g.required_pace(0, d("2027-01-01")), None);
        p.set_goals(&Goals::default()).unwrap();
        assert_eq!(p.goals(), Goals::default());
    }

    #[test]
    fn goals_as_people_type_them() {
        for s in ["80000", "80,000", "80 000", "80\u{a0}000", "80k", "80 K", " 80,000 "] {
            assert_eq!(parse_goal(s), Ok(Some(80_000)), "{s:?}");
        }
        assert_eq!(parse_goal("1,250,000"), Ok(Some(1_250_000)));
        assert_eq!(parse_goal(""), Ok(None));
        assert_eq!(parse_goal("0"), Ok(None));
        for s in [
            "80,",
            "80,00",
            "8000,000",
            "1,250 000",
            ",000",
            "80.000",
            "2.5k",
            "-500",
            "lots",
            "k",
            "99999999999999999999",
        ] {
            assert_eq!(parse_goal(s), Err(GOAL_HELP), "{s:?}");
        }
    }

    #[test]
    fn deadlines_as_people_type_them() {
        for s in [
            "2026-12-31",
            "2026/12/31",
            "31 December 2026",
            "31st dec 2026",
            "31-Dec-2026",
            "Dec 31, 2026",
            "December 31st 2026",
            "2026 December 31",
        ] {
            assert_eq!(parse_deadline(s), Ok(Some(d("2026-12-31"))), "{s:?}");
        }
        assert_eq!(parse_deadline("1 Sept 2027"), Ok(Some(d("2027-09-01"))));
        assert_eq!(parse_deadline("  "), Ok(None));
        for s in [
            "5/12/2026",
            "31/12/2026",
            "12-31-2026",
            "31 December",
            "31 Dec 26",
            "3 Ju 2026",
            "20261231",
            "soon",
            "-",
        ] {
            assert_eq!(parse_deadline(s), Err(DEADLINE_HELP), "{s:?}");
        }
        assert_eq!(parse_deadline("31 February 2027"), Err(NO_SUCH_DATE));
    }

    #[test]
    fn sessions_and_streak() {
        let p = Project::new_in_memory("T").unwrap();
        p.begin_session(d("2026-03-01"), 100).unwrap();
        p.update_session(d("2026-03-01"), 350, 600).unwrap();
        p.begin_session(d("2026-03-02"), 350).unwrap();
        p.update_session(d("2026-03-02"), 400, 60).unwrap();
        p.update_session(d("2026-03-03"), 400, 0).unwrap(); // opened, wrote nothing
        let s = p.sessions();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].words(), 250);
        assert_eq!(s[0].seconds, 600);
        assert_eq!(s[1].words(), 50);
        assert_eq!(p.streak(d("2026-03-02")), 2);
        assert_eq!(p.streak(d("2026-03-03")), 2); // yesterday counts
        assert_eq!(p.streak(d("2026-03-04")), 0);
        // begin_session is idempotent within a day.
        assert_eq!(p.begin_session(d("2026-03-01"), 999).unwrap().words_start, 100);
    }

    fn scene(p: &Project, parent: TreeID, words: usize) -> TreeID {
        let id = p.create_node(parent, NodeKind::Scene, "S").unwrap();
        let body = p.node(id).unwrap().body().unwrap();
        body.insert(0, &"word ".repeat(words)).unwrap();
        p.doc.commit();
        id
    }

    #[test]
    fn trashing_scenes_is_not_writing() {
        let p = Project::new_in_memory("T").unwrap();
        let root = p.root(Space::Manuscript);
        let chapter = p.create_node(root, NodeKind::Chapter, "One").unwrap();
        scene(&p, chapter, 300);
        let loose = scene(&p, root, 200);
        let (day, yesterday) = (today(), today().pred_opt().unwrap());
        p.begin_session(yesterday, 0).unwrap();
        p.update_session(yesterday, 500, 0).unwrap();
        p.begin_day(day, 500).unwrap();
        scene(&p, root, 40);
        let save = || p.update_session(day, p.manuscript_word_count(), 0).unwrap();
        assert_eq!(save().words(), 40);

        p.trash_node(chapter).unwrap();
        assert_eq!(p.words_on(day), 40);
        assert_eq!(save().words(), 40);
        p.trash_node(loose).unwrap();
        assert_eq!(save().words(), 40);
        p.restore_node(chapter).unwrap();
        assert_eq!(save().words(), 40);
        p.delete_node(loose).unwrap();
        p.delete_node(chapter).unwrap();
        assert_eq!(save().words(), 40);
        assert_eq!(p.streak(day), 2);
        assert_eq!(p.words_on(yesterday), 500);
    }

    #[test]
    fn trashing_first_thing_in_the_day_starts_from_yesterday() {
        let p = Project::new_in_memory("T").unwrap();
        let old = scene(&p, p.root(Space::Manuscript), 500);
        let (day, yesterday) = (today(), today().pred_opt().unwrap());
        p.begin_session(yesterday, 0).unwrap();
        p.update_session(yesterday, 500, 0).unwrap();
        p.trash_node(old).unwrap();
        assert_eq!(p.words_on(day), 0);
        scene(&p, p.root(Space::Manuscript), 25);
        let s = p.update_session(day, p.manuscript_word_count(), 0).unwrap();
        assert_eq!(s.words(), 25);
    }

    #[test]
    fn deleting_text_still_counts_against_today() {
        let p = Project::new_in_memory("T").unwrap();
        let id = scene(&p, p.root(Space::Manuscript), 100);
        p.begin_day(today(), p.manuscript_word_count()).unwrap();
        p.node(id).unwrap().body().unwrap().delete(0, 50).unwrap();
        p.doc.commit();
        let s = p.update_session(today(), p.manuscript_word_count(), 0).unwrap();
        assert_eq!(s.words(), -10);
    }

    #[test]
    fn versions_view_and_restore() {
        let p = Project::new_in_memory("T").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "First draft.\n").unwrap();
        body.mark(0..5, "bold", true).unwrap();
        p.doc.commit();
        let v1 = p.save_version(sc, "draft 1").unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "Second draft, longer.\n").unwrap();
        p.doc.commit();
        assert_eq!(p.node(sc).unwrap().plain_text(), "Second draft, longer.");
        assert_eq!(p.version_text(&v1).unwrap(), "First draft.\n");
        let vs = p.versions_for(sc);
        assert_eq!(vs.len(), 1);
        assert_eq!(vs[0].label, "draft 1");
        p.restore_version(&v1, "body:test").unwrap();
        assert_eq!(p.node(sc).unwrap().plain_text(), "First draft.");
        // Formatting came back too.
        let delta = p.node(sc).unwrap().body().unwrap().to_delta();
        let bold = delta.iter().any(|d| match d {
            loro::TextDelta::Insert {
                attributes: Some(a), ..
            } => a.contains_key("bold"),
            _ => false,
        });
        assert!(bold);
        // Still the live doc.
        assert!(!p.doc.is_detached());
        p.remove_version(&v1.id).unwrap();
        assert!(p.versions_for(sc).is_empty());
    }

    #[test]
    fn versions_survive_save_and_reopen() {
        let dir = std::env::temp_dir().join(format!("wordy-ver-{}", ulid::Ulid::new()));
        let p = Project::create(&dir, "T").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "one\n").unwrap();
        p.doc.commit();
        let v = p.save_version(sc, "v").unwrap();
        p.node(sc).unwrap().body().unwrap().insert(0, "zero ").unwrap();
        p.save().unwrap();
        let q = Project::open(&dir).unwrap();
        assert_eq!(q.node(sc).unwrap().plain_text(), "zero one");
        let v2 = q.version(&v.id).unwrap();
        assert_eq!(q.version_text(&v2).unwrap(), "one\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn versions_survive_trimming_the_history() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Novel");
        let theirs_dir = tmp.path().join("Theirs");
        let p = Project::create(&dir, "Novel").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        for i in 0..200 {
            body.insert(0, &format!("old words {i} ")).unwrap();
            p.doc.commit();
        }
        body.delete(0, body.len_unicode()).unwrap();
        p.save().unwrap();
        std::fs::create_dir(&theirs_dir).unwrap();
        std::fs::copy(dir.join("project.loro"), theirs_dir.join("project.loro")).unwrap();

        // Two versions made apart, neither of which knows of the other.
        let theirs = Project::open(&theirs_dir).unwrap();
        let their_body = theirs.node(sc).unwrap().body().unwrap();
        their_body.insert(0, "Theirs. ").unwrap();
        let their_version = theirs.save_version(sc, "theirs").unwrap();
        body.insert(0, "First draft. ").unwrap();
        body.mark(0..5, "bold", true).unwrap();
        let ours = p.save_version(sc, "ours").unwrap();
        let first = body.to_delta();
        p.import_bytes(&theirs.doc.export(ExportMode::Snapshot).unwrap())
            .unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "Second draft").unwrap();
        p.save().unwrap();

        let full = p.history_stats();
        p.compact_history().unwrap();
        for trimmed_again in [false, true] {
            let q = Project::open(&dir).unwrap();
            assert!(q.doc.is_shallow());
            assert!(q.history_stats().ops < full.ops - 1000, "old history still goes");
            assert_eq!(q.version_doc(&ours).unwrap().1.to_delta(), first);
            assert_eq!(q.version_text(&their_version).unwrap().trim_end(), "Theirs.");
            assert_eq!(q.node(sc).unwrap().plain_text(), p.node(sc).unwrap().plain_text());
            if !trimmed_again {
                q.compact_history().unwrap();
            }
        }

        // With the versions gone, nothing holds the history back.
        let q = Project::open(&dir).unwrap();
        q.remove_version(&ours.id).unwrap();
        q.remove_version(&their_version.id).unwrap();
        q.compact_history().unwrap();
        let q = Project::open(&dir).unwrap();
        assert!(q.version_text(&ours).is_err(), "an error, not a crash");
    }

    #[test]
    fn placeholder_scan() {
        let hits =
            scan_placeholders("She said TK and left. [TODO: name] Nothing here [maybe]. TKTK? [?] fine. Stalk TK.");
        let markers: Vec<&str> = hits.iter().map(|(_, m)| m.as_str()).collect();
        assert_eq!(markers, vec!["TK", "[TODO: name]", "TKTK", "[?]", "TK"]);
        assert_eq!(hits[0].0, 9);
    }

    #[test]
    fn placeholders_across_project() {
        let p = Project::new_in_memory("T").unwrap();
        let sc = p
            .create_node(p.root(Space::Manuscript), NodeKind::Scene, "Opening")
            .unwrap();
        p.node(sc)
            .unwrap()
            .body()
            .unwrap()
            .insert(0, "Line one.\nHe grabbed the TK and ran.\n")
            .unwrap();
        let note = p.create_node(p.root(Space::Notes), NodeKind::Note, "Ideas").unwrap();
        p.node(note)
            .unwrap()
            .body()
            .unwrap()
            .insert(0, "[TODO think about this]\n")
            .unwrap();
        let ph = p.placeholders();
        assert_eq!(ph.len(), 2);
        assert_eq!(ph[0].title, "Opening");
        assert_eq!(ph[0].marker, "TK");
        assert_eq!(ph[0].offset, 25);
        assert_eq!(ph[0].snippet, "He grabbed the TK and ran.");
        assert_eq!(ph[1].marker, "[TODO think about this]");
    }
}
