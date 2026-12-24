//! The Fernsay window: Home, Dictionary and Settings, drawn by WebView2 from window.html. It has its own thread, so the
//! talk key never waits for it, and nothing of it stays loaded once it is closed.
use crate::{app::{self, fail_soft, wide}, audio, backup, cleanup, fetch, knobs, panel, store};
use serde_json::{json, Map, Value};
use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, sync::atomic::{AtomicIsize, AtomicU8, Ordering}};
use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::*, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, WebMessageReceivedEventHandler};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
};

const CHANGED: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const TESTED: u32 = WM_APP + 3; // lparam: Box<String>, JSON for the page
const PROGRESS: u32 = WM_APP + 4;
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// 1 for light and 2 for dark, whatever Windows uses.
static THEME: AtomicU8 = AtomicU8::new(0);

struct Page {
    dir: PathBuf,
    /// The pill's window, which takes messages for the rest of the app.
    app: isize,
    first: &'static str,
    control: Option<ICoreWebView2Controller>,
    view: Option<ICoreWebView2>,
    icons: HashMap<String, Vec<u8>>,
}

thread_local!(static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) });

fn window() -> Option<HWND> {
    Some(HWND(WINDOW.load(Ordering::Acquire) as _)).filter(|w| !w.is_invalid())
}

/// Opens the window, or brings it to the front, at the page named in window.html.
pub fn open(dir: PathBuf, app: isize, first: &'static str) {
    if let Some(w) = window() {
        unsafe {
            let _ = ShowWindow(w, if IsIconic(w).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(w);
            let _ = PostMessageW(Some(w), SHOW, WPARAM((first == "settings") as usize), LPARAM(0));
        }
        return;
    }
    static OPENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if OPENING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = unsafe { run(dir, app, first) } {
            fail_soft(&format!("Fernsay can't open its window. It needs Microsoft Edge WebView2, which comes with Windows 11.\n{}", e.message()));
        }
        WINDOW.store(0, Ordering::Release);
        OPENING.store(false, Ordering::Release);
    });
}

/// Tells the open window that the history, dictionary or settings are different now.
pub fn changed() {
    tell(CHANGED);
}

/// Tells it that a download got further.
pub fn progress() {
    tell(PROGRESS);
}

fn tell(what: u32) {
    if let Some(w) = window() {
        let _ = unsafe { PostMessageW(Some(w), what, WPARAM(0), LPARAM(0)) };
    }
}

fn dark() -> bool {
    match THEME.load(Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    panel::number("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme") == Some(0)
}

/// The title bar gets the colour of the page's left side.
unsafe fn dress(w: HWND) {
    let on = BOOL(dark() as i32);
    let side = COLORREF(if dark() { 0x1A1A1A } else { 0xF7F7F7 });
    let _ = DwmSetWindowAttribute(w, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
    let _ = DwmSetWindowAttribute(w, DWMWA_CAPTION_COLOR, &side as *const _ as _, 4);
}

fn theme(set: &store::Settings) -> bool {
    let to = ["light", "dark"].iter().position(|t| *t == set.text("theme")).map_or(0, |i| i as u8 + 1);
    THEME.swap(to, Ordering::Relaxed) != to
}

unsafe fn run(dir: PathBuf, app: isize, first: &'static str) -> Result<()> {
    let _ = store::settings(&dir).map(|s| theme(&s));
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = w!("FernsayWindow");
    let icon = HICON(panel::icon(false) as _);
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(messages), hInstance: instance, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon, lpszClassName: class, ..Default::default() });
    let px = GetDpiForSystem() as i32;
    PAGE.set(Some(Page { dir: dir.clone(), app, first, control: None, view: None, icons: HashMap::new() }));
    let w = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Fernsay"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 960 * px / 96, 680 * px / 96, None, None, Some(instance), None)?;
    WINDOW.store(w.0 as isize, Ordering::Release);
    dress(w);
    let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, control| {
        let made = result.and_then(|()| control.ok_or(Error::from(E_FAIL))).and_then(|c| fill(w, c));
        if let Err(e) = made {
            fail_soft(&format!("Fernsay can't draw its window.\n{}", e.message()));
            let _ = DestroyWindow(w);
        }
        Ok(())
    }));
    let made = CreateCoreWebView2EnvironmentWithOptions(None, &HSTRING::from(dir.join("window").as_path()), None, &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, there| {
        result?;
        there.ok_or(Error::from(E_FAIL))?.CreateCoreWebView2Controller(w, &ready)
    })));
    if let Err(e) = made {
        let _ = DestroyWindow(w);
        return Err(e);
    }
    let _ = ShowWindow(w, SW_SHOW);
    let _ = SetForegroundWindow(w);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    PAGE.set(None);
    let _ = UnregisterClassW(class, Some(instance));
    let _ = DestroyIcon(icon);
    CoUninitialize();
    Ok(())
}

