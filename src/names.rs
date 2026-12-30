//! Game names in the No-Intro / Redump style: "Title (Region) (Other tags)".
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

const REGIONS: &[(&str, &str)] = &[
    ("usa", "USA"), ("us", "USA"), ("u", "USA"), ("europe", "Europe"), ("euro", "Europe"), ("e", "Europe"),
    ("japan", "Japan"), ("j", "Japan"), ("world", "World"), ("w", "World"), ("ue", "USA, Europe"),
    ("ju", "Japan, USA"), ("jue", "World"), ("korea", "Korea"), ("k", "Korea"), ("china", "China"),
    ("asia", "Asia"), ("taiwan", "Taiwan"), ("hong kong", "Hong Kong"), ("brazil", "Brazil"),
    ("australia", "Australia"), ("germany", "Germany"), ("france", "France"), ("spain", "Spain"),
    ("italy", "Italy"), ("uk", "UK"), ("canada", "Canada"), ("netherlands", "Netherlands"),
    ("sweden", "Sweden"), ("russia", "Russia"), ("scandinavia", "Scandinavia"),
];
const NUMERALS: &[(&str, &str)] = &[("ii", "2"), ("iii", "3"), ("iv", "4"), ("v", "5"), ("vi", "6"), ("vii", "7"), ("viii", "8")];

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
re!(VARIANT, r"(?i)\b(beta|proto|prototype|demo|sample|hack|pirate|virtual console|aftermarket|unl|promo|debug|alt|kiosk|preview|program|switch online|collection|classic mini|gamecube)\b");
// Some lists put the revision before the tags: "Star Fox Rev 2 (USA)", "Legend of Zelda Rev PRG0, The".
re!(REV, r"\s+(Rev \w+)(, The)?$");
re!(DUMP_FLAG, r"\[(h|t|p|b|o|f|tr|T[-+]|cr)\b[^\]]*\]|\[[htpbof]\d+[^\]]*\]");
re!(TAGGED, r"\s*[(\[][^)\]]*[)\]]");
re!(TAG, r"[(\[]([^)\]]*)[)\]]");
re!(UNOFFICIAL, r"(?i)\b(pirate|hack)\b");
re!(WORD, r"[a-z0-9]+");
re!(NOT_SLUG, r"[^a-z0-9]+");
re!(COLLECTOR, r"^\d{4} - |^[0-9A-Fa-f]{16}(?: - |[ _]+)|\s+#\s.*$");
static REGION_PREFIX: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    REGIONS.iter().filter(|(k, _)| k.len() > 1).map(|(k, v)| (Regex::new(&format!(r"^{}\b", regex::escape(k))).unwrap(), *v)).collect()
});

fn untagged(name: &str) -> String {
    TAGGED.replace_all(name, "").trim().to_string()
}

/// "Rev 1", "USA", "En,Ja" ...: the tags in brackets, and a revision written before them.
pub fn tags(name: &str) -> Vec<String> {
    let mut out: Vec<String> = REV.captures(&untagged(name)).map(|c| vec![c[1].to_string()]).unwrap_or_default();
    out.extend(TAG.captures_iter(name).map(|c| c[1].to_string()));
    out
}

/// The name without its tags.
pub fn title(name: &str) -> String {
    REV.replace(&untagged(name), "$2").into_owned()
}

/// ["USA", ...] from the tags of a game or file name.
pub fn regions(name: &str) -> Vec<String> {
    for tag in tags(name) {
        let mut found: Vec<String> = Vec::new();
        for part in tag.split(',') {
            let part = part.trim().to_lowercase();
            // arcade tags run on: "(World ver 3)", "(Euro v1.5, 92.12.07)"
            let hit = REGIONS.iter().find(|(k, _)| *k == part).map(|(_, v)| *v)
                .or_else(|| REGION_PREFIX.iter().find(|(r, _)| r.is_match(&part)).map(|(_, v)| *v));
            if let Some(hit) = hit {
                found.extend(hit.split(", ").map(String::from));
            }
        }
        if !found.is_empty() {
            let mut seen = Vec::new();
            for r in found {
                if !seen.contains(&r) {
                    seen.push(r);
                }
            }
            return seen;
        }
    }
    Vec::new()
}

