//! The status pill: a small capsule at the edge of the screen that shows your voice, and opens into a card when
//! the words have nowhere to go. The look, sizes and springs are those of btahir/saylark (MIT, see THIRD_PARTY.md).
use crate::{knobs::rgb, motion::{ease, follow, Past, Spring}, store::Settings};
use std::{cell::RefCell, sync::{atomic::{AtomicBool, Ordering}, Condvar, Mutex}, time::Instant};
use windows_numerics::{Matrix3x2, Vector2};
use windows::{
    core::*,

    Win32::{
        Foundation::*,
        Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dwm::DwmFlush, Dxgi::Common::*, Gdi::*},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

pub const FRAME: u32 = WM_APP + 3;
const CANVAS: (f32, f32) = (420.0, 200.0);
const BOTTOM: f32 = 18.0;
const HEIGHT: f32 = 32.0;
const PAD: f32 = 14.0;
const GAP: f32 = 10.0;
const INSET: f32 = 4.0;
const ROUND: f32 = HEIGHT - 2.0 * INSET;
const VOICE: f32 = 18.0;
const WORDS: f32 = 196.0;
const CARD: f32 = 360.0;
const CARD_PAD: f32 = 16.0;
const BUTTON: f32 = 28.0;
const BODY: f32 = 13.0;
const SMALL: f32 = 12.0;

// How strong things are drawn on the pill's own color, in white or black, whichever can be read there.
const MAIN: f32 = 0.94;
const SECOND: f32 = 0.56;
const QUIET: f32 = 0.30;
const FILL: f32 = 0.12;
const PRESSED: f32 = 0.34;

// Springs, as (seconds per swing, damping).
const MORPH: (f64, f64) = (0.34, 0.84);
const CONTENT: (f64, f64) = (0.2, 1.0);

#[derive(Clone, PartialEq)]
pub enum Phase {
    Hidden,
    Listening { hands_free: bool },
    Writing,
    /// The text went in.
    Done,
    Cancelled,
    /// The words, when they could not be typed, and why.
    Card { text: String, why: &'static str },
    Notice { text: String, check: bool, button: Option<(&'static str, Hit)>, seconds: f64 },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Stop,
    Copy,
    PasteLater,
    Dismiss,
    /// Stop waiting for a click into a text field.
    Enough,
    Settings,
    Home,
    /// Put the suggested word in the dictionary.
    Add,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Voice {
    Seeds,
    Trace,
    Wave,
}

struct Pill {
    window: HWND,
    paint: Option<Painter>,
    phase: Phase,
    since: Instant,
    /// When listening began, for the hands-free timer.
    began: Instant,
    /// The last time the microphone gave any sound at all, and the last time the pointer was on the card.
    heard: Instant,
    touched: Instant,
    last: Instant,
    voice: Voice,
    accent: [f32; 4],
    back: [f32; 4],
    /// White or black, for what is drawn on `back`.
    ink: f32,
    opacity: f64,
    zoom: f32,
    corner: String,
    /// Seconds that a card and a short message stay.
    card: f64,
    brief: f64,
    show_words: bool,
    words: String,
    level: f64,
    past: Past,
    there: Spring,
    size: Spring,
    width: Spring,
    height: Spring,
    shake: Spring,
    tint: Spring,
    voice_width: Spring,
    a_voice: Spring,
    a_time: Spring,
    a_silent: Spring,
    a_words: Spring,
    a_notice: Spring,
    a_card: Spring,
    /// What a click means, in canvas units.
    hits: Vec<(Rect, Hit)>,
    pressed: Option<Hit>,
    through: bool,
    /// Windows' animations are switched off: no bounce and no shake.
    calm: bool,
}

thread_local!(static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) });

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn grow(self, by: f32) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + 2.0 * by, h: self.h + 2.0 * by }
    }

    fn has(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

// ---- the frame clock

static AWAKE: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();
static ASKED: AtomicBool = AtomicBool::new(false);

fn awake(on: bool) {
    *AWAKE.lock().unwrap() = on;
    WAKE.notify_one();
}

/// Asks for a frame each time the screen is drawn, while there is something to move.
fn clock(window: isize) {
    loop {
        drop(WAKE.wait_while(AWAKE.lock().unwrap(), |on| !*on).unwrap());
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        if !ASKED.swap(true, Ordering::AcqRel) {
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), FRAME, WPARAM(0), LPARAM(0)) };
        }
    }
}