unsafe fn fill(w: HWND, control: ICoreWebView2Controller) -> Result<()> {
    let view = control.CoreWebView2()?;
    let set = view.Settings()?;
    set.SetAreDefaultContextMenusEnabled(false)?;
    set.SetAreDevToolsEnabled(false)?;
    set.SetIsStatusBarEnabled(false)?;
    if let Ok(set) = set.cast::<ICoreWebView2Settings3>() {
        set.SetAreBrowserAcceleratorKeysEnabled(false)?; // no reload, print or find bar
    }
    if let Ok(c) = control.cast::<ICoreWebView2Controller2>() {
        let g = if dark() { 0x1E } else { 0xFF };
        c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: g, G: g, B: g })?;
    }
    let mut token = 0;
    view.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        let mut text = PWSTR::null();
        if args.is_some_and(|a| a.TryGetWebMessageAsString(&mut text).is_ok()) {
            if let Ok(v) = serde_json::from_str::<Value>(&take_pwstr(text)) {
                act(w, &v);
            }
        }
        Ok(())
    })), &mut token)?;
    let mut r = RECT::default();
    GetClientRect(w, &mut r)?;
    control.SetBounds(r)?;
    control.SetIsVisible(true)?;
    PAGE.with_borrow_mut(|p| {
        if let Some(p) = p {
            (p.control, p.view) = (Some(control.clone()), Some(view.clone()));
        }
    });
    view.NavigateToString(&HSTRING::from(include_str!("../../shared/window.html")))?;
    control.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
}

