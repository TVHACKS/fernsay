//! Tells whether a text field is selected, by asking Windows' accessibility service about the focused control.
use crate::learn::learn;
use std::{sync::mpsc::{channel, RecvTimeoutError, Sender}, time::{Duration, Instant}};
use windows::{
    core::Interface,
    Win32::{
        System::Com::*,
        UI::{Accessibility::*, WindowsAndMessaging::{GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO}},
    },
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Field {
    /// Text can go in here.
    Yes,
    /// Something else is selected, such as a button or a file.
    No,
    /// The app does not say.
    Unknown,
}

type Ask = Box<dyn FnOnce(Option<&IUIAutomation>) + Send>;

/// Asks on a thread of its own, because an app that hangs also hangs the question.
pub struct Eyes(Sender<Ask>);

impl Eyes {
    pub fn open() -> Eyes {
        let (send, asks) = channel::<Ask>();
        std::thread::spawn(move || unsafe {
            let service = connect();
            for answer in asks {
                answer(service.as_ref());
            }
        });
        Eyes(send)
    }

    pub fn ask(&self, answer: impl FnOnce(Field) + Send + 'static) {
        let _ = self.0.send(Box::new(|s| answer(s.map_or(Field::Unknown, |s| unsafe { look(s) }))));
    }

    /// The text in front of the cursor, at most `most` characters. None when the app does not tell, or takes too long.
    pub fn before(&self, most: usize) -> Option<String> {
        let (send, got) = channel();
        let _ = self.0.send(Box::new(move |s| {
            let _ = send.send(s.and_then(|s| unsafe { before(s, most) }));
        }));
        got.recv_timeout(Duration::from_millis(600)).ok()?
    }

    /// Waits for the answer, but not for long.
    pub fn look(&self) -> Field {
        let (send, got) = channel();
        self.ask(move |f| {
            let _ = send.send(f);
        });
        got.recv_timeout(Duration::from_millis(250)).unwrap_or(Field::Unknown)
    }
}

unsafe fn connect() -> Option<IUIAutomation> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let service: Option<IUIAutomation> = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok();
    if let Some(s) = service.as_ref().and_then(|s| s.cast::<IUIAutomation2>().ok()) {
        let _ = s.SetConnectionTimeout(400);
        let _ = s.SetTransactionTimeout(400);
    }
    service
}

/// Text that Fernsay wrote, and the words in the dictionary at that time.
pub type Wrote = (String, Vec<String>);

/// For a minute after each dictation, looks in the selected text field for a word you corrected, and tells which.
/// What it reads stays in memory until the next look.
// shortcut: a correction counts once the text stays the same for a second, so one that is sent off at once goes unnoticed
pub fn watch(tell: impl Fn(String) + Send + 'static) -> Sender<Wrote> {
    let (send, news) = channel::<Wrote>();
    std::thread::spawn(move || unsafe {
        let Some(service) = connect() else { return };
        let mut wrote: Vec<(Wrote, Instant)> = Vec::new();
        let (mut last, mut checked) = (String::new(), false);
        loop {
            let new = if wrote.is_empty() { news.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { news.recv_timeout(Duration::from_secs(1)) };
            match new {
                Ok(w) => {
                    wrote.push((w, Instant::now()));
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            wrote.retain(|w| w.1.elapsed() < Duration::from_secs(60));
            let now = if wrote.is_empty() { String::new() } else { read(&service).unwrap_or_default() };
            if now != last {
                (last, checked) = (now, false);
            } else if !std::mem::replace(&mut checked, true) {
                wrote.iter().filter_map(|((text, listed), _)| learn(text, &last, listed)).for_each(&tell);
            }
        }
    });
    send
}

/// The text of the selected field, or the part around the cursor when it is long. Never a password.
unsafe fn read(service: &IUIAutomation) -> Option<String> {
    const MOST: i32 = 20_000;
    let at = service.GetFocusedElement().ok()?;
    if at.CurrentIsPassword().ok()?.as_bool() {
        return None;
    }
    let value = at.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.CurrentValue()).ok();
    if let Some(t) = value.filter(|t| !t.is_empty() && t.len() < MOST as usize) {
        return Some(t.to_string());
    }
    let text = at.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
    let part = match text.GetSelection().and_then(|s| s.GetElement(0)) {
        Ok(cursor) => {
            let _ = cursor.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -2000);
            let _ = cursor.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 2000);
            cursor
        }
        Err(_) => text.DocumentRange().ok()?,
    };
    part.GetText(MOST).ok().map(|t| t.to_string())
}

