//! C ABI (see include/gamechecker.h). Every call catches panics; strings are UTF-8.
use crate::{art, downloads, retroachievements, database, Checker, Game};
use serde_json::Value;
use std::ffi::{c_char, c_int, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr;
use std::sync::Mutex;

pub struct Context {
    checker: Mutex<Checker>,
}

/// A JSON value: a whole result, or (borrowed) a part of one. Strings are kept NUL-terminated,
/// so they can be handed out as they are.
pub enum ValueTree {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(CString),
    Array(Vec<ValueTree>),
    Object(Vec<(CString, ValueTree)>),
}

fn c(s: String) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

impl From<Value> for ValueTree {
    fn from(v: Value) -> Self {
        match v {
            Value::Null => ValueTree::Null,
            Value::Bool(b) => ValueTree::Bool(b),
            Value::Number(n) => ValueTree::Number(n),
            Value::String(s) => ValueTree::String(c(s)),
            Value::Array(a) => ValueTree::Array(a.into_iter().map(Into::into).collect()),
            Value::Object(o) => ValueTree::Object(o.into_iter().map(|(k, v)| (c(k), v.into())).collect()),
        }
    }
}

impl ValueTree {
    fn to_json(&self) -> Value {
        let s = |c: &CString| c.to_string_lossy().into_owned();
        match self {
            ValueTree::Null => Value::Null,
            ValueTree::Bool(b) => Value::Bool(*b),
            ValueTree::Number(n) => Value::Number(n.clone()),
            ValueTree::String(x) => Value::String(s(x)),
            ValueTree::Array(a) => Value::Array(a.iter().map(ValueTree::to_json).collect()),
            ValueTree::Object(o) => Value::Object(o.iter().map(|(k, v)| (s(k), v.to_json())).collect()),
        }
    }
}

pub(crate) fn path_arg(p: *const c_char) -> Option<PathBuf> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) };
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(s.to_bytes())))
    }
    #[cfg(not(unix))]
    Some(PathBuf::from(s.to_string_lossy().into_owned()))
}

fn str_arg<'a>(p: *const c_char) -> Option<std::borrow::Cow<'a, str>> {
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy())
}

fn cstring(s: String) -> *mut c_char {
    CString::new(s.replace('\0', "")).unwrap().into_raw()
}

fn set_err(err: *mut *mut c_char, msg: String) {
    if !err.is_null() {
        unsafe { *err = cstring(msg) };
    }
}

/// Run `f`; on an error or a panic set *err and return `fallback`.
fn guard<T>(err: *mut *mut c_char, fallback: T, f: impl FnOnce() -> crate::Result<T>) -> T {
    if !err.is_null() {
        unsafe { *err = ptr::null_mut() };
    }
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            set_err(err, e.to_string());
            fallback
        }
        Err(_) => {
            set_err(err, "internal error in gamechecker".into());
            fallback
        }
    }
}

pub(crate) fn paths(db: *const c_char, ra: *const c_char) -> (PathBuf, PathBuf) {
    (path_arg(db).unwrap_or_else(database::default_path), path_arg(ra).unwrap_or_else(retroachievements::default_path))
}

pub(crate) fn artwork_value(found: Vec<(String, Vec<art::Art>)>) -> Value {
    Value::Object(found.into_iter().map(|(k, a)| (k, serde_json::to_value(a).unwrap())).collect())
}

#[cfg(feature = "download")]
pub(crate) fn found_value(found: Vec<(String, Option<art::Art>)>) -> Value {
    Value::Object(found.into_iter().map(|(k, a)| (k, serde_json::to_value(a).unwrap())).collect())
}

pub(crate) fn sources_value(db: &std::path::Path, ra: &std::path::Path) -> Value {
    serde_json::to_value(downloads::sources(db, ra)).unwrap()
}

pub(crate) fn icons_value(system: &str, theme: &str) -> Value {
    Value::Object(art::system_icons(system, theme).into_iter().map(|(k, v)| (k, Value::String(v))).collect())
}

impl Context {
    pub(crate) fn open(db: *const c_char, ra: *const c_char) -> crate::Result<Context> {
        let (db, ra) = paths(db, ra);
        Ok(Context { checker: Mutex::new(Checker::open(&db, &ra)?) })
    }

