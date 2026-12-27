//! The Windows app: the talk key hook, the steps of a dictation, and putting text where the cursor is.
use crate::{ahead, audio::{self, Live, Recorder, RATE}, backup, cleanup, fetch, focus::{self, Eyes, Field}, keys::{Action, Keys}, knobs, letters, page, panel, pill::{self, Hit, Phase}, rules::{self, Near}, speech::Speech, store};
use serde_json::json;
use std::{cell::RefCell, collections::HashSet, path::{Path, PathBuf}, ptr::{null, null_mut}, sync::{atomic::Ordering, mpsc::{channel, Sender}, Arc, OnceLock}, thread::JoinHandle, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::GetUserDefaultUILanguage,
    Storage::FileSystem::*,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Threading::*},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const CF_UNICODETEXT: u32 = 13;
const DONE: u32 = WM_APP + 1; // lparam: Box<Outcome>
const OPEN: u32 = WM_APP + 4;
/// The settings file is different now.
pub const SETTINGS: u32 = WM_APP + 5; // lparam: Box<String>, the setting that was changed
/// Paste this text into the next field that is clicked.
pub const PASTE: u32 = WM_APP + 6; // lparam: Box<String>
const WORDS: u32 = WM_APP + 7; // lparam: Box<String>
const SEEN: u32 = WM_APP + 8; // wparam: whether a text field is selected
/// The next key pressed becomes the talk key.
pub const CATCH: u32 = WM_APP + 9;
const CAUGHT: u32 = WM_APP + 10; // wparam: the key
const LEARNED: u32 = WM_APP + 11; // lparam: Box<String>
const TICK: usize = 1;
const RESTORE: usize = 3;
const LOOK: usize = 4;