unsafe extern "system" fn messages(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let control = || PAGE.with_borrow(|p| p.as_ref().and_then(|p| p.control.clone()));
    match msg {
        WM_SIZE => {
            if let Some(c) = control() {
                let mut r = RECT::default();
                let _ = GetClientRect(w, &mut r);
                let _ = c.SetBounds(r);
            }
        }
        WM_MOVE => {
            let _ = control().map(|c| c.NotifyParentWindowPositionChanged());
        }
        WM_SETFOCUS => {
            let _ = control().map(|c| c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC));
            progress(); // the user may come back from allowing the microphone
        }
        WM_GETMINMAXINFO => {
            let px = GetDpiForWindow(w).max(96) as i32;
            (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 520 * px / 96, y: 400 * px / 96 };
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(w, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_SETTINGCHANGE => dress(w),
        WM_ERASEBKGND => {
            let mut r = RECT::default();
            let _ = GetClientRect(w, &mut r);
            let back = CreateSolidBrush(COLORREF(if dark() { 0x1E1E1E } else { 0xFFFFFF }));
            FillRect(HDC(wp.0 as _), &r, back);
            let _ = DeleteObject(back.into());
            return LRESULT(1);
        }
        CHANGED => send(None, true),
        SHOW => {
            let _ = KillTimer(Some(w), 1);
            send(Some(if wp.0 == 1 { "settings" } else { "home" }), true)
        }
        TESTED => say(&serde_json::from_str(&Box::from_raw(lp.0 as *mut String)).unwrap_or_default()),
        PROGRESS => {
            let dir = PAGE.with_borrow(|p| p.as_ref().map(|p| p.dir.clone()));
            if let Some((dir, set)) = dir.and_then(|d| store::settings(&d).ok().map(|s| (d, s))) {
                say(&json!({"need": fetch::need(&dir, &set)}));
            }
        }
        // The page first saves the field the cursor is still in. The timer closes the window even if the page hangs.
        WM_CLOSE => {
            let view = PAGE.with_borrow(|p| p.as_ref().and_then(|p| p.view.clone()));
            if view.is_none_or(|v| v.ExecuteScript(w!("document.activeElement.blur()"), None).is_err()) || SetTimer(Some(w), 1, 300, None) == 0 {
                let _ = DestroyWindow(w);
            } else {
                let _ = ShowWindow(w, SW_HIDE);
            }
        }
        WM_TIMER => {
            let _ = DestroyWindow(w);
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::Release);
            if let Some(c) = control() {
                let _ = c.Close();
            }
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(w, msg, wp, lp),
    }
    LRESULT(0)
}

/// Does what the page asks. Anything it does not know is ignored.
unsafe fn act(w: HWND, v: &Value) {
    let Some((dir, app, first)) = PAGE.with_borrow(|p| p.as_ref().map(|p| (p.dir.clone(), p.app, p.first))) else { return };
    let text = |k: &str| v[k].as_str().unwrap_or("");
    let done = match text("do") {
        "load" => return send(Some(first), true),
        "copy" => {
            app::set_clipboard(w.0 as _, &app::clip(text("text")));
            return;
        }
        "paste" => {
            app::post(app, app::PASTE, Box::new(text("text").to_string()));
            return;
        }
        "credit" => {
            ShellExecuteW(None, w!("open"), w!("https://github.com/btahir/saylark"), None, None, SW_SHOWNORMAL);
            return;
        }
        "source" => {
            ShellExecuteW(None, w!("open"), w!("https://github.com/TVHACKS/fernsay"), None, None, SW_SHOWNORMAL);
            return;
        }
        "report" => {
            ShellExecuteW(None, w!("open"), w!("https://github.com/TVHACKS/fernsay/issues"), None, None, SW_SHOWNORMAL);
            return;
        }
        "fix" => {
            match text("what") {
                "mic" => panel::ask_to_listen(),
                "speech" => fetch::start(dir, app, "speech"),
                "cleanup" => fetch::start(dir, app, "cleanup"),
                "runtime" => {
                    let from = if cfg!(target_arch = "aarch64") { w!("https://aka.ms/vs/17/release/vc_redist.arm64.exe") } else { w!("https://aka.ms/vs/17/release/vc_redist.x64.exe") };
                    ShellExecuteW(None, w!("open"), from, None, None, SW_SHOWNORMAL);
                }
                _ => {}
            }
            return progress();
        }
        "forget" => store::forget(&dir, v["at"].as_u64().unwrap_or(0), text("text")),
        "clear" => store::clear_history(&dir),
        "term" => store::set_term(&dir, text("old"), text("new")),
        "catch" => {
            let _ = PostMessageW(Some(HWND(app as _)), app::CATCH, WPARAM(0), LPARAM(0));
            return;
        }
        "test" => {
            let (what, window) = (text("what").to_string(), w.0 as isize);
            std::thread::spawn(move || {
                let said = match store::settings(&dir) {
                    Err(e) => json!({"tested": e}),
                    Ok(set) if what == "device" => json!({"tested": backup::test(&dir, &set)}),
                    Ok(mut set) => {
                        let models = cleanup::models(&set);
                        let mut out = json!({});
                        if let Ok(all) = &models {
                            out["models"] = json!(all);
                        }
                        if what == "server" {
                            // With one model there is nothing to choose.
                            if let Some([only]) = models.as_deref().ok().filter(|m| m.iter().all(|m| m != set.text("server_model"))) {
                                if store::save(&dir, "server_model", only.clone().into()).is_ok() {
                                    app::post(app, app::SETTINGS, Box::new("server_model".into()));
                                    changed();
                                    set = store::settings(&dir).unwrap_or(set);
                                }
                            }
                            out["tested"] = cleanup::test(&set, &models).into();
                        }
                        out
                    }
                };
                app::post(window, TESTED, Box::new(said.to_string()));
            });
            return;
        }
        "set" if text("name") == "startup" => {
            panel::set_startup(v["value"] == true);
            Ok(())
        }
        "set" => match knobs::valid(text("name"), &v["value"]) {
            Some(value) => store::save(&dir, text("name"), value),
            None => return,
        },
        "reset" => {
            let names: Vec<&str> = v["names"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            store::reset(&dir, &names)
        }
        _ => return,
    };
    if let Err(e) = done {
        fail_soft(&format!("Fernsay couldn't save that.\n{e}"));
    }
    app::post(app, app::SETTINGS, Box::new(text("name").to_string()));
    // The history and its icons are much more than the settings, and a slider sends many changes.
    send(None, text("do") != "set" || text("name") == "days");
}

unsafe fn say(v: &Value) {
    if let Some(view) = PAGE.with_borrow(|p| p.as_ref().and_then(|p| p.view.clone())) {
        let _ = view.PostWebMessageAsJson(&HSTRING::from(v.to_string()));
    }
}

/// What can be chosen where the list in settings.json cannot know it: a value and its name.
fn choices(dir: &Path, set: &store::Settings) -> Value {
    let models = |mut all: Vec<String>, id: &str, there: bool| {
        // The chosen one can be in another folder, or be written with other slashes.
        let mine = Path::new(set.text(id));
        if !set.text(id).is_empty() && there {
            all.retain(|p| Path::new(p) != mine);
            all.push(set.text(id).into());
        }
        all.iter().map(|p| json!([p, Path::new(p).file_name().unwrap_or_default().to_string_lossy()])).collect::<Vec<_>>()
    };
    json!({
        "mic": audio::microphones().iter().map(|m| [m, m]).collect::<Vec<_>>(),
        "model": models(store::speech_models(dir), "model", Path::new(set.text("model")).join("tokens.txt").exists()),
        "backup": models(store::cleanup_models(dir), "backup", Path::new(set.text("backup")).is_file()),
    })
}

/// Sends the page what it shows, and turns it to `page` when given. Without `all` it is only the settings.
unsafe fn send(page: Option<&str>, all: bool) {
    let Some(dir) = PAGE.with_borrow(|p| p.as_ref().map(|p| p.dir.clone())) else { return };
    let set = match store::settings(&dir) {
        Ok(s) => s,
        Err(e) => return fail_soft(&format!("Fernsay can't read its settings.\n{e}")),
    };
    if theme(&set) {
        window().into_iter().for_each(|w| dress(w));
    }
    let mut now = Map::from_iter(set.all().clone());
    now.insert("startup".into(), panel::starts_with_windows().into());
    let mut out = json!({"set": now, "choices": choices(&dir, &set), "keyName": knobs::key_name(set.num("key") as i64), "npu": backup::has_npu(), "need": fetch::need(&dir, &set)});
    if all {
        let history = store::takes(&dir, app::now(), set.num("days"));
        let icons: Map<String, Value> = PAGE.with_borrow_mut(|p| {
            let Some(p) = p else { return Map::new() };
            for exe in history.iter().filter_map(|t| t["exe"].as_str()) {
                if !p.icons.contains_key(exe) {
                    p.icons.insert(exe.to_string(), icon_of(exe).unwrap_or_default());
                }
            }
            p.icons.iter().filter(|i| !i.1.is_empty()).map(|(k, v)| (k.clone(), json!(v))).collect()
        });
        let prompt: Value = serde_json::from_str(include_str!("../../server/prompt.json")).unwrap_or_default();
        out["page"] = page.into();
        out["history"] = history.into();
        out["icons"] = icons.into();
        out["terms"] = set.terms.iter().map(|t| t.word.as_str()).collect::<Vec<_>>().into();
        out["groups"] = serde_json::from_str(knobs::LIST).unwrap_or_default();
        out["system"] = prompt["system"].clone();
        out["licenses"] = include_str!("../../THIRD_PARTY.md").into();
        out["privacy"] = include_str!("../../PRIVACY.md").into();
        out["version"] = env!("CARGO_PKG_VERSION").trim_end_matches(".0").into();
    }
    say(&out);
}

/// A program's icon as 32 by 32 RGBA pixels.
unsafe fn icon_of(exe: &str) -> Option<Vec<u8>> {
    let mut info = SHFILEINFOW::default();
    let path = wide(exe);
    if SHGetFileInfoW(PCWSTR(path.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON) == 0 {
        return None;
    }
    let dc = CreateCompatibleDC(None);
    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: 32, biHeight: -32, biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0);
    let mut out = None;
    if let Ok(b) = &bitmap {
        let old = SelectObject(dc, (*b).into());
        if DrawIconEx(dc, 0, 0, info.hIcon, 32, 32, 0, None, DI_NORMAL).is_ok() {
            let px = std::slice::from_raw_parts(bits as *const [u8; 4], 32 * 32);
            // Blended pixels hold colour times alpha; the page wants plain colour.
            let plain = |c: u8, a: u8| if a == 0 { 0 } else { (c as u32 * 255 / a as u32).min(255) as u8 };
            out = Some(px.iter().flat_map(|&[b, g, r, a]| [plain(r, a), plain(g, a), plain(b, a), a]).collect());
        }
        SelectObject(dc, old);
        let _ = DeleteObject((*b).into());
    }
    let _ = DeleteDC(dc);
    let _ = DestroyIcon(info.hIcon);
    out
}