    fn with<T>(&self, f: impl FnOnce(&Checker) -> crate::Result<T>) -> crate::Result<T> {
        let c = self.checker.lock().unwrap_or_else(|p| p.into_inner());
        f(&c)
    }

    pub(crate) fn identify(&self, path: Option<PathBuf>) -> crate::Result<Value> {
        let path = path.ok_or_else(|| crate::Error::Other("no path given".into()))?;
        self.with(|c| Ok(serde_json::to_value(c.identify(&path)?)?))
    }

    fn identify_quick(&self, path: Option<PathBuf>) -> crate::Result<Value> {
        let path = path.ok_or_else(|| crate::Error::Other("no path given".into()))?;
        self.with(|c| Ok(serde_json::to_value(c.identify_quick(&path)?)?))
    }

    pub(crate) fn artwork(&self, game: &str) -> crate::Result<Value> {
        let g: Game = serde_json::from_str(game)?;
        self.with(|c| Ok(artwork_value(c.artwork(&g))))
    }

    #[cfg(feature = "download")]
    pub(crate) fn find_artwork(&self, game: &str) -> crate::Result<Value> {
        let g: Game = serde_json::from_str(game)?;
        self.with(|c| Ok(found_value(c.find_artwork(&g)?)))
    }
}

pub(crate) fn update(source: Option<&str>, db: *const c_char, ra: *const c_char) -> crate::Result<()> {
    #[cfg(feature = "download")]
    {
        let (db, ra) = paths(db, ra);
        downloads::update(source, &db, &ra, &mut |_| {})
    }
    #[cfg(not(feature = "download"))]
    {
        let _ = (source, db, ra);
        Err(crate::Error::Other("built without the download feature".into()))
    }
}

// ------------------------------------------------------------------ context

/// Open the databases; NULL paths mean the defaults. NULL on failure, with *err set.
#[no_mangle]
pub extern "C" fn gamechecker_open(db: *const c_char, ra: *const c_char, err: *mut *mut c_char) -> *mut Context {
    guard(err, ptr::null_mut(), || Ok(Box::into_raw(Box::new(Context::open(db, ra)?))))
}

#[no_mangle]
pub extern "C" fn gamechecker_close(ctx: *mut Context) {
    if !ctx.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(ctx) })));
    }
}

fn ctx_ref<'a>(ctx: *const Context) -> crate::Result<&'a Context> {
    unsafe { ctx.as_ref() }.ok_or_else(|| crate::Error::Other("no gamechecker context".into()))
}

fn json_out(err: *mut *mut c_char, f: impl FnOnce() -> crate::Result<Value>) -> *mut c_char {
    guard(err, ptr::null_mut(), || Ok(cstring(f()?.to_string())))
}

fn value_out(err: *mut *mut c_char, f: impl FnOnce() -> crate::Result<Value>) -> *mut ValueTree {
    guard(err, ptr::null_mut(), || Ok(Box::into_raw(Box::new(ValueTree::from(f()?)))))
}

/// The result for one file as JSON. Free with gamechecker_string_free.
#[no_mangle]
pub extern "C" fn gamechecker_identify_json(ctx: *const Context, path: *const c_char, err: *mut *mut c_char) -> *mut c_char {
    json_out(err, || ctx_ref(ctx)?.identify(path_arg(path)))
}

/// The same by its header, name and size only. Free with gamechecker_string_free.
#[no_mangle]
pub extern "C" fn gamechecker_identify_quick_json(ctx: *const Context, path: *const c_char, err: *mut *mut c_char) -> *mut c_char {
    json_out(err, || ctx_ref(ctx)?.identify_quick(path_arg(path)))
}

/// The result for one file as a value tree. Free with gamechecker_value_free.
#[no_mangle]
pub extern "C" fn gamechecker_identify(ctx: *const Context, path: *const c_char, err: *mut *mut c_char) -> *mut ValueTree {
    value_out(err, || ctx_ref(ctx)?.identify(path_arg(path)))
}

/// Likely picture addresses for a result (its JSON), without using the network.
#[no_mangle]
pub extern "C" fn gamechecker_artwork_json(ctx: *const Context, game_json: *const c_char, err: *mut *mut c_char) -> *mut c_char {
    json_out(err, || ctx_ref(ctx)?.artwork(&str_arg(game_json).unwrap_or_default()))
}