enum Outcome {
    /// The text, whether a field is selected, and what goes between it and the text in front of the cursor, when that is known.
    Text(String, Field, Option<&'static str>),
    Nothing,
    TakenBack,
    NoMicrophone,
    NoModel,
}

/// What is found out while you start to talk.
struct Found {
    /// Whether the server cleans up this dictation.
    server: bool,
    window: isize,
    near: Near,
    lead: Option<&'static str>,
}

/// Empty until it is known.
type Scout = Arc<OnceLock<Found>>;

enum Job {
    /// Load the speech model that the settings name.
    Ready,
    /// Work while the recording goes on.
    Follow(Arc<Live>, Scout),
    Write { rec: Recorder, scout: JoinHandle<()>, found: Scout, into: isize, since: Instant },
}

pub struct App {
    dir: PathBuf,
    talk: Keys,
    recorder: Option<Recorder>,
    jobs: Sender<Job>,
    set: Arc<store::Settings>,
    scout: Option<(JoinHandle<()>, Scout)>,
    eyes: Arc<Eyes>,
    /// The window that got the last text, until another key is pressed.
    last: HWND,
    /// The last chat message, when the rules left out its period.
    open: String,
    target: HWND,
    pill: HWND,
    /// Text on the card, or waiting for a click into a field.
    held: String,
    waiting: bool,
    /// Dictations the worker is still turning into text.
    writing: u32,
    saved_clipboard: Option<Vec<u16>>,
    /// Until when the next key becomes the talk key, and the key that was caught, while it is still down.
    catching: Option<Instant>,
    caught: Option<u32>,
    watch: Sender<focus::Wrote>,
    /// The word on offer for the dictionary, and all that were offered since the app started.
    offer: String,
    offered: HashSet<String>,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn fail(text: &str) -> ! {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Fernsay").as_ptr(), MB_ICONERROR) };
    std::process::exit(1)
}

pub fn fail_soft(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Fernsay").as_ptr(), MB_ICONWARNING) };
}

pub fn dir() -> PathBuf {
    if cfg!(feature = "fake") {
        return std::env::current_exe().unwrap_or_default().parent().map(Path::to_path_buf).unwrap_or_default();
    }
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Fernsay")
}

/// Sends text to the app's own window. The receiver frees it.
pub fn post(to: isize, msg: u32, text: Box<String>) {
    let p = Box::into_raw(text);
    unsafe {
        if PostMessageW(to as HWND, msg, 0, p as LPARAM) == 0 {
            drop(Box::from_raw(p));
        }
    }
}

/// `show` opens the window too. It is false when Windows starts the app.
pub fn run(show: bool) {
    let dir = dir();
    unsafe {
        let class = wide("FernsayPill");
        CreateMutexW(null(), 0, wide("Local\\FernsayRunning").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let running = FindWindowW(class.as_ptr(), null());
            if show && !running.is_null() {
                let mut id = 0;
                GetWindowThreadProcessId(running, &mut id);
                AllowSetForegroundWindow(id);
                PostMessageW(running, OPEN, 0, 0);
            }
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (set, problem) = store::first(&dir);
        let set = Arc::new(set);
        let _ = store::history(&dir, now(), set.num("days"), None);

        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW { lpfnWndProc: Some(window), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let pill = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class.as_ptr(), wide("Fernsay").as_ptr(), WS_POPUP, 0, 0, 10, 10, null_mut(), null_mut(), instance, null());
        pill::attach(pill as isize);
        pill::look(&set);

        let (jobs, inbox) = channel::<Job>();
        let back = pill as isize;
        let (folder, mine) = (dir.clone(), set.clone());
        std::thread::spawn(move || backup::warm(&folder, &mine));
        let eyes = Arc::new(Eyes::open());
        let mut worker = Worker { dir: dir.clone(), set: set.clone(), back, eyes: eyes.clone(), speech: None, loaded: Default::default(), parts: vec![], done: 0 };
        std::thread::spawn(move || {
            for job in inbox {
                worker.run(job);
            }
        });
        let _ = jobs.send(Job::Ready);
        let watch = focus::watch(move |word| post(back, LEARNED, Box::new(word)));
        let talk = Keys::new(set.num("hold"), set.num("double"));
        APP.with(|a| *a.borrow_mut() = Some(App { dir: dir.clone(), talk, recorder: None, jobs, set, scout: None, eyes, last: null_mut(), open: String::new(), target: null_mut(), pill, held: String::new(), waiting: false, writing: 0, saved_clipboard: None, catching: None, caught: None, watch, offer: String::new(), offered: HashSet::new() }));
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), instance, 0).is_null() {
            fail("Fernsay can't listen for its talk key.");
        }
        panel::add_icon(pill);
        fetch::resume(&dir, back);
        if let Some(why) = problem {
            pill::notice(why);
            page::open(dir, back, "settings");
        } else if show {
            page::open(dir, back, "home");
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The alphabets the speech model may write, by the setting, the language of Windows and the keyboard in use. A Russian keyboard
/// that is only installed does not count: people who have one also speak English.
pub fn letters(set: &store::Settings) -> u8 {
    let (keyboard, windows) = unsafe { (GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), null_mut())), GetUserDefaultUILanguage()) };
    letters::allowed(set.on("mixed"), letters::of_language(keyboard as usize as u16) | letters::of_language(windows))
}

/// Some sentences of a dictation: as heard, with the dictionary's words, and the cleanup that is running.
struct Part {
    raw: String,
    heard: String,
    clean: JoinHandle<String>,
}

/// Turns recordings into text, on a thread of its own.
struct Worker {
    dir: PathBuf,
    set: Arc<store::Settings>,
    back: isize,
    eyes: Arc<Eyes>,
    speech: Option<Speech>,
    /// The model, cores and letters that `speech` was opened with.
    loaded: (Option<String>, u64, u8),
    /// What is already done of the running dictation, and how many samples that was.
    parts: Vec<Part>,
    done: usize,
}

impl Worker {
    fn run(&mut self, job: Job) {
        // Read again each time, so a saved change counts from the next dictation.
        if let Ok(new) = store::settings(&self.dir) {
            self.set = Arc::new(new);
        }
        let want = (store::speech_model(&self.dir, &self.set), self.set.num("speech_cores"), letters(&self.set));
        if self.speech.is_none() || self.loaded != want {
            self.speech = None; // frees the old one first
            self.speech = want.0.as_ref().and_then(|m| Speech::open(m, want.1 as i32, want.2));
            self.loaded = want;
        }
        match job {
            Job::Ready => {}
            Job::Follow(live, scout) => self.follow(&live, &scout),
            Job::Write { rec, scout, found, into, since } => {
                let _ = scout.join();
                let out = self.write_down(rec, found.get(), into, since);
                unsafe { PostMessageW(self.back as HWND, DONE, 0, Box::into_raw(Box::new(out)) as LPARAM) };
            }
        }
    }

