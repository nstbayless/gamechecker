//! RetroAchievements' hubs: hand-kept lists of the games in a series ("[Series - Bomberman]"),
//! subseries ("[Subseries - Paper Mario]", linked to "[Series - Mario]"), genre and subgenre
//! ("[Subgenre - Turn-based RPG]"), and also licenses ("[License - Disney]"), developers,
//! publishers, and the hubs for hacks, homebrew, fan games, unlicensed games and clones.
//!
//! Which games a hub holds is only given by RetroAchievements' v2 API, which wants a web API key
//! (on the settings page of any RetroAchievements account). The key is the caller's: it is set
//! with [`set_key`] or $GAMECHECKER_RA_KEY, sent only to api.retroachievements.org, and never
//! written to disk.
use crate::{names, Game, HubRef};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The hubs, each hub's games and its linked hubs. (Hub ids here are not the "game" ids that
/// dorequest.php's list of console 100 gives.)
pub const API_URL: &str = "https://api.retroachievements.org/v2/hubs";
/// The most the API gives per page.
const PAGE: usize = 100;
/// The hubs kept, by the word that starts their title.
const KINDS: &[&str] = &[
    "Series", "Subseries", "Genre", "Subgenre", "License", "Developer", "Publisher",
    "Hacks", "Series Hacks", "Mario Hacks", "Hack Type", "Hacker", "Fangames", "Homebrew", "Unlicensed Games", "Clones",
];
/// Kinds that differ between a game's ports, so are taken only from its own RetroAchievements
/// id, never from another game with the same title.
const BY_ID_ONLY: &[&str] = &["Developer", "Publisher", "Hacker", "Homebrew"];
pub(crate) const SCHEMA: &str = "
CREATE TABLE hub(id INTEGER PRIMARY KEY, kind TEXT, name TEXT, badge TEXT);
CREATE TABLE hub_game(hub INTEGER, game INTEGER, key TEXT, PRIMARY KEY(hub, game)) WITHOUT ROWID;
CREATE TABLE hub_link(hub INTEGER, other INTEGER, PRIMARY KEY(hub, other)) WITHOUT ROWID;
";

static KEY: Mutex<Option<String>> = Mutex::new(None);

/// Set the RetroAchievements web API key for this process; None (or "") forgets it, falling
/// back to $GAMECHECKER_RA_KEY.
pub fn set_key(key: Option<&str>) {
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = key.map(str::trim).filter(|k| !k.is_empty()).map(String::from);
}

