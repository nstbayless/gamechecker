//! Where to download a game's pictures, from libretro's thumbnail and menu icon collections.
//!
//! `artwork` gives addresses to try, best first, without using the network; `find_artwork` asks
//! the server which exist. Pictures are filed under the game's exact database name. Where that
//! release has none, those of the same game's other releases are tried: the cover can then be
//! another region's.
use crate::database::{Database, SYSTEMS};
use crate::identify::Game;
use crate::names;
use serde::Serialize;

pub const THUMBNAILS: &str = "https://raw.githubusercontent.com/libretro-thumbnails/{system}/master/{folder}/{name}.png";
pub const ICONS: &str = "https://raw.githubusercontent.com/libretro/retroarch-assets/master/xmb/{theme}/png/{name}.png";
pub const KINDS: &[(&str, &str)] = &[("boxart", "Named_Boxarts"), ("title_screen", "Named_Titles"), ("screenshot", "Named_Snaps"), ("logo", "Named_Logos")];
const MAX_TRIES: usize = 5;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Art {
    pub url: String,
    /// The release the picture is filed under.
    pub release: String,
}

/// Percent-encoding as Python's urllib.parse.quote (safe: letters, digits, "_.-~/").
pub fn quote(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// RetroArch's rule for file names.
fn quote_name(name: &str) -> String {
    quote(&name.chars().map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c }).collect::<String>())
}

/// [(kind, [Art])] for boxart, title_screen, screenshot and logo: likely addresses, best first.
pub fn artwork(game: &Game, db: &Database) -> Vec<(String, Vec<Art>)> {
    let releases = releases(game, db);
    KINDS.iter().map(|(kind, folder)| {
        (kind.to_string(), releases.iter().map(|(system, name)| Art {
            url: THUMBNAILS.replace("{system}", &quote(&system.replace(' ', "_"))).replace("{folder}", folder).replace("{name}", &quote_name(name)),
            release: name.clone(),
        }).collect())
    }).collect()
}

/// [(kind, Art or None)], checked with the server.
#[cfg(feature = "download")]
pub fn find_artwork(game: &Game, db: &Database) -> crate::Result<Vec<(String, Option<Art>)>> {
    let found = artwork(game, db);
    std::thread::scope(|s| {
        let jobs: Vec<_> = found.into_iter().map(|(kind, arts)| (kind, s.spawn(move || -> crate::Result<Option<Art>> {
            for a in arts {
                if let Some(url) = resolve(&a.url)? {
                    return Ok(Some(Art { url, release: a.release }));
                }
            }
            Ok(None)
        }))).collect();
        jobs.into_iter().map(|(k, j)| Ok((k, j.join().map_err(|_| crate::Error::Other("artwork lookup failed".into()))??))).collect()
    })
}

/// RetroArch's menu icons: [("system", url), ("game", url)], or empty for an unknown system.
/// Themes include "monochrome", "automatic" and "flatui".
pub fn system_icons(system_id: &str, theme: &str) -> Vec<(String, String)> {
    let name = if system_id == "arcade" { Some("FBNeo - Arcade Games") } else { SYSTEMS.iter().find(|(s, _)| *s == system_id).map(|(_, d)| d[0]) };
    let Some(name) = name else { return Vec::new() };
    [("system", ""), ("game", "-content")].iter()
        .map(|(what, suffix)| (what.to_string(), ICONS.replace("{theme}", theme).replace("{name}", &quote_name(&format!("{name}{suffix}")))))
        .collect()
}

/// [(database, name)] to look under, best first.
fn releases(game: &Game, db: &Database) -> Vec<(String, String)> {
    let (Some(name), Some(sid)) = (&game.name, &game.system.id) else { return Vec::new() };
    let mut out = Vec::new();
    if game.id.is_some() && game.database.as_deref() != Some("RetroAchievements") {
        out.push((game.database.clone().unwrap_or_default(), name.clone()));
    }
    let region: Vec<String> = game.region.as_deref().map(|r| r.split(", ").map(String::from).collect()).unwrap_or_default();
    for title in game.based_on.iter().chain(std::iter::once(name)) {
        let mut recs: Vec<_> = db.by_title(title, sid).into_iter().filter(|r| r.name.is_some()).collect();
        recs.sort_by_key(|r| std::cmp::Reverse((
            r.name.as_ref() == game.based_on.as_ref(),
            names::compatible(&r.regions, &region),
            !names::is_variant(r.name()),
            r.regions.iter().any(|x| ["USA", "World", "Europe"].contains(&x.as_str())),
            -(names::tags(r.name()).len() as i64),
        )));
        out.extend(recs.into_iter().map(|r| (r.database.clone(), r.name().to_string())));
    }
    let mut seen = Vec::new();
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen.truncate(MAX_TRIES);
    seen
}

/// The address of the picture itself, or None. Duplicates are links: a text file holding the
/// name of the real one.
#[cfg(feature = "download")]
fn resolve(url: &str) -> crate::Result<Option<String>> {
    let mut url = url.to_string();
    for _ in 0..3 {
        let h = crate::web::head(&url)?;
        if h.status == 404 {
            return Ok(None);
        }
        if (200..300).contains(&h.status) && h.content_type.starts_with("image/") {
            return Ok(Some(url));
        }
        let (status, body) = crate::web::get_prefix(&url, 1024)?;
        if status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            return Err(crate::Error::Network(format!("{url}: HTTP {status}")));
        }
        let target = String::from_utf8_lossy(&body).trim().to_string();
        if !target.ends_with(".png") {
            return Ok(None);
        }
        // https://host/owner/repo/branch/ + path
        let cut = url.match_indices('/').nth(5).map(|(i, _)| i + 1).unwrap_or(url.len());
        let (base, path) = url.split_at(cut);
        let mut parts: Vec<&str> = path.split('/').collect();
        parts.pop();
        let quoted = quote(&target);
        for p in quoted.split('/') {
            match p {
                "." | "" => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Ok(None);
                    }
                }
                p => parts.push(p),
            }
        }
        url = format!("{base}{}", parts.join("/"));
    }
    Ok(None)
}
