//! Settings and the text history, both in one folder on this device. The window and the dictation thread share them.
use crate::{cleanup::Term, knobs};
use serde_json::{json, Map, Value};
use std::{fs, io, path::{Path, PathBuf}, sync::{Mutex, MutexGuard, PoisonError}};

const DAY: u64 = 24 * 3600;

/// Held while a file is read and written back, so no change gets lost.
static FILES: Mutex<()> = Mutex::new(());

fn hold() -> MutexGuard<'static, ()> {
    FILES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The settings of shared/settings.json, each one safe to use as it is, and the dictionary.
#[derive(Default)]
pub struct Settings {
    all: Map<String, Value>,
    pub terms: Vec<Term>,
}

impl Settings {
    /// Settings in the config that are missing or make no sense get their default.
    pub fn new(config: &Value) -> Settings {
        let all = knobs::items().iter().map(|i| {
            let id = i["id"].as_str().unwrap_or("");
            (id.to_string(), knobs::valid(id, &config[id]).unwrap_or_else(|| i["default"].clone()))
        });
        let terms = config["terms"].as_array().into_iter().flatten().filter_map(|t| {
            Some(Term { word: t["word"].as_str()?.to_string(), heard: t["heard"].as_str().map(str::to_string) })
        });
        Settings { all: all.collect(), terms: terms.collect() }
    }

    pub fn all(&self) -> &Map<String, Value> {
        &self.all
    }

    pub fn text(&self, id: &str) -> &str {
        self.all.get(id).and_then(Value::as_str).unwrap_or("")
    }

    pub fn num(&self, id: &str) -> u64 {
        self.all.get(id).and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn on(&self, id: &str) -> bool {
        self.all.get(id).is_some_and(|v| v == true)
    }
}

pub fn settings(dir: &Path) -> Result<Settings, String> {
    let file = dir.join("config.json");
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Settings::new(&serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?))
}

/// The settings when the app starts. A file that cannot be read is put aside and new settings begin; then this says so.
pub fn first(dir: &Path) -> (Settings, Option<&'static str>) {
    let file = dir.join("config.json");
    match settings(dir) {
        Ok(s) if fs::read_to_string(&file).is_ok_and(|t| t.trim_start().starts_with('{')) => (s, None),
        _ => {
            let there = file.exists();
            let _ = fs::create_dir_all(dir);
            let saved = (!there || fs::rename(&file, dir.join("config.broken.json")).is_ok()) && fs::write(&file, "{}").is_ok();
            let why = match (saved, there) {
                (false, _) => Some("Fernsay can't save its settings."),
                (_, true) => Some("The settings were damaged, so Fernsay started new ones."),
                _ => None,
            };
            (Settings::new(&Value::Null), why)
        }
    }
}

/// The folders and files in the app's folder that `fits`, by path.
fn found(dir: &Path, fits: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| fits(p)).map(|p| p.display().to_string()).collect();
    all.sort();
    all
}

pub fn speech_models(dir: &Path) -> Vec<String> {
    found(dir, |p| p.join("tokens.txt").exists())
}