// ---- what the app calls

pub fn attach(window: isize) {
    let now = Instant::now();
    let s = |at, feel| Spring::new(at, feel);
    PILL.set(Some(Pill {
        window: HWND(window as _), paint: None, phase: Phase::Hidden, since: now, began: now, heard: now, touched: now, last: now,
        voice: Voice::Seeds, accent: [1.0; 4], back: [0.0, 0.0, 0.0, 1.0], ink: 1.0, opacity: 1.0, zoom: 1.0, corner: String::new(), card: 8.0, brief: 2.5, show_words: false, words: String::new(), level: 0.0, past: Past::new(),
        there: s(0.0, (0.12, 1.0)), size: s(1.0, (0.24, 0.74)), width: s(112.0, MORPH), height: s(HEIGHT as f64, MORPH), shake: s(0.0, (0.1, 0.22)),
        tint: s(1.0, (0.5, 1.0)), voice_width: s(76.0, MORPH), a_voice: s(0.0, CONTENT), a_time: s(0.0, CONTENT), a_silent: s(0.0, CONTENT),
        a_words: s(0.0, CONTENT), a_notice: s(0.0, CONTENT), a_card: s(0.0, CONTENT), hits: vec![], pressed: None, through: true, calm: false,
    }));
    std::thread::spawn(move || clock(window));
}

fn with<T>(f: impl FnOnce(&mut Pill) -> T) -> T {
    PILL.with_borrow_mut(|p| f(p.as_mut().expect("the pill is attached")))
}

/// Takes over how the pill looks from the settings.
pub fn look(set: &Settings) {
    with(|p| {
        p.voice = match set.text("voice") {
            "trace" => Voice::Trace,
            "wave" => Voice::Wave,
            _ => Voice::Seeds,
        };
        let solid = |id| {
            let [r, g, b] = rgb(set.text(id));
            [r, g, b, 1.0]
        };
        (p.accent, p.back) = (solid("accent"), solid("pill"));
        p.ink = if light(p.back) > 0.179 { 0.0 } else { 1.0 };
        // The voice in white on a white pill, for example, would not show.
        let (a, b) = (light(p.accent) + 0.05, light(p.back) + 0.05);
        if a.max(b) / a.min(b) < 2.0 {
            p.accent = [p.ink, p.ink, p.ink, 1.0];
        }
        p.show_words = set.on("words");
        p.opacity = set.num("opacity") as f64 / 100.0;
        (p.card, p.brief) = (set.num("card") as f64, set.num("notice") as f64 / 10.0);
        p.zoom = set.num("size") as f32 / 100.0;
        p.corner = set.text("place").to_string();
        p.place(); // also gets ready to draw, which takes a moment, so not at the first key press
    })
}

