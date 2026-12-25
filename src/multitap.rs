//! Which adapter a cartridge for more than two players expects, on systems that had several.
//!
//! The wrong one does more than leave players out: some games hang with it.
use crate::{hashing, headers, readers};
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

pub const FOUR_SCORE: &str = "fourscore"; // NES Four Score or Satellite
pub const FAMICOM: &str = "famicom"; // adapter in the Famicom's expansion port
pub const TEAM_PLAYER: &str = "teamplayer"; // Sega's Team Player; which port is not known
pub const TEAM_PLAYER_1: &str = "teamplayer1"; // ... in the first port
pub const TEAM_PLAYER_2: &str = "teamplayer2"; // ... in the second
pub const FOUR_WAY_PLAY: &str = "4wayplay"; // EA's 4 Way Play, which takes both ports
pub const J_CART: &str = "jcart"; // Codemasters' cartridge with two ports of its own
pub const ADAPTERS: &[&str] = &[FOUR_SCORE, FAMICOM, TEAM_PLAYER, TEAM_PLAYER_1, TEAM_PLAYER_2, FOUR_WAY_PLAY, J_CART];

/// By checksum, and discs by product code
static GAMES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    include_str!("multitap.tsv").lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut fields = l.split('\t').skip(1);
        Some((fields.next()?, fields.next()?))
    }).collect()
});

/// One of [`ADAPTERS`], if this ROM is listed. `ext` is its file's extension, in lower case.
pub fn of_rom(data: &[u8], ext: &str) -> Option<&'static str> {
    hashing::of_rom(data, ext).iter().find_map(|h| GAMES.get(format!("{:08x}", u32::from_be_bytes(h.crc)).as_str()).copied())
}

/// The same for a Mega-CD disc, by the product code in its header. The last part of a code can be the
/// region's: T-50025-05.
pub fn of_code(code: &str) -> Option<&'static str> {
    let shorter = code.rsplit_once('-').map(|(first, _)| first);
    [Some(code), shorter].into_iter().flatten().filter(|c| c.len() > 3).find_map(|c| GAMES.get(c).copied())
}

/// The same for a file: a cartridge's, perhaps in an archive, or a Mega-CD disc's. Needs no database.
pub fn of_file(path: &Path) -> Option<&'static str> {
    const LARGEST: u64 = 16 << 20;
    let ext = readers::ext_of(&path.to_string_lossy());
    if ext == "zip" || ext == "7z" {
        let entries = readers::archive_entries(path)?;
        return entries.iter().filter(|e| e.size <= LARGEST).find_map(|e| of_rom(&e.read(e.size as usize), &readers::ext_of(&e.name)));
    }
    if ["cue", "chd", "iso", "bin"].contains(&ext.as_str()) {
        if let Some(code) = readers::open_disc(path).and_then(|disc| headers::of_disc("segacd", &disc).code) {
            return of_code(&code);
        }
    }
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    of_rom(&std::fs::read(path).ok()?, &ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sound() {
        let lines: Vec<Vec<&str>> = include_str!("multitap.tsv").lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect()).collect();
        assert_eq!(GAMES.len(), lines.len(), "a checksum is broken or there twice");
        for l in &lines {
            assert!(l.len() == 4 && ["nes", "megadrive", "32x", "segacd"].contains(&l[0]) && (l[0] == "segacd" || l[1].len() == 8 && u32::from_str_radix(l[1], 16).is_ok()) && ADAPTERS.contains(&l[2]), "{l:?}");
        }
        assert_eq!(GAMES["f1ecc4df"], FOUR_WAY_PLAY); // General Chaos
        assert_eq!(GAMES["dc678f6d"], TEAM_PLAYER_2); // Columns III
        assert_eq!(GAMES["0c401790"], FAMICOM); // Bomber Man II
        // Bill Walsh College Football, in Europe and the USA
        assert_eq!([of_code("T-50025-05"), of_code("T-50025"), of_code("T-1")], [Some(FOUR_WAY_PLAY), Some(FOUR_WAY_PLAY), None]);
    }

    #[test]
    fn discs() {
        let mut disc = vec![0u8; 2048 * 32];
        disc[..14].copy_from_slice(b"SEGADISCSYSTEM");
        disc[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        disc[0x180..0x18E].copy_from_slice(b"GM T-50015 -00");
        let path = std::env::temp_dir().join(format!("gamechecker-multitap-{}.iso", std::process::id()));
        std::fs::write(&path, disc).unwrap();
        let found = of_file(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(found, Some(FOUR_WAY_PLAY));
    }

    #[test]
    fn unknown_games() {
        assert_eq!(of_rom(b"something else", "md"), None);
        assert_eq!(of_file(Path::new("/nonexistent/game.md")), None);
    }
}
