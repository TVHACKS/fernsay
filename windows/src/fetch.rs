//! Downloads the models in shared/models.json. A download goes on where it stopped, and a file gets its name only after its
//! checksum is right.
use crate::{net::bad, store::{self, Settings}};
use serde_json::{json, Value};
use std::{collections::HashMap, fs, io::{ErrorKind, Result, Write}, path::{Path, PathBuf}, sync::{Mutex, OnceLock, PoisonError}};

/// Asks for an address from this byte on. Hands over the status with each piece.
type Get<'a> = dyn FnMut(&str, u64, &mut dyn FnMut(u16, &[u8]) -> Result<()>) -> Result<u16> + 'a;

#[derive(Default, Clone)]
struct State {
    done: u64,
    running: bool,
    note: String,
}

static NOW: Mutex<Option<HashMap<String, State>>> = Mutex::new(None);

fn with<T>(what: &str, f: impl FnOnce(&mut State) -> T) -> T {
    f(NOW.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().entry(what.into()).or_default())
}

fn models() -> &'static Value {
    static ALL: OnceLock<Value> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../../shared/models.json")).expect("shared/models.json"))
}

fn files(what: &str) -> &'static [Value] {
    models()[what]["files"].as_array().map_or(&[], |f| f)
}

fn part(to: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", to.display()))
}

/// "671 MB" or "1.2 GB".
fn big(bytes: u64) -> String {
    if bytes < 1_000_000_000 { format!("{} MB", bytes / 1_000_000) } else { format!("{:.1} GB", bytes as f64 / 1e9) }
}

fn length(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |m| m.len())
}

/// How many bytes of these files are here.
fn here(dir: &Path, files: &[Value]) -> u64 {
    files.iter().map(|f| dir.join(f["to"].as_str().unwrap_or(""))).map(|to| length(&to).max(length(&part(&to)))).sum()
}