    fn hear(&mut self, audio: &[f32]) -> Option<String> {
        self.speech.as_mut()?.text(audio, RATE).filter(|t| !t.is_empty())
    }

    /// Starts the cleanup of what was heard. A correction is cleaned together with what it corrects.
    fn add(&mut self, mut raw: String, near: &Near, server: bool) {
        let mut heard = cleanup::prepare(&raw, &self.set, near);
        if ahead::corrects(&heard) {
            let every = heard.to_lowercase().starts_with("scratch all");
            while let Some(before) = self.parts.pop() {
                raw = format!("{} {raw}", before.raw);
                heard = format!("{} {heard}", before.heard);
                if !every {
                    break;
                }
            }
        }
        let (dir, set, near, text) = (self.dir.clone(), self.set.clone(), near.clone(), cleanup::take_back(&heard));
        let clean = std::thread::spawn(move || cleanup::tidy(&set, backup::ready(&dir, &set).as_ref(), &text, &near, server).0);
        self.parts.push(Part { raw, heard, clean });
    }

    /// Recording to finished text, which also goes into the history.
    fn write_down(&mut self, rec: Recorder, found: Option<&Found>, into: isize, since: Instant) -> Outcome {
        let Some(audio) = rec.finish() else { return Outcome::NoMicrophone };
        if self.speech.is_none() {
            return Outcome::NoModel;
        }
        let loudest = audio.iter().fold(0f32, |m, s| m.max(s.abs()));
        if audio.len() < RATE as usize / 5 || loudest < self.set.num("quiet") as f32 / 1000.0 {
            return Outcome::Nothing;
        }
        // What was in front of the cursor says nothing about another window.
        let same = found.filter(|f| f.window == into);
        let near = same.map(|f| f.near.clone()).unwrap_or_default();
        let rest = audio.get(self.done..).filter(|r| r.len() >= RATE as usize / 5);
        if let Some(raw) = rest.and_then(|r| self.hear(r)) {
            // Parts that are done were cleaned here, because the server did not answer.
            let server = found.is_some_and(|f| f.server) && self.parts.is_empty();
            self.add(raw, &near, server);
        }
        if self.parts.is_empty() {
            return Outcome::Nothing;
        }
        let (mut raw, mut text) = (String::new(), String::new());
        for p in self.parts.drain(..) {
            text = ahead::join(&text, &p.clean.join().unwrap_or(p.heard));
            raw = ahead::join(&raw, &p.raw);
        }
        if self.set.text("source") != "off" {
            text = rules::fit(&text, &near);
        }
        let (app, exe) = unsafe { program(into as HWND) };
        let secs = (audio.len() as f32 / RATE as f32 * 10.0).round() / 10.0;
        let ms = since.elapsed().as_millis() as u64;
        let _ = store::history(&self.dir, now(), self.set.num("days"), Some(json!({"heard": raw, "text": if text.is_empty() { &raw } else { &text }, "app": app, "exe": exe, "secs": secs, "ms": ms})));
        page::changed();
        if text.is_empty() {
            return Outcome::TakenBack; // the words stay in the history
        }
        Outcome::Text(text, self.eyes.look(), same.and_then(|f| f.lead))
    }

