//! gamechecker FILE_OR_FOLDER... : print what each game is.
use gamechecker::{readers, Checker};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: gamechecker [--json] [--quick] [--exclude SUBFOLDER]... [--art] [--sources] [--update WHICH] [--ra-key-file FILE] [--write-bundle FILE] [FILE_OR_FOLDER ...]

Identify game ROMs and disc images.

  --json               full results, one JSON object per line
  --quick              by header, name and size, without reading whole files; never certain
  --exclude SUBFOLDER  skip (repeatable)
  --art                also look up where its pictures are (needs --json and network)
  --sources            list the databases and whether newer ones exist
  --update WHICH       download databases: libretro, retroachievements, retroachievements-hubs or all
  --ra-key-file FILE   RetroAchievements web API key, needed for retroachievements-hubs (series and
                       genres and more); or set $GAMECHECKER_RA_KEY
  --write-bundle FILE  write a small stand-in for the databases (~4 MiB .xz), for programs to ship
                       with: see gamechecker::bundle";

fn fail(msg: &str) -> ExitCode {
    eprintln!("gamechecker: {msg}\n{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let (mut json, mut quick, mut art, mut sources) = (false, false, false, false);
    let (mut exclude, mut paths, mut update, mut bundle) = (Vec::new(), Vec::new(), None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--json" => json = true,
            "--quick" => quick = true,
            "--art" => art = true,
            "--sources" => sources = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" => {
                println!("gamechecker {}", gamechecker::VERSION);
                return ExitCode::SUCCESS;
            }
            "--exclude" => match args.next() {
                Some(v) => exclude.push(v),
                None => return fail("--exclude needs a folder"),
            },
            "--update" => match args.next().as_deref() {
                Some(v @ ("libretro" | "retroachievements" | "retroachievements-hubs" | "all")) => update = Some(v.to_string()),
                _ => return fail("--update needs one of libretro, retroachievements, retroachievements-hubs, all"),
            },
            // a file rather than the key itself, which would show in the list of processes
            "--ra-key-file" => match args.next().map(std::fs::read_to_string) {
                Some(Ok(k)) => gamechecker::set_retroachievements_key(Some(&k)),
                Some(Err(e)) => return fail(&format!("cannot read the key file: {e}")),
                None => return fail("--ra-key-file needs a file"),
            },
            "--write-bundle" => match args.next() {
                Some(v) => bundle = Some(PathBuf::from(v)),
                None => return fail("--write-bundle needs a file"),
            },
            s if s.starts_with("--") => return fail(&format!("unknown option {s}")),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    if art && !json {
        return fail("--art needs --json");
    }
    let (db_path, ra_path) = (gamechecker::database::default_path(), gamechecker::retroachievements::default_path());
    if let Some(which) = &update {
        #[cfg(feature = "download")]
        if let Err(e) = gamechecker::downloads::update((which != "all").then_some(which.as_str()), &db_path, &ra_path, &mut |m| eprintln!("{m}")) {
            eprintln!("gamechecker: {e}");
            return ExitCode::FAILURE;
        }
        #[cfg(not(feature = "download"))]
        return fail(&format!("cannot update {which}: built without the download feature"));
    }
    if let Some(out) = &bundle {
        match gamechecker::bundle::write(&db_path, &ra_path, &gamechecker::hubs::default_path(&ra_path), out) {
            Ok(n) => eprintln!("{}: {:.1} MiB", out.display(), n as f64 / 1048576.0),
            Err(e) => {
                eprintln!("gamechecker: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if sources {
        for s in gamechecker::downloads::sources(&db_path, &ra_path) {
            println!("{}: {}\n  from {}\n  in {}", s.id, s.name, s.url, s.path.display());
            if s.needs_key {
                println!("  needs a RetroAchievements API key ({})", if gamechecker::has_retroachievements_key() { "set" } else { "not set" });
            }
            match s.installed {
                None => println!("  not installed"),
                Some(t) => {
                    #[cfg(feature = "download")]
                    let state = match s.update_available() {
                        Ok(Some(true)) => "update available".to_string(),
                        Ok(Some(false)) => "up to date".to_string(),
                        Ok(None) => "server gives no date".to_string(),
                        Err(e) => format!("could not check: {e}"),
                    };
                    #[cfg(not(feature = "download"))]
                    let state = "not checked";
                    println!("  {}, {state}", date(t));
                }
            }
        }
    }
    if paths.is_empty() {
        return if update.is_some() || sources || bundle.is_some() { ExitCode::SUCCESS } else { fail("no files given") };
    }
    let checker = match Checker::open(&db_path, &ra_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    let mut out = std::io::stdout().lock();
    for top in &paths {
        let files: Vec<PathBuf> = if top.is_dir() { readers::walk_roms(top, &exclude).into_iter().map(|r| top.join(r)).collect() } else { vec![top.clone()] };
        for path in files {
            let game = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| if quick { checker.identify_quick(&path) } else { checker.identify(&path) })) {
                Ok(Ok(g)) => g,
                Ok(Err(e)) => {
                    eprintln!("{e}");
                    failed = true;
                    continue;
                }
                Err(_) => {
                    eprintln!("{}: internal error", path.display());
                    failed = true;
                    continue;
                }
            };
            if json {
                let mut v = serde_json::to_value(&game).unwrap();
                if art {
                    #[cfg(feature = "download")]
                    match checker.find_artwork(&game) {
                        Ok(found) => {
                            v["artwork"] = serde_json::Value::Object(found.into_iter().map(|(k, a)| (k, serde_json::to_value(a).unwrap())).collect());
                        }
                        Err(e) => {
                            eprintln!("{}: no artwork: {e}", path.display());
                            failed = true;
                        }
                    }
                }
                let _ = writeln!(out, "{}", python_json(&v));
            } else {
                let kinds: Vec<String> = game.series.iter().chain(&game.genres).cloned().collect();
                let kinds = if kinds.is_empty() { String::new() } else { format!("  ({})", kinds.join("; ")) };
                let _ = writeln!(out, "{:<10}{:<11}{}{kinds}  [{}]", game.certainty, game.system.id.as_deref().unwrap_or("?"), game.name.as_deref().unwrap_or("-"), path.display());
            }
            let _ = out.flush();
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn date(t: i64) -> String {
    let days = t.div_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as i64)
}

/// JSON with ", " and ": " separators, as Python's json.dumps writes it, so outputs compare.
fn python_json(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(python_json).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", Value::String(k.clone()), python_json(v))).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