/// Whether black is easier to read on this color than white.
/// How bright a color looks, from 0 to 1.
fn light(c: [f32; 4]) -> f32 {
    let [r, g, b] = [0, 1, 2].map(|i| if c[i] <= 0.04 { c[i] / 12.92 } else { ((c[i] + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn show(phase: Phase) {
    with(|p| p.enter(phase));
    awake(true);
}

pub fn notice(text: &str) {
    say(text, false, None);
}

/// A short message, with a tick or a button if wanted. A question stays as long as a card.
pub fn say(text: &str, check: bool, button: Option<(&'static str, Hit)>) {
    let seconds = with(|p| if button.is_some() { p.card } else { p.brief });
    show(Phase::Notice { text: text.to_string(), check, button, seconds });
}

pub fn words(text: String) {
    with(|p| p.words = text);
}

/// Draws one frame. `sound` is the microphone's level and peak since the last one.
pub fn frame(sound: Option<(f32, f32)>) {
    ASKED.store(false, Ordering::Release);
    if with(|p| p.frame(sound)) {
        awake(false);
    }
}

/// The button at this point of the window, in pixels. Pressing one lights it up.
pub fn press(x: i32, y: i32, down: bool) -> Option<Hit> {
    with(|p| {
        let k = p.scale();
        let hit = p.hits.iter().find(|h| h.0.grow(4.0).has(x as f32 / k, y as f32 / k)).map(|h| h.1);
        let was = std::mem::replace(&mut p.pressed, hit.filter(|_| down));
        hit.filter(|h| !down && was == Some(*h))
    })
}

// ---- motion

impl Pill {
    fn scale(&self) -> f32 {
        self.paint.as_ref().map_or(1.0, |p| p.scale)
    }

    fn enter(&mut self, phase: Phase) {
        let now = Instant::now();
        let locking = matches!((&self.phase, &phase), (Phase::Listening { .. }, Phase::Listening { .. }));
        self.since = now;
        self.touched = now;
        self.pressed = None;
        if matches!(phase, Phase::Listening { .. }) && !locking {
            (self.began, self.heard) = (now, now);
            self.words.clear();
            self.past = Past::new();
            self.level = 0.0;
        }
        if phase == Phase::Cancelled && !self.calm {
            self.shake.speed = -510.0;
        }
        let appears = self.there.at < 0.02 && !matches!(phase, Phase::Hidden | Phase::Done | Phase::Cancelled);
        self.phase = phase;
        if appears {
            self.last = now;
            self.place();
            self.aim();
            for s in [&mut self.width, &mut self.height, &mut self.voice_width, &mut self.a_voice, &mut self.a_time, &mut self.a_silent, &mut self.a_words, &mut self.a_notice, &mut self.a_card] {
                s.snap(s.to);
            }
            // Visible in the very first frame, then it springs up.
            self.there.snap(0.5);
            self.size.snap(if self.calm { 1.0 } else { 0.6 });
            self.tint.snap(1.0);
        }
    }

    /// Puts the window at its edge of the screen you are working on, at that screen's sharpness.
    fn place(&mut self) {
        unsafe {
            let mut moves = BOOL(1);
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moves as *mut _ as _), Default::default());
            self.calm = !moves.as_bool();
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), &mut info);
            let area = info.rcWork;
            let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), area.left, area.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            let scale = GetDpiForWindow(self.window) as f32 / 96.0 * self.zoom;
            if self.scale() != scale || self.paint.is_none() {
                self.paint = Painter::new(scale).ok();
            }
            if let Some(p) = &mut self.paint {
                let x = match self.corner.split(' ').nth(1) {
                    Some("left") => area.left,
                    Some(_) => area.right - p.pixels.cx,
                    None => (area.left + area.right - p.pixels.cx) / 2,
                };
                p.origin = POINT { x, y: if self.corner.starts_with("top") { area.top } else { area.bottom - p.pixels.cy } };
            }
        }
    }

    fn silent(&self) -> bool {
        matches!(self.phase, Phase::Listening { .. }) && self.heard.elapsed().as_secs_f64() > 2.0
    }

    /// Where everything is heading in the current phase.
    fn aim(&mut self) {
        let Some(paint) = &self.paint else { return };
        let silent = self.silent();
        let words = self.show_words && !self.words.is_empty() && !silent;
        let (listening, free) = match self.phase {
            Phase::Listening { hands_free } => (true, hands_free),
            _ => (false, false),
        };
        let leaving = matches!(self.phase, Phase::Hidden | Phase::Done | Phase::Cancelled);
        let shown = !leaving || self.phase == Phase::Cancelled && self.since.elapsed().as_secs_f64() < 0.24;
        self.there.to = shown as u8 as f64;
        self.there.feel = if shown { (0.12, 1.0) } else { (0.11, 1.0) };
        self.size.to = if shown || self.calm { 1.0 } else if self.phase == Phase::Done { 0.86 } else { 0.92 };
        self.size.feel = if shown { (0.24, 0.74) } else { (0.13, 1.0) };
        let lit = listening && !silent;
        self.tint.to = lit as u8 as f64;
        self.tint.feel = if lit { (0.22, 1.0) } else { (0.5, 1.0) };
        if leaving {
            return; // the pill goes as it is, so nothing moves inside it on the way out
        }
        let voice = if free || silent || words { 44.0 } else { 76.0 };
        let (mut w, mut h) = (112.0, HEIGHT);
        match &self.phase {
            Phase::Listening { .. } => {
                w = PAD + voice;
                if silent {
                    w += GAP + paint.width(SILENT, BODY, false);
                } else if words {
                    w += GAP + WORDS;
                }
                w += if free { GAP + paint.width(&self.time(), BODY, false) + 8.0 + ROUND + INSET } else { PAD };
            }
            Phase::Card { text, .. } => {
                w = CARD;
                h = 14.0 + paint.paragraph(text).1 + 12.0 + 18.0 + 8.0 + BUTTON + 8.0;
            }
            Phase::Notice { text, check, button, .. } => {
                w = PAD + if *check { 20.0 } else { 0.0 } + paint.width(text, BODY, false);
                w += button.map_or(PAD, |b| GAP + paint.width(b.0, SMALL, false) + 24.0 + INSET);
            }
            _ => {}
        }
        let feel = if h > HEIGHT { (0.38, 0.82) } else { MORPH };
        (self.width.feel, self.height.feel) = (feel, feel);
        (self.width.to, self.height.to) = (w.round() as f64, h.round() as f64);
        self.voice_width.to = voice as f64;
        for (s, on) in [
            (&mut self.a_voice, listening || self.phase == Phase::Writing), (&mut self.a_time, free), (&mut self.a_silent, silent), (&mut self.a_words, words),
            (&mut self.a_notice, matches!(self.phase, Phase::Notice { .. })), (&mut self.a_card, matches!(self.phase, Phase::Card { .. })),
        ] {
            s.to = on as u8 as f64;
        }
    }

    fn time(&self) -> String {
        let s = self.began.elapsed().as_secs();
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// True when nothing is left to draw.
    fn frame(&mut self, sound: Option<(f32, f32)>) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(std::mem::replace(&mut self.last, now)).as_secs_f64().min(0.1);
        let age = self.since.elapsed().as_secs_f64();
        if self.over() {
            self.touched = now;
        }
        let ends = match self.phase {
            Phase::Done => age > 0.25,
            Phase::Cancelled => age > 0.5,
            Phase::Card { .. } => self.touched.elapsed().as_secs_f64() > self.card,
            Phase::Notice { seconds, .. } => self.touched.elapsed().as_secs_f64() > seconds,
            _ => false,
        };
        if ends {
            self.phase = Phase::Hidden;
        }
        if let Some((rms, peak)) = sound {
            if peak > 1e-4 {
                self.heard = now;
            }
            self.level = follow(self.level, rms as f64, dt);
            self.past.push(self.level, dt);
        }
        self.aim();
        let mut moving = false;
        for s in [&mut self.there, &mut self.size, &mut self.width, &mut self.height, &mut self.shake, &mut self.tint, &mut self.voice_width, &mut self.a_voice, &mut self.a_time, &mut self.a_silent, &mut self.a_words, &mut self.a_notice, &mut self.a_card] {
            moving |= !s.still();
            s.step(dt);
        }
        let quiet = matches!(self.phase, Phase::Card { .. } | Phase::Notice { .. }) && !moving && self.pressed.is_none() && age > 1.0;
        if !quiet {
            self.draw();
            let live = !self.hits.is_empty();
            if live == self.through {
                self.through = !live;
                let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if live { WINDOW_EX_STYLE(0) } else { WS_EX_TRANSPARENT };
                unsafe { SetWindowLongPtrW(self.window, GWL_EXSTYLE, style.0 as isize) };
            }
        }
        let gone = self.phase == Phase::Hidden && self.there.at < 0.002;
        let _ = unsafe { ShowWindow(self.window, if gone { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        gone
    }

    fn over(&self) -> bool {
        let (Some(paint), false) = (&self.paint, self.hits.is_empty()) else { return false };
        let mut at = POINT::default();
        let _ = unsafe { GetCursorPos(&mut at) };
        self.body().has((at.x - paint.origin.x) as f32 / paint.scale, (at.y - paint.origin.y) as f32 / paint.scale)
    }

    /// The pill at the size it is heading for, so a button takes clicks from its first frame.
    fn body(&self) -> Rect {
        self.at(self.width.to as f32, self.height.to as f32)
    }

    /// Where a pill of this size goes on the canvas.
    fn at(&self, w: f32, h: f32) -> Rect {
        let x = match self.corner.split(' ').nth(1) {
            Some("left") => BOTTOM,
            Some(_) => CANVAS.0 - BOTTOM - w,
            None => (CANVAS.0 - w) / 2.0,
        };
        Rect { x, y: if self.corner.starts_with("top") { BOTTOM } else { CANVAS.1 - BOTTOM - h }, w, h }
    }
}

const SILENT: &str = "Not hearing you. Check the microphone.";

// ---- drawing

impl Pill {
    fn draw(&mut self) {
        let Some(p) = &self.paint else { return };
        let (w, h) = (self.width.at as f32, self.height.at as f32);
        let (body, now) = (self.body(), self.at(w, h));
        let on = |strong: f32| [self.ink, self.ink, self.ink, strong];
        let mut hits = Vec::new();
        let result = p.frame(|| {
            let s = self.size.at as f32;
            let (cx, cy) = (now.x + w / 2.0 + self.shake.at as f32, now.y + h / 2.0);
            p.shift(s, cx - w / 2.0 * s, cy - h / 2.0 * s);
            let all = Rect { x: 0.0, y: 0.0, w, h };
            let r = (h / 2.0).min(BUTTON / 2.0 + 8.0);
            for i in 0..9 {
                let by = 9.0 - i as f32;
                p.fill(Rect { y: 4.0, ..all }.grow(by), r + by, [0.0, 0.0, 0.0, 0.012 + 0.004 * i as f32]);
            }
            p.fill(all, r, self.back);
            p.edge(all.grow(-0.25), r, on(0.11));
            unsafe { p.to.PushAxisAlignedClip(&all.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };

            // How far the card has opened. What is on the pill leaves early, what is on the card comes late.
            let open = if self.height.to as f32 > HEIGHT { (h - HEIGHT) / (self.height.to as f32 - HEIGHT) } else { ((h - HEIGHT) / 60.0).max(0.0) };
            let on_pill = 1.0 - ease(0.0, 0.35, open as f64) as f32;
            let row = HEIGHT / 2.0;
            let top = h - HEIGHT; // the pill's own row stays at the bottom while the card closes

            let vw = self.voice_width.at as f32;
            let seen = self.a_voice.at as f32 * on_pill;
            if seen > 0.001 {
                self.draw_voice(p, Rect { x: PAD, y: top + (HEIGHT - VOICE) / 2.0, w: vw, h: VOICE }, seen);
            }
            let right = PAD + vw;
            let stop = Rect { x: w - INSET - ROUND, y: top + INSET, w: ROUND, h: ROUND };
            let time = self.time();
            let time_x = stop.x - 8.0 - p.width(&time, BODY, false);
            // Nothing shows before the pill has room for it.
            let room = |slack: f32| ease(-14.0, 2.0, slack as f64) as f32;
            let a = self.a_time.at as f32 * on_pill;
            p.text(&time, BODY, false, on(MAIN), a * room(time_x - right - 8.0), time_x, top + row);
            let a = a * room(stop.x - right - 8.0);
            p.fill(stop, ROUND / 2.0, fade(if self.pressed == Some(Hit::Stop) { on(PRESSED) } else { on(FILL) }, a));
            p.fill(Rect { x: stop.x + 8.0, y: stop.y + 8.0, w: 8.0, h: 8.0 }, 1.5, fade(on(MAIN), a));

            let x = right + GAP;
            let limit = if self.a_time.to > 0.0 { time_x - GAP } else { w - PAD };
            p.text(SILENT, BODY, false, on(SECOND), self.a_silent.at as f32 * on_pill * room(limit - x - p.width(SILENT, BODY, false)), x, top + row);
            let a = self.a_words.at as f32 * on_pill * room(limit - x - WORDS);
            if a > 0.001 {
                let strip = Rect { x, y: top, w: WORDS, h: HEIGHT };
                unsafe { p.to.PushAxisAlignedClip(&strip.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) };
                let wide = p.width(&self.words, BODY, false);
                p.text(&self.words, BODY, false, on(MAIN), a, x + (WORDS - wide).min(0.0), top + row);
                if wide > WORDS {
                    p.shade(Rect { w: 32.0, ..strip }, self.back);
                }
                unsafe { p.to.PopAxisAlignedClip() };
            }

            if let Phase::Notice { text, check, button, .. } = &self.phase {
                let a = self.a_notice.at as f32;
                let mut x = PAD;
                if *check {
                    p.tick(x, top + row, fade(on(SECOND), a));
                    x += 20.0;
                }
                p.text(text, BODY, false, on(MAIN), a, x, top + row);
                if let Some((b, hit)) = button {
                    let bw = p.width(b, SMALL, false) + 24.0;
                    let at = Rect { x: w - INSET - bw, y: top + INSET, w: bw, h: ROUND };
                    p.fill(at, ROUND / 2.0, fade(if self.pressed == Some(*hit) { on(PRESSED) } else { on(FILL) }, a));
                    p.text(b, SMALL, false, on(MAIN), a, at.x + 12.0, top + row);
                    hits.push((Rect { x: body.x + body.w - INSET - bw, y: body.y + INSET, ..at }, *hit));
                }
            }
            if let Phase::Card { text, why } = &self.phase {
                let a = (ease(0.68, 1.0, open as f64) * self.a_card.at) as f32;
                p.draw_paragraph(text, fade(on(MAIN), a), CARD_PAD, 14.0);
                p.text(why, SMALL, false, on(SECOND), a, CARD_PAD, h - 8.0 - BUTTON - 8.0 - 9.0);
                let mut x = w - 8.0;
                for (label, hit) in [("Paste when I click a field", Hit::PasteLater), ("Copy", Hit::Copy), ("Dismiss", Hit::Dismiss)] {
                    let main = hit == Hit::PasteLater;
                    let bw = p.width(label, SMALL, main) + 26.0;
                    x -= bw;
                    let at = Rect { x, y: h - 8.0 - BUTTON, w: bw, h: BUTTON };
                    let down = self.pressed == Some(hit);
                    p.fill(at, BUTTON / 2.0, fade(if main && down { on(0.64) } else if main { on(MAIN) } else if down { on(PRESSED) } else { on(FILL) }, a));
                    p.text(label, SMALL, main, if main { self.back } else { on(MAIN) }, a, x + 13.0, at.y + BUTTON / 2.0);
                    hits.push((Rect { x: body.x + body.w - (w - x), y: body.y + body.h - 8.0 - BUTTON, ..at }, hit));
                    x -= 6.0;
                }
            }
            if (self.phase == Phase::Listening { hands_free: true }) {
                hits.push((Rect { x: body.x + body.w - INSET - ROUND, y: body.y + INSET, w: ROUND, h: ROUND }, Hit::Stop));
            }
            unsafe { p.to.PopAxisAlignedClip() };
            p.shift(1.0, 0.0, 0.0);
        });
        let failed = result.and_then(|()| p.show(self.window, self.there.at * self.opacity)).is_err();
        self.hits = hits;
        if failed {
            let (scale, origin) = (p.scale, p.origin);
            self.paint = Painter::new(scale).ok();
            self.paint.iter_mut().for_each(|p| p.origin = origin);
        }
    }

    fn draw_voice(&self, p: &Painter, r: Rect, seen: f32) {
        let t = self.tint.at.clamp(0.0, 1.0) as f32;
        let quiet = [self.ink, self.ink, self.ink, QUIET];
        let color = fade(std::array::from_fn(|i| quiet[i] + (self.accent[i] - quiet[i]) * t), seen);
        let mid = r.y + r.h / 2.0;
        if self.phase == Phase::Writing {
            // A bump runs along the dots, so you can see it is still working.
            let at = (self.since.elapsed().as_secs_f32() * 1.25).fract() * 7.0 - 1.0;
            for i in 0..5 {
                let near = (-(i as f32 - at).powi(2) / 0.9).exp();
                let tall = 5.0 + 7.0 * near;
                p.fill(Rect { x: r.x + r.w / 2.0 + (i as f32 - 2.0) * 10.0 - 2.5, y: mid - tall / 2.0, w: 5.0, h: tall }, 2.5, [self.ink, self.ink, self.ink, (0.34 + 0.6 * near) * seen]);
            }
            return;
        }
        const SPEED: f64 = 52.0; // how fast the trace and the wave pass by, per second
        match self.voice {
            // Five dots that stretch with the voice. The outer ones follow a moment later.
            Voice::Seeds => {
                for i in 0..5i32 {
                    let ring = (i - 2).abs() as f64;
                    let tall = 5.0 + (self.past.ago(ring * 0.07).powf(0.85) * (1.0 - ring * 0.18)) as f32 * (r.h - 5.0);
                    p.fill(Rect { x: r.x + r.w / 2.0 + (i as f32 - 2.0) * 10.0 - 2.5, y: mid - tall / 2.0, w: 5.0, h: tall }, 2.5, color);
                }
            }
            Voice::Trace => {
                let n = (r.w / 1.5) as usize + 1;
                let half: Vec<(f32, f32)> = (0..=n).map(|i| {
                    let x = (i as f32 * 1.5).min(r.w);
                    let mut tall = 0.75 + self.past.ago((r.w - x) as f64 / SPEED).powf(1.8) as f32 * (r.h / 2.0 * 0.9 - 0.75);
                    let left = r.w - x;
                    if left < 3.0 {
                        tall = 0.75 + (tall - 0.75) * (1.0 - ((3.0 - left) / 3.0).powi(2)).max(0.0).sqrt();
                    }
                    (r.x + x, tall)
                }).collect();
                let around = half.iter().map(|&(x, t)| (x, mid - t)).chain(half.iter().rev().map(|&(x, t)| (x, mid + t)));
                p.shape(&around.collect::<Vec<_>>(), true, color);
                p.shade(Rect { w: r.w * 0.42, ..r }, self.back);
            }
            Voice::Wave => {
                let line: Vec<(f32, f32)> = (0..=(r.w * 2.0) as usize).map(|i| {
                    let back = r.w as f64 - i as f64 / 2.0;
                    let tall = (r.h as f64 / 2.0 - 1.0) * self.past.ago(back / SPEED).powf(1.2);
                    (r.x + i as f32 / 2.0, mid + (tall * (std::f64::consts::TAU * (self.past.clock * SPEED - back) / 13.0).sin()) as f32)
                }).collect();
                p.shape(&line, false, color);
                p.shade(Rect { w: r.w * 0.4, ..r }, self.back);
            }
        }
    }
}

fn fade(mut c: [f32; 4], by: f32) -> [f32; 4] {
    c[3] *= by.clamp(0.0, 1.0);
    c
}

/// Draws with Direct2D into a bitmap that Windows blends onto the screen.
struct Painter {
    d2d: ID2D1Factory,
    to: ID2D1DCRenderTarget,
    write: IDWriteFactory,
    font: HSTRING,
    dc: HDC,
    bitmap: HBITMAP,
    pixels: SIZE,
    scale: f32,
    origin: POINT,
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Painter {
    fn new(scale: f32) -> Result<Painter> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let to = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                ..Default::default()
            })?;
            to.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            write.GetSystemFontCollection(&mut fonts, false)?;
            let (mut index, mut there) = (0, BOOL(0));
            let new = h!("Segoe UI Variable Text"); // Windows 11 only
            fonts.ok_or(E_FAIL)?.FindFamilyName(new, &mut index, &mut there)?;
            let font = if there.as_bool() { new.clone() } else { h!("Segoe UI").clone() };
            let pixels = SIZE { cx: (CANVAS.0 * scale).round() as i32, cy: (CANVAS.1 * scale).round() as i32 };
            let dc = CreateCompatibleDC(None);
            let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: pixels.cx, biHeight: -pixels.cy, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(dc, bitmap.into());
            Ok(Painter { d2d, to, write, font, dc, bitmap, pixels, scale, origin: POINT::default() })
        }
    }

    fn frame(&self, draw: impl FnOnce()) -> Result<()> {
        unsafe {
            self.to.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.pixels.cx, bottom: self.pixels.cy })?;
            self.to.BeginDraw();
            self.to.Clear(None);
            draw();
            self.to.EndDraw(None, None)
        }
    }

    fn show(&self, window: HWND, there: f64) -> Result<()> {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (there.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        unsafe { UpdateLayeredWindow(window, None, Some(&self.origin), Some(&self.pixels), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA) }
    }

    fn shift(&self, s: f32, x: f32, y: f32) {
        unsafe { self.to.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: x, M32: y }) }
    }

    fn brush(&self, c: [f32; 4]) -> Option<ID2D1SolidColorBrush> {
        (c[3] > 0.002).then(|| unsafe { self.to.CreateSolidColorBrush(&color(c), None).ok() }).flatten()
    }

    fn fill(&self, r: Rect, radius: f32, c: [f32; 4]) {
        let Some(b) = self.brush(c) else { return };
        unsafe { self.to.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b) }
    }

    fn edge(&self, r: Rect, radius: f32, c: [f32; 4]) {
        let Some(b) = self.brush(c) else { return };
        unsafe { self.to.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b, 0.5, None) }
    }

    fn shape(&self, points: &[(f32, f32)], filled: bool, c: [f32; 4]) {
        let Some(b) = self.brush(c) else { return };
        let all: Vec<_> = points.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
        let _ = (|| unsafe {
            let path = self.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(all[0], if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            sink.AddLines(&all[1..]);
            sink.EndFigure(if filled { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close()?;
            if filled {
                self.to.FillGeometry(&path, &b, None);
            } else {
                self.to.DrawGeometry(&path, &b, 1.6, None);
            }
            Ok::<_, Error>(())
        })();
    }

    fn tick(&self, x: f32, mid: f32, c: [f32; 4]) {
        self.shape(&[(x + 1.0, mid), (x + 4.5, mid + 3.5), (x + 11.0, mid - 4.0)], false, c);
    }

    /// Fades out what is under the left edge, by drawing the pill's own colour over it.
    fn shade(&self, r: Rect, back: [f32; 4]) {
        let _ = (|| unsafe {
            let ends = [(0.0, back), (1.0, fade(back, 0.0))].map(|(position, c)| D2D1_GRADIENT_STOP { position, color: color(c) });
            let stops = self.to.CreateGradientStopCollection(&ends, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let at = |x| Vector2 { X: x, Y: 0.0 };
            let b = self.to.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: at(r.x), endPoint: at(r.x + r.w) }, None, &stops)?;
            self.to.FillRectangle(&r.d2d(), &b);
            Ok::<_, Error>(())
        })();
    }

    fn layout(&self, text: &str, size: f32, bold: bool, wide: f32, tall: f32) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let weight = DWRITE_FONT_WEIGHT(if bold { 600 } else { 450 });
            let f = self.write.CreateTextFormat(&self.font, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, h!("en-us"))?;
            self.write.CreateTextLayout(&text, &f, wide, tall)
        }
    }

    fn width(&self, text: &str, size: f32, bold: bool) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = self.layout(text, size, bold, 9999.0, 99.0).and_then(|l| unsafe { l.GetMetrics(&mut m) });
        m.widthIncludingTrailingWhitespace
    }

    /// One line, centred on `mid`.
    #[allow(clippy::too_many_arguments)]
    fn text(&self, text: &str, size: f32, bold: bool, c: [f32; 4], seen: f32, x: f32, mid: f32) {
        let Some(b) = self.brush(fade(c, seen)) else { return };
        let _ = (|| unsafe {
            let l = self.layout(text, size, bold, 9999.0, 40.0)?;
            l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            self.to.DrawTextLayout(Vector2 { X: x, Y: mid - 20.0 }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            Ok::<_, Error>(())
        })();
    }

    /// The card's text and its height: up to four lines, then an ellipsis.
    fn paragraph(&self, text: &str) -> (Option<IDWriteTextLayout>, f32) {
        let line = 18.0;
        let made = (|| unsafe {
            let l = self.layout(text, BODY, false, CARD - 2.0 * CARD_PAD, 4.0 * line)?;
            l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, 13.5)?;
            let dots = self.write.CreateEllipsisTrimmingSign(&l)?;
            l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_WORD, ..Default::default() }, &dots)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok::<_, Error>((l, m.lineCount))
        })();
        match made {
            Ok((l, n)) => (Some(l), n.clamp(1, 4) as f32 * line),
            Err(_) => (None, line),
        }
    }

    fn draw_paragraph(&self, text: &str, c: [f32; 4], x: f32, y: f32) {
        if let (Some(b), (Some(l), _)) = (self.brush(c), self.paragraph(text)) {
            unsafe { self.to.DrawTextLayout(Vector2 { X: x, Y: y }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP) }
        }
    }
}

fn color(c: [f32; 4]) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] }
}