/// The pictures that exist, asked of the server.
#[no_mangle]
pub extern "C" fn gamechecker_find_artwork_json(ctx: *const Context, game_json: *const c_char, err: *mut *mut c_char) -> *mut c_char {
    json_out(err, || {
        #[cfg(feature = "download")]
        return ctx_ref(ctx)?.find_artwork(&str_arg(game_json).unwrap_or_default());
        #[cfg(not(feature = "download"))]
        {
            let _ = (ctx, game_json);
            Err(crate::Error::Other("built without the download feature".into()))
        }
    })
}

/// RetroArch menu icons of a system: {"system": url, "game": url}, or {}. theme NULL = "monochrome".
#[no_mangle]
pub extern "C" fn gamechecker_system_icons_json(system: *const c_char, theme: *const c_char) -> *mut c_char {
    json_out(ptr::null_mut(), || Ok(icons_value(&str_arg(system).unwrap_or_default(), &str_arg(theme).unwrap_or("monochrome".into()))))
}

/// The databases: where they come from, where they are kept, and how new they are.
#[no_mangle]
pub extern "C" fn gamechecker_sources_json(db: *const c_char, ra: *const c_char) -> *mut c_char {
    json_out(ptr::null_mut(), || {
        let (db, ra) = paths(db, ra);
        Ok(sources_value(&db, &ra))
    })
}

/// 1, 0, or -1 if the server does not say (RetroAchievements) or cannot be reached (*err set).
#[no_mangle]
pub extern "C" fn gamechecker_update_available(source: *const c_char, db: *const c_char, ra: *const c_char, err: *mut *mut c_char) -> c_int {
    guard(err, -1, || {
        let (db, ra) = paths(db, ra);
        let id = str_arg(source).unwrap_or_default();
        let s = downloads::sources(&db, &ra).into_iter().find(|s| s.id == id).ok_or_else(|| crate::Error::Other(format!("unknown source {id:?}")))?;
        #[cfg(feature = "download")]
        return Ok(s.update_available()?.map(c_int::from).unwrap_or(-1));
        #[cfg(not(feature = "download"))]
        Ok(if s.installed.is_none() { 1 } else { -1 })
    })
}

/// Download and convert a database ("libretro", "retroachievements"; NULL = all). 0 on success.
#[no_mangle]
pub extern "C" fn gamechecker_update(source: *const c_char, db: *const c_char, ra: *const c_char, err: *mut *mut c_char) -> c_int {
    guard(err, -1, || update(str_arg(source).as_deref(), db, ra).map(|_| 0))
}

/// Candidate ROMs under a folder (paths relative to it), as a JSON array.
#[no_mangle]
pub extern "C" fn gamechecker_list_roms_json(folder: *const c_char, err: *mut *mut c_char) -> *mut c_char {
    json_out(err, || {
        let dir = path_arg(folder).ok_or_else(|| crate::Error::Other("no folder given".into()))?;
        Ok(Value::Array(crate::readers::walk_roms(&dir, &[]).into_iter().map(|p| Value::String(p.to_string_lossy().into_owned())).collect()))
    })
}

#[no_mangle]
pub extern "C" fn gamechecker_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// The RetroAchievements web API key, for this process; NULL or "" forgets it.
#[no_mangle]
pub extern "C" fn gamechecker_set_retroachievements_key(key: *const c_char) {
    let _ = catch_unwind(AssertUnwindSafe(|| crate::set_retroachievements_key(str_arg(key).as_deref())));
}

/// 1 if a RetroAchievements key is set (here or in $GAMECHECKER_RA_KEY), else 0.
#[no_mangle]
pub extern "C" fn gamechecker_has_retroachievements_key() -> c_int {
    catch_unwind(crate::has_retroachievements_key).unwrap_or(false) as c_int
}

#[no_mangle]
pub extern "C" fn gamechecker_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

// ------------------------------------------------------------------ values

/// Parse JSON (such as a saved result) into a value tree; NULL if it is not JSON.
#[no_mangle]
pub extern "C" fn gamechecker_parse(json: *const c_char, err: *mut *mut c_char) -> *mut ValueTree {
    value_out(err, || Ok(serde_json::from_str(&str_arg(json).unwrap_or_default())?))
}

#[no_mangle]
pub extern "C" fn gamechecker_value_free(v: *mut ValueTree) {
    if !v.is_null() {
        drop(unsafe { Box::from_raw(v) });
    }
}