pub fn cleanup_models(dir: &Path) -> Vec<String> {
    found(dir, |p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf")))
}

/// What Fernsay downloads, the best one first. The others are from older versions.
const CLEANUP: [&str; 2] = ["cleanup-muesli.gguf", "backup.gguf"];

/// The chosen speech model, or the first one there is.
pub fn speech_model(dir: &Path, set: &Settings) -> Option<String> {
    let mine = set.text("model");
    if Path::new(mine).join("tokens.txt").exists() { Some(mine.to_string()) } else { speech_models(dir).into_iter().next() }
}

/// The chosen cleanup model for this device, or the best one there is.
pub fn cleanup_model(dir: &Path, set: &Settings) -> Option<String> {
    let mine = set.text("backup");
    if !mine.is_empty() && Path::new(mine).exists() {
        return Some(mine.to_string());
    }
    let all = cleanup_models(dir);
    CLEANUP.iter().find_map(|n| all.iter().find(|p| Path::new(p).file_name().is_some_and(|f| f.eq_ignore_ascii_case(n)))).or(all.first()).cloned()
}

/// Changes one setting and leaves the rest of the file as it is.
pub fn save(dir: &Path, name: &str, value: Value) -> io::Result<()> {
    change(dir, |v| v[name] = value)
}

/// Puts these settings back to their defaults.
pub fn reset(dir: &Path, names: &[&str]) -> io::Result<()> {
    change(dir, |v| {
        if let Some(all) = v.as_object_mut() {
            names.iter().filter(|n| knobs::items().iter().any(|i| i["id"] == **n)).for_each(|n| {
                all.remove(*n);
            });
        }
    })
}

fn change(dir: &Path, how: impl FnOnce(&mut Value)) -> io::Result<()> {
    let _held = hold();
    let file = dir.join("config.json");
    let mut v: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
    how(&mut v);
    let part = dir.join("config.part");
    fs::write(&part, serde_json::to_string_pretty(&v)?)?;
    fs::rename(part, file)
}

/// Puts `new` where `old` was in the dictionary, or adds it, or only takes `old` out. A word is listed once.
pub fn set_term(dir: &Path, old: &str, new: &str) -> io::Result<()> {
    let new = new.trim();
    change(dir, |v| {
        let mut all: Vec<Value> = v["terms"].as_array().cloned().unwrap_or_default();
        let is = |t: &Value, word: &str| t["word"].as_str().is_some_and(|w| w.to_lowercase() == word.to_lowercase());
        let at = all.iter().position(|t| is(t, old)).unwrap_or(all.len());
        if old != new {
            all.retain(|t| !is(t, old) && (new.is_empty() || !is(t, new)));
            if !new.is_empty() {
                all.insert(at.min(all.len()), json!({"word": new}));
            }
        }
        v["terms"] = all.into();
    })
}

/// The dictations of the last `days` days, oldest first.
pub fn takes(dir: &Path, now: u64, days: u64) -> Vec<Value> {
    let _held = hold();
    let all = recent(&fs::read_to_string(dir.join("history.jsonl")).unwrap_or_default(), now, days);
    all.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Deletes one dictation, found by its time and text.
pub fn forget(dir: &Path, at: u64, text: &str) -> io::Result<()> {
    let _held = hold();
    let file = dir.join("history.jsonl");
    let kept: String = fs::read_to_string(&file)?.lines().filter(|l| {
        !serde_json::from_str::<Value>(l).is_ok_and(|v| v["at"] == at && v["text"] == text)
    }).map(|l| format!("{l}\n")).collect();
    let part = dir.join("history.part");
    fs::write(&part, kept)?;
    fs::rename(part, file)
}

pub fn clear_history(dir: &Path) -> io::Result<()> {
    let _held = hold();
    match fs::remove_file(dir.join("history.jsonl")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Lines younger than `days` days. Lines that cannot be read are dropped.
fn recent(old: &str, now: u64, days: u64) -> String {
    let keep = |l: &&str| serde_json::from_str::<Value>(l).ok().and_then(|v| v["at"].as_u64()).is_some_and(|at| at + days * DAY > now);
    old.lines().filter(keep).map(|l| format!("{l}\n")).collect()
}

/// Removes old entries, and adds one: `heard` and `text`, and `app`, `exe`, `secs` and `ms` when known.
pub fn history(dir: &Path, now: u64, days: u64, entry: Option<Value>) -> io::Result<()> {
    let _held = hold();
    let file: PathBuf = dir.join("history.jsonl");
    let old = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut new = recent(&old, now, days);
    if let Some(mut v) = entry.filter(|_| days > 0) {
        v["at"] = now.into();
        new += &format!("{v}\n");
    }
    if new == old {
        return Ok(());
    }
    let part = dir.join("history.part");
    fs::write(&part, new)?;
    fs::rename(part, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_as_many_days_as_asked() {
        let now = 10 * 24 * 3600;
        let old = format!("{{\"at\":{}}}\nbroken\n{{\"at\":{}}}\n", now - 7 * DAY, now - 7 * DAY + 1);
        assert_eq!(recent(&old, now, 7), format!("{{\"at\":{}}}\n", now - 7 * DAY + 1));
        assert_eq!((recent(&old, now, 9).lines().count(), recent(&old, now, 0).as_str()), (2, ""));
    }

    #[test]
    fn writes_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("fernsay-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        history(&dir, 100, 7, Some(json!({"heard": "um hi", "text": "Hi.\n- \"a\"", "app": "Edge"}))).unwrap();
        history(&dir, 200, 7, Some(json!({"heard": "b", "text": "B"}))).unwrap();
        let t = fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert_eq!(t.lines().count(), 2);
        assert_eq!(serde_json::from_str::<Value>(t.lines().next().unwrap()).unwrap()["text"], "Hi.\n- \"a\"");
        fs::write(dir.join("config.json"), r#"{"gateway":"192.168.1.20:8770","token":"t","model":"m","terms":[{"word":"K2"},{"word":"A","heard":"b"},{}]}"#).unwrap();
        let s = settings(&dir).unwrap();
        assert_eq!((s.text("gateway"), s.terms.len(), s.terms[1].heard.as_deref()), ("192.168.1.20:8770", 2, Some("b")));
        assert_eq!((s.num("key"), s.text("source"), s.on("learn")), (0x14, "auto", true));
        for (old, new) in [("", " Zed "), ("k2", "K2 Plus"), ("", "zed"), ("Zed", ""), ("A", "A"), ("", "")] {
            set_term(&dir, old, new).unwrap();
        }
        save(&dir, "key", 0x77.into()).unwrap();
        save(&dir, "words", true.into()).unwrap();
        save(&dir, "hold", 5000.into()).unwrap();
        let s = settings(&dir).unwrap();
        assert_eq!((s.text("token"), s.num("key"), s.on("words"), s.on("sounds"), s.num("hold")), ("t", 0x77, true, false, 1000));
        reset(&dir, &["hold", "terms", "nothing"]).unwrap();
        assert_eq!((settings(&dir).unwrap().num("hold"), first(&dir).1), (250, None));
        assert_eq!(s.terms.iter().map(|t| (t.word.as_str(), t.heard.as_deref())).collect::<Vec<_>>(), [("K2 Plus", None), ("A", Some("b"))]);
        assert_eq!(takes(&dir, 300, 7).iter().map(|v| v["at"].as_u64().unwrap()).collect::<Vec<_>>(), [100, 200]);
        forget(&dir, 200, "not this").unwrap();
        forget(&dir, 100, "Hi.\n- \"a\"").unwrap();
        assert_eq!(takes(&dir, 300, 7), [json!({"at": 200, "heard": "b", "text": "B"})]);
        clear_history(&dir).unwrap();
        clear_history(&dir).unwrap();
        assert!(takes(&dir, 300, 7).is_empty());
        for broken in ["{\"key\":", "[]", ""] {
            fs::write(dir.join("config.json"), broken).unwrap();
            let (s, why) = first(&dir);
            assert!(s.num("key") == 0x14 && why.is_some() && first(&dir).1.is_none());
            assert_eq!(fs::read_to_string(dir.join("config.broken.json")).unwrap(), broken);
        }
        let s = settings(&dir).unwrap();
        assert_eq!((speech_model(&dir, &s), cleanup_model(&dir, &s)), (None, None));
        fs::create_dir_all(dir.join("speech")).unwrap();
        for f in ["speech/tokens.txt", "a.gguf", "backup.gguf"] {
            fs::write(dir.join(f), "").unwrap();
        }
        assert!(speech_model(&dir, &s).unwrap().ends_with("speech") && cleanup_model(&dir, &s).unwrap().ends_with("backup.gguf"));
        fs::write(dir.join("cleanup-muesli.gguf"), "").unwrap();
        assert!(cleanup_model(&dir, &s).unwrap().ends_with("cleanup-muesli.gguf"));
        fs::remove_dir_all(dir).unwrap();
    }
}
