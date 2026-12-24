//! The tray icon, its menu and the start-with-Windows switch.
use crate::{app::{fail_soft, wide}, page};
use std::{mem::{size_of, zeroed}, ptr::{null, null_mut}};
use windows::{ApplicationModel::{Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState}, Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus}};
use windows_sys::Win32::{
    Foundation::*,
    Storage::Packaging::Appx::GetCurrentPackageFullName,
    System::{LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const TRAY: u32 = WM_APP + 2;
const OPEN: usize = 1;
const SETTINGS: usize = 2;
const QUIT: usize = 3;
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub unsafe fn add_icon(pill: HWND) {
    let mut d: NOTIFYICONDATAW = zeroed();
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = pill;
    d.uID = 1;
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = TRAY;
    d.hIcon = icon(true);
    for (to, c) in d.szTip.iter_mut().zip(wide("Fernsay")) {
        *to = c;
    }
    Shell_NotifyIconW(NIM_ADD, &d);
    DestroyIcon(d.hIcon);
}

unsafe fn remove_icon(pill: HWND) {
    let mut d: NOTIFYICONDATAW = zeroed();
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = pill;
    d.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &d);
}

/// The program's own icon at the size asked for.
pub unsafe fn icon(small: bool) -> HICON {
    let n = GetSystemMetrics(if small { SM_CXSMICON } else { SM_CXICON });
    LoadImageW(GetModuleHandleW(null()), 1 as *const u16, IMAGE_ICON, n, n, LR_DEFAULTCOLOR)
}

/// The menu of the tray icon. Clicking the icon itself opens the window.
pub unsafe fn menu(pill: HWND) {
    let m = CreatePopupMenu();
    AppendMenuW(m, 0, OPEN, wide("Open Fernsay").as_ptr());
    AppendMenuW(m, 0, SETTINGS, wide("Settings").as_ptr());
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(m, 0, QUIT, wide("Quit Fernsay").as_ptr());
    SetMenuDefaultItem(m, OPEN as u32, 0);
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    SetForegroundWindow(pill);
    let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, pill, null()) as usize;
    DestroyMenu(m);
    match pick {
        OPEN => page::open(crate::app::dir(), pill as isize, "home"),
        SETTINGS => page::open(crate::app::dir(), pill as isize, "settings"),
        QUIT => {
            remove_icon(pill);
            PostQuitMessage(0);
        }
        _ => {}
    }
}

/// A number from the user's part of the registry.
pub fn number(path: &str, name: &str) -> Option<u32> {
    let (mut n, mut size) = (0u32, 4);
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(path).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut n as *mut u32 as _, &mut size) };
    (ok == ERROR_SUCCESS).then_some(n)
}

/// Whether this is the Microsoft Store's version. Windows hides a package's registry from the rest of the system, so it has its own
/// way to start with Windows: the task "Fernsay" in the package's manifest.
pub fn packaged() -> bool {
    unsafe { GetCurrentPackageFullName(&mut 0, null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
}

/// Asks or changes the package's startup task. On a thread of its own, because the answer must not wait for this window's messages.
fn task(on: Option<bool>) -> Option<bool> {
    std::thread::spawn(move || {
        let task = StartupTask::GetAsync(windows::core::h!("Fernsay"))?.get()?;
        let state = match on {
            Some(true) => task.RequestEnableAsync()?.get()?,
            Some(false) => {
                task.Disable()?;
                task.State()?
            }
            None => task.State()?,
        };
        windows::core::Result::Ok(state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy)
    }).join().ok()?.ok()
}

/// Whether the microphone may be used. Windows asks about it per app only for the Store's version.
pub fn may_listen() -> bool {
    !packaged() || microphone(false)
}

fn microphone(ask: bool) -> bool {
    let state = AppCapability::Create(windows::core::h!("microphone")).and_then(|c| if ask { c.RequestAccessAsync()?.get() } else { c.CheckAccess() });
    state.is_ok_and(|s| s == AppCapabilityAccessStatus::Allowed)
}

/// Lets Windows ask for the microphone before the first dictation, which would be lost while the question is open.
/// Windows asks only once. After a "No" its settings open instead.
pub fn ask_to_listen() {
    std::thread::spawn(|| {
        if !microphone(true) {
            unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("ms-settings:privacy-microphone").as_ptr(), null(), null(), SW_SHOWNORMAL) };
        }
        page::progress();
    });
}

/// Whether Windows started the package by itself.
pub fn started_by_windows() -> bool {
    packaged() && AppInstance::GetActivatedEventArgs().and_then(|a| a.Kind()).is_ok_and(|k| k == ActivationKind::StartupTask)
}

pub unsafe fn starts_with_windows() -> bool {
    if packaged() {
        return task(None).unwrap_or(false);
    }
    RegGetValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide("Fernsay").as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == ERROR_SUCCESS
}

pub unsafe fn set_startup(on: bool) {
    if packaged() {
        if task(Some(on)) != Some(on) {
            fail_soft("Windows keeps this switched off. Turn on Fernsay in Windows' settings under Apps > Startup.");
        }
        return;
    }
    let done = if on {
        let exe = std::env::current_exe().unwrap_or_default();
        let line = wide(&format!("\"{}\" --quiet", exe.display()));
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide("Fernsay").as_ptr(), REG_SZ, line.as_ptr() as _, line.len() as u32 * 2)
    } else {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide("Fernsay").as_ptr())
    };
    if done != ERROR_SUCCESS {
        fail_soft("Fernsay couldn't change the startup setting.");
    }
}