/// The key set with [`set_key`], else $GAMECHECKER_RA_KEY.
pub fn key() -> Option<String> {
    KEY.lock().unwrap_or_else(|e| e.into_inner()).clone()
        .or_else(|| std::env::var("GAMECHECKER_RA_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))
}

/// A hub's page on retroachievements.org.
pub fn page_url(id: i64) -> String {
    format!("https://retroachievements.org/hub/{id}")
}

/// A badge address, unless it is RetroAchievements' stand-in for a hub with no picture.
fn real_badge(url: Option<String>) -> Option<String> {
    url.filter(|u| !u.is_empty() && !u.ends_with("/000001.png"))
}

/// Kept next to RetroAchievements' hash list.
pub fn default_path(ra: &Path) -> PathBuf {
    ra.with_file_name("retroachievements-hubs.sqlite")
}

/// "[Subgenre - Turn-based RPG]" -> ("Subgenre", "Turn-based RPG"), for the kinds kept.
fn parse_title(title: &str) -> Option<(&str, &str)> {
    let inner = title.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (kind, name) = inner.split_once(" - ")?;
    KINDS.contains(&kind.trim()).then(|| (kind.trim(), name.trim()))
}

/// The index; finds nothing when it has not been downloaded.
pub struct Hubs {
    con: Option<Connection>,
}

impl Hubs {
    pub fn open(path: &Path) -> Hubs {
        let con = path.exists().then(|| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()).flatten();
        Hubs { con }
    }

    /// The hubs holding the RetroAchievements game `id`, or else any game titled
    /// like `title` (without the kinds in [`BY_ID_ONLY`]); subseries bring in the series they are
    /// linked to.
    pub fn of(&self, id: Option<i64>, title: Option<&str>) -> Vec<HubRef> {
        let Some(con) = &self.con else { return Vec::new() };
        let query = |sql: &str, p: &dyn rusqlite::ToSql| -> Vec<i64> {
            con.prepare_cached(sql).and_then(|mut st| st.query_map([p], |r| r.get(0))?.collect()).unwrap_or_default()
        };
        let mut hubs = id.map(|id| query("SELECT hub FROM hub_game WHERE game = ?", &id)).unwrap_or_default();
        let by_id = !hubs.is_empty();
        if hubs.is_empty() {
            if let Some(k) = title.map(names::key).filter(|k| !k.is_empty()) {
                hubs = query("SELECT DISTINCT hub FROM hub_game WHERE key = ?", &k);
            }
        }
        let mut i = 0;
        while i < hubs.len() {
            for other in query("SELECT other FROM hub_link WHERE hub = ?", &hubs[i]) {
                if !hubs.contains(&other) {
                    hubs.push(other);
                }
            }
            i += 1;
        }
        let mut out: Vec<HubRef> = hubs.iter().filter_map(|&h| {
            let (kind, name): (String, String) = con.query_row("SELECT kind, name FROM hub WHERE id = ?", [h], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
            // (indexes from before badges were kept have no badge column)
            let badge = con.query_row("SELECT badge FROM hub WHERE id = ?", [h], |r| r.get(0)).ok().flatten();
            let badge = real_badge(badge);
            Some(HubRef { id: h, kind, name, url: page_url(h), badge })
        }).filter(|r| by_id || !BY_ID_ONLY.contains(&r.kind.as_str())).collect();
        out.sort_by_key(|r| (KINDS.iter().position(|k| *k == r.kind), r.name.clone()));
        out.dedup();
        out
    }

    /// The series that a subseries' hub is linked to: a few are in two.
    pub fn series_of(&self, subseries: i64) -> Vec<String> {
        let Some(con) = &self.con else { return Vec::new() };
        con.prepare_cached("SELECT h.name FROM hub_link l JOIN hub h ON h.id = l.other WHERE l.hub = ? AND h.kind = 'Series' ORDER BY h.name")
            .and_then(|mut st| st.query_map([subseries], |r| r.get(0))?.collect()).unwrap_or_default()
    }

    /// Fill in `game.series`, `genres`, `licenses`, `developers`, `publishers`, `hubs` and
    /// `hub_links`.
    pub fn annotate(&self, game: &mut Game) {
        if self.con.is_none() || game.certainty == crate::NOT_FOUND {
            return;
        }
        let id = game.metadata.get("retroachievements_id").and_then(|v| v.as_i64());
        let mut found = self.of(id, game.title.as_deref());
        let series = |kind: &str| kind == "Series" || kind == "Subseries";
        // a hack is listed among hacks, not in its original's series
        if !found.iter().any(|r| series(&r.kind)) {
            if let Some(original) = game.based_on.clone() {
                found.extend(self.of(None, Some(&original)).into_iter().filter(|r| series(&r.kind)));
            }
        }
        for r in found {
            let (kind, name) = (r.kind.clone(), r.name.clone());
            if !game.hub_links.iter().any(|l| l.id == r.id) {
                game.hub_links.push(r);
            }
            let (list, value) = match kind.as_str() {
                "Series" | "Subseries" => (&mut game.series, name),
                "Genre" | "Subgenre" => (&mut game.genres, name),
                "License" => (&mut game.licenses, name),
                "Developer" => (&mut game.developers, name),
                "Publisher" => (&mut game.publishers, name),
                _ => (&mut game.hubs, format!("{kind} - {name}")),
            };
            if !list.contains(&value) {
                list.push(value);
            }
        }
    }
}

/// One page of a v2 list: (id, title, badge) of each item, and whether there is another page.
fn parse_page(body: &str) -> crate::Result<(Vec<(i64, String, Option<String>)>, bool)> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    let items = v["data"].as_array().map(|a| a.iter().filter_map(|d| {
        let id = d["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| d["id"].as_i64())?;
        let a = &d["attributes"];
        Some((id, a["title"].as_str().unwrap_or_default().to_string(), real_badge(a["badgeUrl"].as_str().map(String::from))))
    }).collect()).unwrap_or_default();
    let more = match (v["meta"]["page"]["currentPage"].as_u64(), v["meta"]["page"]["lastPage"].as_u64()) {
        (Some(page), Some(last)) => page < last,
        _ => v["links"]["next"].is_string(),
    };
    Ok((items, more))
}

/// Download the hubs of the kinds kept into a new database at `path`; returns how many hubs.
/// About one request a second, as the API allows 60 a minute: a full download takes ~70 minutes.
#[cfg(feature = "download")]
pub fn update(path: &Path, progress: &mut dyn FnMut(usize, usize)) -> crate::Result<usize> {
    let key = key().ok_or_else(|| crate::Error::Other(
        "the RetroAchievements hubs need a web API key, from your RetroAchievements settings page; give it with gamechecker --ra-key-file, set_retroachievements_key() or $GAMECHECKER_RA_KEY".into()))?;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(2);
    let mut get = |url: &str| -> crate::Result<String> {
        for _ in 0..5 {
            let wait = std::time::Duration::from_millis(1050).saturating_sub(last.elapsed());
            std::thread::sleep(wait);
            last = std::time::Instant::now();
            let (status, retry_after, body) = crate::web::get_with_key(url, &key)?;
            match status {
                200..=299 => return Ok(body),
                401 | 403 => return Err(crate::Error::Network("RetroAchievements refused the API key".into())),
                429 => std::thread::sleep(std::time::Duration::from_secs(retry_after.unwrap_or(60).clamp(1, 300))),
                _ => return Err(crate::Error::Network(format!("{url}: HTTP {status}"))),
            }
        }
        Err(crate::Error::Network(format!("{url}: still rate-limited")))
    };
    // every page of a list
    let mut all = |url: &str| -> crate::Result<Vec<(i64, String, Option<String>)>> {
        let mut out = Vec::new();
        for page in 1.. {
            let (items, more) = parse_page(&get(&format!("{url}?page[number]={page}&page[size]={PAGE}"))?)?;
            let empty = items.is_empty();
            out.extend(items);
            if !more || empty {
                break;
            }
        }
        Ok(out)
    };
    let mut hubs: Vec<(i64, String, String, Option<String>)> = all(API_URL)?.into_iter()
        .filter_map(|(id, t, badge)| parse_title(&t).map(|(k, n)| (id, k.to_string(), n.to_string(), badge))).collect();
    hubs.sort();
    if hubs.is_empty() {
        return Err(crate::Error::Network("RetroAchievements listed none of the hubs wanted".into()));
    }

    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let part = path.with_extension("sqlite.part");
    let _ = std::fs::remove_file(&part);
    let result = (|| -> crate::Result<usize> {
        let mut con = Connection::open(&part)?;
        con.execute_batch(SCHEMA)?;
        let tx = con.transaction()?;
        let kept: std::collections::HashSet<i64> = hubs.iter().map(|h| h.0).collect();
        for (i, (id, kind, name, badge)) in hubs.iter().enumerate() {
            progress(i + 1, hubs.len());
            tx.execute("INSERT INTO hub VALUES(?,?,?,?)", rusqlite::params![id, kind, name, badge])?;
            for (game, title, _) in all(&format!("{API_URL}/{id}/games"))? {
                tx.execute("INSERT OR IGNORE INTO hub_game VALUES(?,?,?)", rusqlite::params![id, game, names::key(&title)])?;
            }
            if kind == "Subseries" {
                // linked hubs include the parent series
                for (other, title, _) in all(&format!("{API_URL}/{id}/links"))? {
                    if kept.contains(&other) && parse_title(&title).is_some_and(|(k, _)| k == "Series") {
                        tx.execute("INSERT OR IGNORE INTO hub_link VALUES(?,?)", rusqlite::params![id, other])?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(hubs.len())
    })();
    match result {
        Ok(n) => {
            std::fs::rename(&part, path)?;
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// A hubs index from lists: (id, kind, name), (hub, game, title), (subseries hub, series hub).
#[doc(hidden)]
pub fn create(path: &Path, hubs: &[(i64, &str, &str)], games: &[(i64, i64, &str)], links: &[(i64, i64)]) -> crate::Result<()> {
    let con = Connection::open(path)?;
    con.execute_batch(SCHEMA)?;
    for (id, kind, name) in hubs {
        con.execute("INSERT INTO hub(id, kind, name) VALUES(?,?,?)", rusqlite::params![id, kind, name])?;
    }
    for (hub, game, title) in games {
        con.execute("INSERT INTO hub_game VALUES(?,?,?)", rusqlite::params![hub, game, names::key(title)])?;
    }
    for (hub, other) in links {
        con.execute("INSERT INTO hub_link VALUES(?,?)", rusqlite::params![hub, other])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_titles() {
        assert_eq!(parse_title("[Subgenre - Turn-based RPG]"), Some(("Subgenre", "Turn-based RPG")));
        assert_eq!(parse_title("[Series - Mega Man - Battle Network]"), Some(("Series", "Mega Man - Battle Network")));
        assert_eq!(parse_title("[Hacks - Super Metroid]"), Some(("Hacks", "Super Metroid")));
        assert_eq!(parse_title("[Unlicensed Games - Mario]"), Some(("Unlicensed Games", "Mario")));
        assert_eq!(parse_title("[Meta|QA - No Hashes Linked]"), None);
        assert_eq!(parse_title("[Theme - Zombies]"), None);
        assert_eq!(parse_title("Super Metroid"), None);
    }

    #[test]
    fn pages() {
        // as the API answers: no "next" link, the page count in meta
        let body = r#"{"meta":{"page":{"currentPage":1,"lastPage":2}},"data":[{"type":"hubs","id":"1","attributes":{"title":"[Series - Mario]","badgeUrl":"https://media.retroachievements.org/Images/1.png"}}],"links":{"first":"x","last":"y"}}"#;
        assert_eq!(parse_page(body).unwrap(), (vec![(1, "[Series - Mario]".to_string(), Some("https://media.retroachievements.org/Images/1.png".to_string()))], true));
        assert_eq!(parse_page(r#"{"meta":{"page":{"currentPage":2,"lastPage":2}},"data":[]}"#).unwrap(), (vec![], false));
        assert_eq!(parse_page(r#"{"data":[],"links":{"next":"z"}}"#).unwrap(), (vec![], true));
        // the stand-in picture of a hub without one
        let body = r#"{"data":[{"id":"2","attributes":{"title":"[Publisher - iQue]","badgeUrl":"https://media.retroachievements.org/Images/000001.png"}}]}"#;
        assert_eq!(parse_page(body).unwrap().0[0].2, None);
    }

    #[test]
    fn series_genres_and_parents() {
        let dir = std::env::temp_dir().join(format!("gamechecker-hubs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("hubs.sqlite");
        let _ = std::fs::remove_file(&p);
        create(&p, &[(1, "Series", "Mario"), (2, "Subseries", "Paper Mario"), (3, "Genre", "Role-Playing Game")],
               &[(2, 10, "Paper Mario"), (3, 10, "Paper Mario"), (1, 11, "Super Mario World")], &[(2, 1)]).unwrap();
        let h = Hubs::open(&p);
        let names = |v: Vec<HubRef>| v.into_iter().map(|r| r.name).collect::<Vec<_>>();
        let mario = &h.of(Some(11), None)[0];
        assert_eq!((mario.id, mario.url.as_str(), &mario.badge), (1, "https://retroachievements.org/hub/1", &None));
        assert_eq!(names(h.of(Some(10), None)), ["Mario", "Paper Mario", "Role-Playing Game"]);
        // not listed under this id (another system's release): by title
        assert_eq!(names(h.of(Some(99), Some("Super Mario World"))), ["Mario"]);
        assert!(h.of(None, Some("Sonic")).is_empty());
        // a hack with a name of its own, in no series hub: its original's series
        let mut hack: Game = serde_json::from_value(serde_json::json!({
            "path": "a.sfc", "certainty": "found", "id": null, "system": {"id": "snes", "name": null, "certainty": "found"},
            "name": "Mario Odyssey 2D", "title": "Mario Odyssey 2D", "region": null, "tags": [], "serial": null,
            "matched_by": [], "sha1": null, "matched_bytes": 0, "based_on": "Super Mario World (USA)", "database": null,
            "metadata": {"retroachievements_id": 99}, "also_matches": [], "notes": []})).unwrap();
        h.annotate(&mut hack);
        assert_eq!((&hack.series, &hack.genres), (&vec!["Mario".to_string()], &vec![]));
        drop(h);
        std::fs::remove_file(&p).unwrap();
        // developer and publisher only by the game's own id; the rest by title too
        create(&p, &[(1, "Series", "Mortal Kombat"), (2, "Developer", "Probe"), (3, "Publisher", "Acclaim"), (4, "License", "Warner Brothers"),
                     (5, "Hacks", "Mortal Kombat"), (6, "Hacker", "Someone")],
               &[(1, 20, "Mortal Kombat"), (2, 20, "Mortal Kombat"), (3, 20, "Mortal Kombat"), (4, 20, "Mortal Kombat"),
                 (5, 30, "Mortal Kombat Plus"), (6, 30, "Mortal Kombat Plus")], &[]).unwrap();
        let h = Hubs::open(&p);
        let mut game = hack.clone();
        (game.based_on, game.title, game.series) = (None, Some("Mortal Kombat".into()), vec![]);
        game.metadata.insert("retroachievements_id".into(), 20.into());
        h.annotate(&mut game);
        assert_eq!((&game.series, &game.developers, &game.publishers, &game.licenses),
                   (&vec!["Mortal Kombat".to_string()], &vec!["Probe".to_string()], &vec!["Acclaim".to_string()], &vec!["Warner Brothers".to_string()]));
        let mut port = hack.clone();
        (port.based_on, port.title, port.series) = (None, Some("Mortal Kombat".into()), vec![]);
        h.annotate(&mut port);
        assert_eq!((port.series.len(), port.developers.len(), port.publishers.len(), port.licenses.len()), (1, 0, 0, 1));
        let mut plus = hack.clone();
        (plus.based_on, plus.title, plus.series) = (Some("Mortal Kombat".into()), Some("Mortal Kombat Plus".into()), vec![]);
        plus.metadata.insert("retroachievements_id".into(), 30.into());
        h.annotate(&mut plus);
        assert_eq!((plus.series, plus.hubs), (vec!["Mortal Kombat".to_string()], vec!["Hacks - Mortal Kombat".to_string(), "Hacker - Someone".to_string()]));
        drop(h);
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn key_setting() {
        set_key(Some("  abc "));
        assert_eq!(key().as_deref(), Some("abc"));
        set_key(Some(""));
        assert_eq!(key(), std::env::var("GAMECHECKER_RA_KEY").ok().filter(|k| !k.trim().is_empty()).map(|k| k.trim().to_string()));
    }
}
