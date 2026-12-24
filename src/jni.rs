//! Java native methods for org.gamechecker.GameChecker (bindings/java). Strings cross as UTF-16;
//! failures become java.io.IOException.
#![allow(non_snake_case)]
use crate::ffi::{self, Context};
use jni_sys::{jclass, jlong, jstring, JNIEnv};
use serde_json::Value;
use std::ffi::CString;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

unsafe fn from_java(env: *mut JNIEnv, s: jstring) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let f = (**env).v1_1;
    let n = (f.GetStringLength)(env, s);
    let p = (f.GetStringChars)(env, s, ptr::null_mut());
    if p.is_null() {
        return None;
    }
    let out = String::from_utf16_lossy(std::slice::from_raw_parts(p, n as usize));
    (f.ReleaseStringChars)(env, s, p);
    Some(out)
}

unsafe fn to_java(env: *mut JNIEnv, s: &str) -> jstring {
    let u: Vec<u16> = s.encode_utf16().collect();
    ((**env).v1_1.NewString)(env, u.as_ptr(), u.len() as i32)
}

unsafe fn throw(env: *mut JNIEnv, msg: &str) {
    let f = (**env).v1_1;
    let cls = (f.FindClass)(env, c"java/io/IOException".as_ptr());
    if !cls.is_null() {
        let m = CString::new(msg.replace('\0', "")).unwrap();
        (f.ThrowNew)(env, cls, m.as_ptr());
    }
}

/// Run `f`; an error or panic is thrown as an IOException and `fallback` returned.
unsafe fn run<T>(env: *mut JNIEnv, fallback: T, f: impl FnOnce() -> crate::Result<T>) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            throw(env, &e.to_string());
            fallback
        }
        Err(_) => {
            throw(env, "internal error in gamechecker");
            fallback
        }
    }
}

unsafe fn cpath(env: *mut JNIEnv, s: jstring) -> Option<CString> {
    from_java(env, s).map(|s| CString::new(s.replace('\0', "")).unwrap())
}

fn ptr_of(c: &Option<CString>) -> *const std::ffi::c_char {
    c.as_ref().map(|c| c.as_ptr()).unwrap_or(ptr::null())
}

unsafe fn ctx<'a>(handle: jlong) -> crate::Result<&'a Context> {
    (handle as *const Context).as_ref().ok_or_else(|| crate::Error::Other("the GameChecker is closed".into()))
}

unsafe fn json_result(env: *mut JNIEnv, f: impl FnOnce() -> crate::Result<Value>) -> jstring {
    let s = run(env, None, || f().map(|v| Some(v.to_string())));
    s.map(|s| to_java(env, &s)).unwrap_or(ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_open(env: *mut JNIEnv, _: jclass, db: jstring, ra: jstring) -> jlong {
    let (db, ra) = (cpath(env, db), cpath(env, ra));
    run(env, 0, || Ok(Box::into_raw(Box::new(Context::open(ptr_of(&db), ptr_of(&ra))?)) as jlong))
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_close(_: *mut JNIEnv, _: jclass, handle: jlong) {
    ffi::gamechecker_close(handle as *mut Context);
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_identifyJson(env: *mut JNIEnv, _: jclass, handle: jlong, path: jstring) -> jstring {
    let path = cpath(env, path);
    json_result(env, || ctx(handle)?.identify(ffi::path_arg(ptr_of(&path))))
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_artworkJson(env: *mut JNIEnv, _: jclass, handle: jlong, game: jstring) -> jstring {
    let game = from_java(env, game).unwrap_or_default();
    json_result(env, || ctx(handle)?.artwork(&game))
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_findArtworkJson(env: *mut JNIEnv, _: jclass, handle: jlong, game: jstring) -> jstring {
    let game = from_java(env, game).unwrap_or_default();
    json_result(env, || {
        #[cfg(feature = "download")]
        return ctx(handle)?.find_artwork(&game);
        #[cfg(not(feature = "download"))]
        {
            let _ = (handle, game);
            Err(crate::Error::Other("built without the download feature".into()))
        }
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_systemIconsJson(env: *mut JNIEnv, _: jclass, system: jstring, theme: jstring) -> jstring {
    let (system, theme) = (from_java(env, system).unwrap_or_default(), from_java(env, theme).unwrap_or("monochrome".into()));
    json_result(env, || Ok(ffi::icons_value(&system, &theme)))
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_sourcesJson(env: *mut JNIEnv, _: jclass, db: jstring, ra: jstring) -> jstring {
    let (db, ra) = (cpath(env, db), cpath(env, ra));
    json_result(env, || {
        let (db, ra) = ffi::paths(ptr_of(&db), ptr_of(&ra));
        Ok(ffi::sources_value(&db, &ra))
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_update(env: *mut JNIEnv, _: jclass, source: jstring, db: jstring, ra: jstring) {
    let (source, db, ra) = (from_java(env, source), cpath(env, db), cpath(env, ra));
    run(env, (), || ffi::update(source.as_deref(), ptr_of(&db), ptr_of(&ra)));
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_setRetroAchievementsKey(env: *mut JNIEnv, _: jclass, key: jstring) {
    let key = from_java(env, key);
    run(env, (), || {
        crate::set_retroachievements_key(key.as_deref());
        Ok(())
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_hasRetroAchievementsKey(_: *mut JNIEnv, _: jclass) -> jni_sys::jboolean {
    catch_unwind(crate::has_retroachievements_key).unwrap_or(false).into()
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_listRomsJson(env: *mut JNIEnv, _: jclass, folder: jstring) -> jstring {
    let folder = cpath(env, folder);
    json_result(env, || {
        let dir = ffi::path_arg(ptr_of(&folder)).ok_or_else(|| crate::Error::Other("no folder given".into()))?;
        Ok(Value::Array(crate::readers::walk_roms(&dir, &[]).into_iter().map(|p| Value::String(p.to_string_lossy().into_owned())).collect()))
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_gamechecker_GameChecker_version(env: *mut JNIEnv, _: jclass) -> jstring {
    to_java(env, crate::VERSION)
}