/// Gets the files that are missing, in the order of the list. `tell` hears how many bytes of all of them are here.
fn all(dir: &Path, files: &[Value], get: &mut Get, tell: &mut dyn FnMut(u64)) -> Result<()> {
    for f in files {
        let (to, size) = (dir.join(f["to"].as_str().unwrap_or("")), f["size"].as_u64().unwrap_or(0));
        if length(&to) == size {
            continue;
        }
        let part = part(&to);
        to.parent().map_or(Ok(()), fs::create_dir_all)?;
        if length(&part) > size {
            fs::remove_file(&part)?;
        }
        let before = here(dir, files) - length(&part);
        if length(&part) < size {
            let mut have = length(&part);
            let mut out = fs::OpenOptions::new().create(true).append(true).open(&part)?;
            let from = have;
            let mut first = true;
            get(f["url"].as_str().unwrap_or(""), from, &mut |status, bytes| {
                if status != 200 && status != 206 {
                    return Err(bad(&format!("status {status}")));
                }
                if std::mem::take(&mut first) && status == 200 && from > 0 {
                    out.set_len(0)?; // it began again from the start
                    have = 0;
                }
                out.write_all(bytes)?;
                have += bytes.len() as u64;
                if have > size {
                    return Err(bad("wrong size"));
                }
                tell(before + have);
                Ok(())
            })?;
            out.sync_all()?;
        }
        if length(&part) < size {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if sha256(&part)? != f["sha256"].as_str().unwrap_or("-") {
            fs::remove_file(&part)?;
            return Err(bad("damaged"));
        }
        fs::rename(&part, &to)?;
    }
    Ok(())
}

/// The cleanup model that older versions downloaded, and its size.
fn old(dir: &Path) -> (PathBuf, u64) {
    let f = &models()["cleanup"]["old"];
    (dir.join(f["to"].as_str().unwrap_or("-")), f["size"].as_u64().unwrap_or(0))
}

/// Deletes that model when the better one is here. If it was chosen in Settings, it stays.
fn clear(dir: &Path, set: &Settings) {
    let (old, size) = old(dir);
    let new = files("cleanup").iter().all(|f| length(&dir.join(f["to"].as_str().unwrap_or(""))) == f["size"].as_u64().unwrap_or(0));
    if new && length(&old) == size && Path::new(set.text("backup")) != old {
        let _ = fs::remove_file(&old);
    }
}

/// What is still missing for this app to work, for the Home page.
pub fn need(dir: &Path, set: &Settings) -> Vec<Value> {
    let mut out = Vec::new();
    #[cfg(windows)]
    if !crate::panel::may_listen() {
        out.push(json!({"id": "mic", "title": "Microphone", "why": "Fernsay may not listen yet.", "button": "Allow"}));
    }
    let mut model = |what: &str, why: &str| {
        let size: u64 = files(what).iter().filter_map(|f| f["size"].as_u64()).sum();
        let now = with(what, |s| s.clone());
        let there = here(dir, files(what));
        out.push(if now.running {
            let done = now.done.max(there);
            json!({"id": what, "title": models()[what]["name"], "why": if now.note.is_empty() { format!("{} of {}", big(done), big(size)) } else { now.note }, "at": done as f64 / size as f64})
        } else {
            let button = if there > 0 { "Continue".to_string() } else { format!("Download {}", big(size)) };
            json!({"id": what, "title": models()[what]["name"], "why": if now.note.is_empty() { why.to_string() } else { now.note }, "button": button})
        });
    };
    if store::speech_model(dir, set).is_none() {
        model("speech", "Turns your voice into words on this device. Fernsay needs it.");
    }
    if matches!(set.text("source"), "auto" | "device") {
        match store::cleanup_model(dir, set) {
            None => model("cleanup", "Fixes grammar and leaves out filler words on this device, when no server does it. Without it you get the text as spoken."),
            Some(m) if Path::new(&m) == old(dir).0 && set.text("backup") != m => {
                model("cleanup", "A better one is out: it understands corrections, lists and names better. Fernsay uses the old one until it is here, then deletes that.");
            }
            _ => {}
        }
    }
    #[cfg(windows)]
    if !has_runtime() {
        out.push(json!({"id": "runtime", "title": "Microsoft Visual C++ Runtime", "why": "The cleanup model needs it. Install it from Microsoft, then start Fernsay again.", "button": "Get it"}));
    }
    out
}

#[cfg(windows)]
pub use real::*;

#[cfg(windows)]
mod real {
    use super::*;
    use crate::{app, net::https, page};
    use std::{ptr::{null, null_mut}, time::{Duration, Instant}};
    use windows_sys::Win32::{Foundation::FreeLibrary, Security::Cryptography::*, System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32}};

    /// llama.cpp is built with Microsoft's compiler and needs its libraries.
    pub fn has_runtime() -> bool {
        ["msvcp140.dll", "vcruntime140.dll"].iter().all(|name| unsafe {
            let lib = LoadLibraryExW(app::wide(name).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            !lib.is_null() && FreeLibrary(lib) != 0
        })
    }

    /// Goes on with the downloads that were running when the app ended.
    pub fn resume(dir: &Path, app: isize) {
        for what in ["speech", "cleanup"] {
            if files(what).iter().any(|f| part(&dir.join(f["to"].as_str().unwrap_or(""))).exists()) {
                start(dir.to_path_buf(), app, what);
            }
        }
        if let Ok(set) = store::settings(dir) {
            clear(dir, &set); // what was still in use when the new one arrived
        }
    }

    /// Downloads a model in the background until it is here. `app` is the window that then loads it.
    pub fn start(dir: PathBuf, app: isize, what: &'static str) {
        if with(what, |s| std::mem::replace(&mut s.running, true)) {
            return;
        }
        with(what, |s| s.note.clear());
        std::thread::spawn(move || {
            let (mut pause, mut said) = (2, Instant::now());
            let failed = loop {
                let got = all(&dir, files(what), &mut |url, from, take| {
                    let (host, path) = url.trim_start_matches("https://").split_once('/').unwrap_or((url, ""));
                    let head = if from > 0 { format!("Range: bytes={from}-\r\n") } else { String::new() };
                    https::request(host, 443, &format!("/{path}"), &head, None, true, Instant::now() + Duration::from_secs(24 * 3600), take)
                }, &mut |done| {
                    pause = 2;
                    with(what, |s| {
                        s.done = done;
                        s.note.clear();
                    });
                    if said.elapsed() > Duration::from_millis(400) {
                        said = Instant::now();
                        page::progress();
                    }
                });
                match got {
                    Ok(()) => break String::new(),
                    Err(e) if e.kind() == ErrorKind::StorageFull => break "This drive is full. Free some space and try again.".into(),
                    Err(e) if e.kind() == ErrorKind::PermissionDenied => break format!("Fernsay can't write to its folder. {e}"),
                    Err(e) if e.to_string() == "damaged" || e.to_string() == "wrong size" => break "The download was damaged. Try again.".into(),
                    Err(e) if e.to_string().starts_with("status 4") => break format!("The model is not at its address any more ({e})."),
                    Err(_) => {
                        with(what, |s| s.note = "No connection. It goes on by itself.".into());
                        page::progress();
                        std::thread::sleep(Duration::from_secs(pause));
                        pause = (pause * 2).min(30);
                    }
                }
            };
            with(what, |s| *s = State { note: failed, ..Default::default() });
            app::post(app, app::SETTINGS, Box::default());
            page::changed();
            if let Ok(set) = store::settings(&dir) {
                clear(&dir, &set);
            }
        });
    }

    pub(super) fn sha256(file: &Path) -> Result<String> {
        use std::io::Read;
        let (mut f, mut buf, mut out) = (fs::File::open(file)?, vec![0u8; 1 << 20], [0u8; 32]);
        unsafe {
            let mut h = null_mut();
            let ok = |status: i32| if status < 0 { Err(bad("no SHA-256")) } else { Ok(()) };
            ok(BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, null_mut(), 0, null(), 0, 0))?;
            let done = (|| {
                loop {
                    match f.read(&mut buf)? {
                        0 => return ok(BCryptFinishHash(h, out.as_mut_ptr(), 32, 0)),
                        n => ok(BCryptHashData(h, buf.as_ptr(), n as u32, 0))?,
                    }
                }
            })();
            BCryptDestroyHash(h);
            done?;
        }
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(not(windows))]
fn sha256(file: &Path) -> Result<String> {
    let out = std::process::Command::new("sha256sum").arg(file).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).split(' ').next().unwrap_or("").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sound() {
        for what in ["speech", "cleanup"] {
            assert!(files(what).iter().all(|f| f["url"].as_str().unwrap().starts_with("https://") && f["sha256"].as_str().unwrap().len() == 64 && f["size"].as_u64().unwrap() > 0));
        }
        // A folder with this file in it counts as a speech model.
        assert_eq!(files("speech").last().unwrap()["to"], "speech/tokens.txt");
    }

    #[test]
    fn goes_on_where_it_stopped_and_checks_what_it_got() {
        let dir = std::env::temp_dir().join(format!("fernsay-fetch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let list = [
            json!({"to": "a/one", "size": 10, "sha256": "84d89877f0d4041efb6bf91a16f0248f2fd573e6af05c19f96bedb9f882f7882", "url": "1"}), // 0123456789
            json!({"to": "a/two", "size": 3, "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "url": "2"}), // abc
        ];
        let mut seen = 0;
        let mut run = |get: &mut Get| all(&dir, &list, get, &mut |n| seen = n);
        let name = |n: &str| dir.join("a").join(n);
        // The connection breaks after four bytes.
        let e = run(&mut |_, from, take| { assert_eq!(from, 0); take(200, b"0123")?; Err(ErrorKind::ConnectionReset.into()) }).unwrap_err();
        assert!(e.kind() == ErrorKind::ConnectionReset && !name("one").exists() && length(&name("one.part")) == 4);
        // It ends too early without an error, and the server had only taken the request from byte 4.
        let e = run(&mut |_, from, take| { assert_eq!(from, 4); take(206, b"45")?; Ok(206) }).unwrap_err();
        assert_eq!((e.kind(), length(&name("one.part"))), (ErrorKind::UnexpectedEof, 6));
        // This server starts over. The second file is wrong and does not get its name.
        let e = run(&mut |url, from, take| if url == "1" { assert_eq!(from, 6); take(200, b"01234")?; take(200, b"56789")?; Ok(200) } else { take(200, b"abd")?; Ok(200) }).unwrap_err();
        assert!(e.to_string() == "damaged" && fs::read(name("one")).unwrap() == b"0123456789" && !name("two").exists() && !name("two.part").exists());
        // An error page is not a file.
        assert_eq!(run(&mut |_, _, take| { take(404, b"no!")?; Ok(404) }).unwrap_err().to_string(), "status 404");
        assert_eq!(run(&mut |_, _, take| { take(200, b"abcd")?; Ok(200) }).unwrap_err().to_string(), "wrong size");
        run(&mut |url, _, take| { assert_eq!(url, "2"); take(200, b"abc")?; Ok(200) }).unwrap();
        run(&mut |_, _, _| panic!("nothing is missing")).unwrap();
        assert!(name("two").exists() && seen == 13);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn says_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("fernsay-need-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let ids = |set: Value| need(&dir, &Settings::new(&set)).iter().map(|n| (n["id"].as_str().unwrap().to_string(), n["button"].as_str().unwrap().to_string())).collect::<Vec<_>>();
        assert_eq!(ids(json!({})), [("speech".into(), "Download 671 MB".into()), ("cleanup".into(), "Download 1.2 GB".into())]);
        fs::write(dir.join("cleanup-muesli.gguf.part"), "x").unwrap();
        assert_eq!(ids(json!({}))[1].1, "Continue");
        assert_eq!(ids(json!({"source": "server"})).len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_better_model_replaces_the_old_one() {
        let dir = std::env::temp_dir().join(format!("fernsay-old-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, size: u64| fs::File::create(dir.join(name)).unwrap().set_len(size).unwrap(); // takes no space
        let (was, size) = old(&dir);
        let (none, mine) = (Settings::new(&json!({})), Settings::new(&json!({"backup": was.to_str()})));
        make("backup.gguf", size);
        let offered = |set: &Settings| need(&dir, set).iter().any(|n| n["why"].as_str().unwrap().starts_with("A better one"));
        assert!(offered(&none) && !offered(&mine));
        clear(&dir, &none);
        assert!(was.exists()); // the better one is not here yet
        make("cleanup-muesli.gguf", files("cleanup")[0]["size"].as_u64().unwrap());
        assert!(!offered(&none) && store::cleanup_model(&dir, &none).unwrap().ends_with("cleanup-muesli.gguf"));
        clear(&dir, &mine);
        assert!(was.exists());
        make("backup.gguf", 5); // not the one Fernsay got
        clear(&dir, &none);
        assert!(was.exists());
        make("backup.gguf", size);
        clear(&dir, &none);
        assert!(!was.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