/// Could these two region lists describe the same release? Unknown is compatible.
pub fn compatible(a: &[String], b: &[String]) -> bool {
    a.is_empty() || b.is_empty() || a.iter().chain(b).any(|r| r == "World") || a.iter().any(|r| b.contains(r))
}

/// A hack, translation, pirate copy or faulty dump.
pub fn is_unofficial(name: &str) -> bool {
    DUMP_FLAG.is_match(name) || UNOFFICIAL.is_match(&tags(name).join(" "))
}

/// Beta, demo, hack, re-release ...: not what a bare title refers to.
pub fn is_variant(name: &str) -> bool {
    is_unofficial(name) || VARIANT.is_match(&tags(name).join(" "))
}

fn ascii_fold(s: &str) -> String {
    s.nfkd().filter(|c| c.is_ascii()).collect()
}

/// Comparison key: case, punctuation, accents, "The" and II/2 do not matter.
pub fn key(name: &str) -> String {
    let t = ascii_fold(&title(name)).to_lowercase().replace('&', " and ").replace('\'', "");
    WORD.find_iter(&t)
        .map(|w| w.as_str())
        .filter(|w| *w != "the")
        .map(|w| NUMERALS.iter().find(|(k, _)| *k == w).map(|(_, v)| *v).unwrap_or(w))
        .collect()
}

pub fn slug(name: &str) -> String {
    let t = ascii_fold(name).to_lowercase().replace('\'', "");
    let s = NOT_SLUG.replace_all(&t, "-").trim_matches('-').to_string();
    if s.is_empty() { "unnamed".into() } else { s }
}

/// The name in a file name without what collectors add: "0056 - Name", "Name # NES", and a title ID as
/// 3DS files have: "0004000000125500 Name".
pub fn of_file(stem: &str) -> String {
    COLLECTOR.replace_all(stem, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts() {
        for (name, t, r, g) in [
            ("Star Fox Rev 2 (USA)", "Star Fox", vec!["USA"], vec!["Rev 2", "USA"]),
            ("Boogie Wings (Euro v1.5, 92.12.07)", "Boogie Wings", vec!["Europe"], vec!["Euro v1.5, 92.12.07"]),
            ("Kirby (U) [!]", "Kirby", vec!["USA"], vec!["U", "!"]),
            ("Legend of Zelda Rev PRG0, The (USA)", "Legend of Zelda, The", vec!["USA"], vec!["Rev PRG0", "USA"]),
            ("X (En,Ja)", "X", vec![], vec!["En,Ja"]),
        ] {
            assert_eq!((title(name), regions(name), tags(name)), (t.to_string(), r.iter().map(|s| s.to_string()).collect::<Vec<_>>(), g.iter().map(|s| s.to_string()).collect::<Vec<_>>()), "{name}");
        }
    }

    #[test]
    fn keys() {
        assert_eq!(key("Legend of Zelda, The (USA)"), key("THE LEGEND OF ZELDA"));
        assert_eq!(key("Mega Man V (USA)"), key("MEGAMAN5"));
        assert_ne!(key("Mega Man X"), key("Mega Man 10"));
        assert_eq!(slug("Pokémon Party mini"), "pokemon-party-mini");
        assert_eq!(of_file("Zelda 2 - the Adventure of Link # NES"), "Zelda 2 - the Adventure of Link");
        assert_eq!(of_file("0123 - Zelda"), "Zelda");
        assert_eq!((of_file("0004000000125500 Zelda").as_str(), of_file("000400000012550G Zelda").as_str(), of_file("0004000000125500").as_str()), ("Zelda", "000400000012550G Zelda", "0004000000125500"));
        assert!(is_unofficial("Super Metroid (Japan, USA)[h2]") && is_unofficial("X [T-En by Y]") && !is_unofficial("X (USA) [!]"));
    }
}