    /// While you talk: shows the words, and when this device does the cleanup, gets finished sentences out of the way.
    fn follow(&mut self, live: &Live, scout: &Scout) {
        self.parts.clear();
        self.done = 0;
        let words = self.set.on("words");
        let early = self.set.on("ahead") && matches!(self.set.text("source"), "auto" | "device");
        let (mut seen, mut tried) = (0, 0);
        while (words || early) && !live.stop.load(Ordering::Relaxed) {
            let (mut part, mut recent) = (None, None);
            {
                let all = live.audio.lock().unwrap();
                if all.len() >= seen + RATE as usize / 2 {
                    seen = all.len();
                    let cut = if early && scout.get().is_some_and(|f| !f.server) { ahead::pause(&all[self.done..]).map(|n| self.done + n) } else { None };
                    if let Some(cut) = cut.filter(|c| *c > tried) {
                        tried = cut;
                        part = Some(all[self.done..cut].to_vec());
                    } else if words {
                        recent = Some(all[seen.saturating_sub(RATE as usize * 8)..].to_vec());
                    }
                }
            }
            if let Some(raw) = part.and_then(|a| self.hear(&a)) {
                if ahead::whole(&raw) {
                    let near = scout.get().map(|f| f.near.clone()).unwrap_or_default();
                    self.add(raw, &near, false);
                    self.done = tried;
                }
            } else if let Some(t) = recent.and_then(|a| self.hear(&a)) {
                post(self.back, WORDS, Box::new(t));
            } else {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

/// The app of this window, the text in front of its cursor, and what goes between that and the next words. `open` is the last text
/// when it went out without its period.
unsafe fn nearby(eyes: &Eyes, window: HWND, open: &str) -> (Near, Option<&'static str>) {
    let (name, exe) = program(window);
    let mut title = [0u16; 512];
    let n = GetWindowTextW(window, title.as_mut_ptr(), 512).max(0) as usize;
    let title = String::from_utf16_lossy(&title[..n]).replace(['|', '\u{2013}', '\u{2014}'], " - ");
    let site = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "zen"].contains(&exe.to_lowercase().as_str());
    let parts: Vec<&str> = if site { title.split(" - ").collect() } else { vec![] };
    let (app, kind) = rules::known(&exe, &[]).or_else(|| rules::known(&name, &parts)).unwrap_or((name, String::new()));
    let Some(mut before) = eyes.before(rules::MOST) else { return (Near { app, kind, before: String::new() }, None) };
    let left = before.trim_end();
    let lead = if !open.is_empty() && left.ends_with(open) {
        before = format!("{left}. ");
        ". "
    } else if before.ends_with(|c: char| c.is_alphanumeric() || ".,;:!?)\u{201d}%".contains(c)) {
        " "
    } else {
        ""
    };
    (Near { app, kind, before }, Some(lead))
}

/// The name and file of the program a window belongs to.
unsafe fn program(of: HWND) -> (String, String) {
    let mut id = 0;
    GetWindowThreadProcessId(of, &mut id);
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    let (mut path, mut n) = ([0u16; 1024], 1023);
    let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut n);
    CloseHandle(process);
    if ok == 0 {
        return Default::default();
    }
    let exe = String::from_utf16_lossy(&path[..n as usize]);
    let stem = Path::new(&exe).file_stem().unwrap_or_default().to_string_lossy().to_string();
    let mut info = vec![0u8; GetFileVersionInfoSizeW(path.as_ptr(), null_mut()) as usize];
    let name = (|| {
        if GetFileVersionInfoW(path.as_ptr(), 0, info.len() as u32, info.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut p, mut n) = (null_mut(), 0);
        if VerQueryValueW(info.as_ptr().cast(), wide("\\VarFileInfo\\Translation").as_ptr(), &mut p, &mut n) == 0 || n < 4 {
            return None;
        }
        let [language, page] = (p as *const [u16; 2]).read_unaligned();
        let at = wide(&format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"));
        if VerQueryValueW(info.as_ptr().cast(), at.as_ptr(), &mut p, &mut n) == 0 || n < 2 {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, n as usize - 1)).trim().to_string())
    })();
    (name.filter(|n| !n.is_empty()).unwrap_or(stem), exe)
}

unsafe extern "system" fn key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        let down = w as u32 == WM_KEYDOWN || w as u32 == WM_SYSKEYDOWN;
        let shift = GetAsyncKeyState(VK_SHIFT as i32) < 0;
        if down && with(|a| a.catching.take()).is_some_and(|until| Instant::now() < until) {
            with(|a| a.caught = Some(k.vkCode));
            PostMessageW(with(|a| a.pill), CAUGHT, k.vkCode as usize, 0);
            return 1;
        }
        if with(|a| a.caught) == Some(k.vkCode) {
            if down {
                return 1; // the caught key repeats while it is held
            }
            with(|a| a.caught = None);
        }
        let talk = with(|a| a.set.num("key") as u32);
        if k.vkCode == talk && !(shift && down) {
            let act = with(|a| if down { a.talk.press(k.time as u64) } else { a.talk.release(k.time as u64) });
            apply(act);
            // A release after Shift + the talk key must still reach Windows, and is harmless otherwise.
            if down {
                return 1;
            }
        } else if down && k.vkCode == VK_ESCAPE as u32 {
            let act = with(|a| a.talk.cancel());
            if act == Action::Cancel {
                apply(act);
                return 1;
            }
        }
        if down && k.vkCode != talk && k.flags & LLKHF_INJECTED == 0 {
            with(|a| a.last = null_mut());
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

pub fn with<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|a| f(a.borrow_mut().as_mut().expect("app is running")))
}

unsafe fn apply(act: Action) {
    let (pill, tone) = with(|a| (a.pill, a.set.on("sounds").then(|| a.set.num("volume"))));
    match act {
        Action::None => {}
        Action::Start => {
            with(|a| {
                let rec = Recorder::start(a.set.text("mic"), a.set.num("longest"));
                let known = Scout::default();
                let _ = a.jobs.send(Job::Follow(rec.live.clone(), known.clone()));
                a.recorder = Some(rec);
                let (dir, set, eyes, open, window) = (a.dir.clone(), a.set.clone(), a.eyes.clone(), a.open.clone(), GetForegroundWindow() as isize);
                let found = known.clone();
                a.scout = Some((std::thread::spawn(move || {
                    let (near, lead) = if set.on("nearby") { nearby(&eyes, window as HWND, &open) } else { Default::default() };
                    let server = cleanup::scout(&set, backup::ready(&dir, &set).as_ref(), &near);
                    let _ = found.set(Found { server, window, near, lead });
                }), known));
                // Browsers only start to say what is selected once they have been asked.
                a.eyes.ask(|_| ());
                a.waiting = false;
            });
            SetTimer(pill, TICK, 50, None);
            pill::show(Phase::Listening { hands_free: false });
            if let Some(volume) = tone {
                audio::tone(true, volume);
            }
        }
        Action::HandsFree => pill::show(Phase::Listening { hands_free: true }),
        Action::Finish => {
            KillTimer(pill, TICK);
            pill::show(Phase::Writing);
            with(|a| {
                a.target = GetForegroundWindow();
                if let (Some(rec), Some((scout, found))) = (a.recorder.take(), a.scout.take()) {
                    rec.stop();
                    a.writing += 1;
                    let _ = a.jobs.send(Job::Write { rec, scout, found, into: a.target as isize, since: Instant::now() });
                }
            });
            if let Some(volume) = tone {
                audio::tone(false, volume);
            }
        }
        Action::Cancel => {
            KillTimer(pill, TICK);
            if let Some(r) = with(|a| a.recorder.take()) {
                r.stop();
            }
            pill::show(Phase::Cancelled);
        }
    }
}

/// Shows the words that could not be typed, with ways to use them.
// shortcut: when you are already dictating again there is no card, and the words are only on the Home page
unsafe fn card(text: String, why: &'static str) {
    if busy() {
        return;
    }
    with(|a| a.held = text.clone());
    pill::show(Phase::Card { text, why });
}

/// Waits for a click into a text field, and pastes `held` there.
unsafe fn wait_for_field() {
    let pill = with(|a| {
        a.waiting = true;
        a.pill
    });
    pill::show(Phase::Notice { text: "Click a text field to paste.".into(), check: false, button: Some(("Cancel", Hit::Enough)), seconds: 3600.0 });
    SetTimer(pill, LOOK, 150, None);
}

unsafe fn clicked(hit: Hit) {
    let pill = with(|a| a.pill);
    match hit {
        Hit::Stop => {
            let act = with(|a| a.talk.finish());
            apply(act);
        }
        Hit::Copy => {
            set_clipboard(pill, &clip(&with(|a| a.held.clone())));
            pill::say("Copied", true, None);
        }
        Hit::PasteLater => wait_for_field(),
        Hit::Dismiss => pill::show(Phase::Hidden),
        Hit::Enough => {
            with(|a| a.waiting = false);
            pill::show(Phase::Hidden);
        }
        Hit::Settings | Hit::Home => {
            pill::show(Phase::Hidden);
            page::open(with(|a| a.dir.clone()), pill as isize, if hit == Hit::Home { "home" } else { "settings" });
        }
        Hit::Add => {
            let done = with(|a| store::set_term(&a.dir, "", &a.offer));
            pill::say(if done.is_ok() { "Added" } else { "Fernsay couldn't save that." }, done.is_ok(), None);
            changed("");
            page::changed();
        }
    }
}

/// Takes over the settings file after a change to the setting `name`.
unsafe fn changed(name: &str) {
    let Some(set) = store::settings(&with(|a| a.dir.clone())).ok().map(Arc::new) else { return };
    pill::look(&set);
    let dir = with(|a| {
        (a.talk.tap, a.talk.double) = (set.num("hold"), set.num("double"));
        a.set = set.clone();
        let _ = a.jobs.send(Job::Ready);
        a.dir.clone()
    });
    if !busy() && matches!(name, "opacity" | "pill" | "size" | "place" | "notice") {
        pill::notice("This is how messages look.");
    }
    if matches!(name, "sounds" | "volume") && set.on("sounds") {
        audio::tone(true, set.num("volume"));
    }
    // Starts this device's model again when its own settings changed.
    std::thread::spawn(move || backup::ready(&dir, &set));
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        pill::FRAME => pill::frame(with(|a| a.recorder.as_ref().map(|r| r.live.level()))),
        WM_TIMER if w == TICK => {
            let full = with(|a| a.recorder.as_ref().is_some_and(|r| r.live.full.load(Ordering::Relaxed)));
            let act = with(|a| if full { a.talk.finish() } else { a.talk.tick(GetMessageTime() as u32 as u64) });
            apply(act);
        }
        WM_TIMER if w == RESTORE => {
            KillTimer(hwnd, RESTORE);
            if let Some(old) = with(|a| a.saved_clipboard.take()) {
                set_clipboard(hwnd, &old);
            }
        }
        WM_TIMER if w == LOOK => {
            if with(|a| a.waiting) {
                let to = hwnd as isize;
                with(|a| a.eyes.ask(move |f| {
                    PostMessageW(to as HWND, SEEN, (f == Field::Yes) as usize, 0);
                }));
            } else {
                KillTimer(hwnd, LOOK);
            }
        }
        SEEN => {
            // Only once the mouse button is up, so the click itself is over.
            if w == 1 && GetAsyncKeyState(VK_LBUTTON as i32) >= 0 && with(|a| std::mem::take(&mut a.waiting)) {
                KillTimer(hwnd, LOOK);
                let text = with(|a| {
                    a.target = GetForegroundWindow();
                    a.last = null_mut(); // the click moved the cursor
                    a.held.clone()
                });
                insert(text, Field::Yes, None);
            }
        }
        DONE => {
            with(|a| a.writing -= 1);
            match *Box::from_raw(l as *mut Outcome) {
                Outcome::Text(t, field, lead) => insert(t, field, lead),
                _ if busy() => {}
                Outcome::Nothing => pill::notice("Didn't hear anything."),
                Outcome::TakenBack => pill::notice("Taken back. Nothing to write."),
                Outcome::NoMicrophone => pill::say("Can't open the microphone.", false, Some(("Settings", Hit::Settings))),
                Outcome::NoModel => pill::say("The speech model is not here yet.", false, Some(("Open", Hit::Home))),
            }
        }
        WORDS => pill::words(*Box::from_raw(l as *mut String)),
        PASTE => {
            with(|a| a.held = *Box::from_raw(l as *mut String));
            wait_for_field();
        }
        SETTINGS => changed(&Box::from_raw(l as *mut String)),
        CATCH => with(|a| a.catching = Some(Instant::now() + Duration::from_secs(10))),
        CAUGHT => {
            if knobs::key_name(w as i64).is_some() {
                let _ = store::save(&with(|a| a.dir.clone()), "key", w.into());
                changed("key");
            } else if w != VK_ESCAPE as usize {
                pill::notice("That key is needed for typing. Try an F key.");
            }
            page::changed();
        }
        LEARNED => {
            let word = *Box::from_raw(l as *mut String);
            let known = |a: &App| a.set.terms.iter().any(|t| t.word.to_lowercase() == word.to_lowercase());
            if !busy() && with(|a| a.set.on("learn") && !a.waiting && !known(a) && a.offered.insert(word.to_lowercase())) {
                pill::say(&format!("Add \u{201c}{word}\u{201d} to the dictionary?"), false, Some(("Add", Hit::Add)));
                with(|a| a.offer = word);
            }
        }
        OPEN => page::open(with(|a| a.dir.clone()), hwnd as isize, "home"),
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            if let Some(hit) = pill::press((l & 0xFFFF) as i16 as i32, (l >> 16 & 0xFFFF) as i16 as i32, msg == WM_LBUTTONDOWN) {
                clicked(hit);
            }
        }
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        panel::TRAY if l as u32 == WM_LBUTTONUP => page::open(with(|a| a.dir.clone()), hwnd as isize, "home"),
        panel::TRAY if l as u32 == WM_RBUTTONUP => panel::menu(hwnd),
        // Windows sends this when the taskbar starts again, and the icon has to be added again.
        m if m == taskbar_created() => panel::add_icon(hwnd),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

/// The pill is showing a newer dictation.
fn busy() -> bool {
    with(|a| a.recorder.is_some() || a.writing > 0)
}

fn taskbar_created() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) })
}