/// The text between the cursor and the characters in front of it. Never from a password field.
unsafe fn before(service: &IUIAutomation, most: usize) -> Option<String> {
    let at = service.GetFocusedElement().ok()?;
    if at.CurrentIsPassword().ok()?.as_bool() {
        return None;
    }
    let text = at.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
    let cursor = text.GetSelection().and_then(|s| s.GetElement(0)).ok()?;
    cursor.MoveEndpointByRange(TextPatternRangeEndpoint_End, &cursor, TextPatternRangeEndpoint_Start).ok()?;
    cursor.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -(most as i32)).ok()?;
    // Windows ends lines with a carriage return, and an app can hand out more than it was asked for.
    let got = cursor.GetText(most as i32 * 2).ok()?.to_string().replace("\r\n", "\n").replace('\r', "\n");
    Some(got.chars().skip(got.chars().count().saturating_sub(most)).collect())
}

unsafe fn look(service: &IUIAutomation) -> Field {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let _ = GetGUIThreadInfo(GetWindowThreadProcessId(GetForegroundWindow(), None), &mut info);
    let caret = !info.hwndCaret.is_invalid();
    let Ok(at) = service.GetFocusedElement() else { return if caret { Field::Yes } else { Field::Unknown } };
    let locked = at.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.CurrentIsReadOnly()).ok().map(|b| b.as_bool());
    judge(at.CurrentControlType().unwrap_or_default(), locked, caret)
}

/// `locked` is whether its value is read-only, for a control that has a value.
#[allow(non_upper_case_globals)]
fn judge(kind: UIA_CONTROLTYPE_ID, locked: Option<bool>, caret: bool) -> Field {
    match (kind, locked) {
        (UIA_EditControlTypeId, None | Some(false)) => Field::Yes,
        (UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId | UIA_CheckBoxControlTypeId | UIA_RadioButtonControlTypeId | UIA_HyperlinkControlTypeId | UIA_ImageControlTypeId
            | UIA_ListControlTypeId | UIA_ListItemControlTypeId | UIA_TreeControlTypeId | UIA_TreeItemControlTypeId | UIA_TabControlTypeId | UIA_TabItemControlTypeId
            | UIA_MenuControlTypeId | UIA_MenuBarControlTypeId | UIA_MenuItemControlTypeId | UIA_ToolBarControlTypeId | UIA_SliderControlTypeId, _) => Field::No,
        (_, Some(false)) => Field::Yes,
        _ if caret => Field::Yes,
        // A web page or a document that cannot be changed.
        (UIA_DocumentControlTypeId | UIA_EditControlTypeId, Some(true)) => Field::No,
        _ => Field::Unknown,
    }
}

// Runs on Windows only: the rest of this file needs it.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_only_when_it_is_sure() {
        assert_eq!(judge(UIA_EditControlTypeId, None, false), Field::Yes);
        assert_eq!(judge(UIA_ListItemControlTypeId, None, false), Field::No);
        assert_eq!(judge(UIA_GroupControlTypeId, Some(false), false), Field::Yes); // an editable part of a web page
        assert_eq!(judge(UIA_DocumentControlTypeId, Some(true), false), Field::No); // a web page with nothing selected
        assert_eq!(judge(UIA_PaneControlTypeId, None, false), Field::Unknown);
        assert_eq!(judge(UIA_PaneControlTypeId, None, true), Field::Yes);
    }
}