/// `path`: keys and array indices joined by '.', such as "system.id" or "tags.0"; NULL or "" is v.
fn at<'a>(v: *const ValueTree, path: *const c_char) -> Option<&'a ValueTree> {
    let mut cur = unsafe { v.as_ref() }?;
    let path = str_arg(path).unwrap_or_default();
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = match cur {
            ValueTree::Object(o) => &o.iter().find(|(k, _)| k.to_bytes() == part.as_bytes())?.1,
            ValueTree::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// A part of a value, borrowed: valid until the whole is freed. NULL if there is none.
#[no_mangle]
pub extern "C" fn gamechecker_value_at(v: *const ValueTree, path: *const c_char) -> *const ValueTree {
    catch_unwind(|| at(v, path).map(|x| x as *const ValueTree).unwrap_or(ptr::null())).unwrap_or(ptr::null())
}

/// GAMECHECKER_MISSING (-1), _NULL (0), _BOOL, _NUMBER, _STRING, _ARRAY, _OBJECT (5).
#[no_mangle]
pub extern "C" fn gamechecker_type(v: *const ValueTree, path: *const c_char) -> c_int {
    catch_unwind(|| match at(v, path) {
        None => -1,
        Some(ValueTree::Null) => 0,
        Some(ValueTree::Bool(_)) => 1,
        Some(ValueTree::Number(_)) => 2,
        Some(ValueTree::String(_)) => 3,
        Some(ValueTree::Array(_)) => 4,
        Some(ValueTree::Object(_)) => 5,
    }).unwrap_or(-1)
}

/// A string, borrowed from v; NULL if it is not a string.
#[no_mangle]
pub extern "C" fn gamechecker_string(v: *const ValueTree, path: *const c_char) -> *const c_char {
    catch_unwind(|| match at(v, path) {
        Some(ValueTree::String(s)) => s.as_ptr(),
        _ => ptr::null(),
    }).unwrap_or(ptr::null())
}

/// A number (booleans give 0 or 1); 0 if it is neither.
#[no_mangle]
pub extern "C" fn gamechecker_number(v: *const ValueTree, path: *const c_char) -> f64 {
    catch_unwind(|| match at(v, path) {
        Some(ValueTree::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(ValueTree::Bool(b)) => *b as u8 as f64,
        _ => 0.0,
    }).unwrap_or(0.0)
}

/// Number of entries of an array or object; 0 otherwise.
#[no_mangle]
pub extern "C" fn gamechecker_count(v: *const ValueTree, path: *const c_char) -> usize {
    catch_unwind(|| match at(v, path) {
        Some(ValueTree::Array(a)) => a.len(),
        Some(ValueTree::Object(o)) => o.len(),
        _ => 0,
    }).unwrap_or(0)
}

/// The key of an object's index-th entry (in order), borrowed; NULL if there is none.
#[no_mangle]
pub extern "C" fn gamechecker_key(v: *const ValueTree, path: *const c_char, index: usize) -> *const c_char {
    catch_unwind(|| match at(v, path) {
        Some(ValueTree::Object(o)) => o.get(index).map(|(k, _)| k.as_ptr()).unwrap_or(ptr::null()),
        _ => ptr::null(),
    }).unwrap_or(ptr::null())
}

/// The index-th entry of an array or object, borrowed; NULL if there is none.
#[no_mangle]
pub extern "C" fn gamechecker_child(v: *const ValueTree, path: *const c_char, index: usize) -> *const ValueTree {
    catch_unwind(|| match at(v, path) {
        Some(ValueTree::Array(a)) => a.get(index).map(|x| x as *const ValueTree).unwrap_or(ptr::null()),
        Some(ValueTree::Object(o)) => o.get(index).map(|(_, x)| x as *const ValueTree).unwrap_or(ptr::null()),
        _ => ptr::null(),
    }).unwrap_or(ptr::null())
}

/// A value (or part) as JSON. Free with gamechecker_string_free.
#[no_mangle]
pub extern "C" fn gamechecker_json(v: *const ValueTree, path: *const c_char) -> *mut c_char {
    catch_unwind(|| at(v, path).map(|x| cstring(x.to_json().to_string())).unwrap_or(ptr::null_mut())).unwrap_or(ptr::null_mut())
}