unsafe fn insert(text: String, field: Field, lead: Option<&str>) {
    let (target, pill) = with(|a| (a.target, a.pill));
    if target.is_null() || GetForegroundWindow() != target {
        return card(text, "The window changed while Fernsay was writing.");
    }
    if field == Field::No {
        return card(text, "No text field was selected.");
    }
    // Two dictations in a row into one window need a space between them.
    // shortcut: a mouse click that moves the cursor in between goes unnoticed and leaves one extra space
    let (again, space) = with(|a| (std::mem::replace(&mut a.last, target) == target, a.set.on("space")));
    let typed = format!("{}{text}", if space { lead.unwrap_or(if again { " " } else { "" }) } else { "" });
    let sent = if typed.contains('\n') {
        // Typed line breaks would press Enter, which sends the message in many chat apps.
        let old = get_clipboard(pill);
        set_clipboard(pill, &clip(&typed)) && {
            let ok = send(&[(VK_CONTROL, 0, 0), (VK_V, 0, 0), (VK_V, 0, KEYEVENTF_KEYUP), (VK_CONTROL, 0, KEYEVENTF_KEYUP)]);
            if ok {
                with(|a| a.saved_clipboard = old);
                SetTimer(pill, RESTORE, 600, None);
            }
            ok
        }
    } else {
        let keys: Vec<_> = typed.encode_utf16().flat_map(|c| [(0, c, KEYEVENTF_UNICODE), (0, c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]).collect();
        send(&keys)
    };
    if sent {
        with(|a| {
            a.open = if text.ends_with(char::is_alphanumeric) { text.clone() } else { String::new() };
            if a.set.on("learn") {
                let _ = a.watch.send((text.clone(), a.set.terms.iter().map(|t| t.word.clone()).collect()));
            }
        });
    }
    if !sent {
        card(text, "Windows doesn't let Fernsay type in this window.");
    } else if !busy() {
        pill::show(Phase::Done);
    }
}

/// Each key is (virtual key, character, flags). False when Windows blocked it, for example in an admin window.
unsafe fn send(keys: &[(u16, u16, u32)]) -> bool {
    let input: Vec<INPUT> = keys.iter().map(|&(vk, scan, flags)| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }).collect();
    SendInput(input.len() as u32, input.as_ptr(), std::mem::size_of::<INPUT>() as i32) == input.len() as u32
}

/// Text the way the clipboard wants it.
pub fn clip(text: &str) -> Vec<u16> {
    wide(&text.replace("\r\n", "\n").replace('\n', "\r\n"))
}

unsafe fn open_clipboard(owner: HWND) -> bool {
    (0..10).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        OpenClipboard(owner) != 0
    })
}

unsafe fn get_clipboard(owner: HWND) -> Option<Vec<u16>> {
    if !open_clipboard(owner) {
        return None;
    }
    let mut out = None;
    let h = GetClipboardData(CF_UNICODETEXT);
    if !h.is_null() {
        let p = GlobalLock(h) as *const u16;
        if !p.is_null() {
            let max = GlobalSize(h) / 2;
            let v = std::slice::from_raw_parts(p, max);
            out = Some(v.iter().copied().take_while(|&c| c != 0).chain([0]).collect());
            GlobalUnlock(h);
        }
    }
    CloseClipboard();
    out
}

pub unsafe fn set_clipboard(owner: HWND, text: &[u16]) -> bool {
    if !open_clipboard(owner) {
        return false;
    }
    EmptyClipboard();
    let h = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
    let p = GlobalLock(h) as *mut u16;
    let mut ok = false;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
        GlobalUnlock(h);
        ok = !SetClipboardData(CF_UNICODETEXT, h).is_null();
    }
    CloseClipboard();
    ok
}
