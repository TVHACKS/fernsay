#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]
mod ahead;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod backup;
mod cleanup;
mod fetch;
#[cfg(windows)]
mod focus;
mod keys;
mod knobs;
mod learn;
mod letters;
mod motion;
mod net;
#[cfg(windows)]
mod page;
#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod pill;
#[cfg(windows)]
mod speech;
mod rules;
mod sounds;
mod store;

#[cfg(windows)]
fn main() {
    use std::time::Instant;
    let args: Vec<String> = std::env::args().collect();
    // With a recording this times the installed setup. Otherwise it is the app, and --quiet leaves its window closed.
    let wav = match args.get(1) {
        Some(a) if a != "--quiet" => a,
        quiet => return app::run(quiet.is_none() && !panel::started_by_windows()),
    };
    let dir = app::dir();
    let set = store::settings(&dir).expect("settings");
    let (samples, rate) = read_wav(wav).expect("a 16-bit mono wav");
    println!("server: {}", cleanup::test(&set, &cleanup::models(&set)));
    let mut speech = speech::Speech::open(&store::speech_model(&dir, &set).expect("speech model"), set.num("speech_cores") as i32, app::letters(&set)).expect("speech model");
    let near = rules::Near::default();
    for _ in 0..8 {
        let local = backup::ready(&dir, &set);
        let pc = cleanup::scout(&set, local.as_ref(), &near);
        let t = Instant::now();
        let raw = speech.text(&samples, rate).expect("transcript");
        let heard = t.elapsed().as_millis();
        let t = Instant::now();
        let (text, by) = cleanup::tidy(&set, local.as_ref(), &cleanup::take_back(&cleanup::prepare(&raw, &set, &near)), &near, pc);
        println!("speech {heard} ms | cleanup {} ms, {by} | {text:?}", t.elapsed().as_millis());
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

#[cfg(windows)]
fn read_wav(path: &str) -> Option<(Vec<f32>, i32)> {
    let b = std::fs::read(path).ok()?;
    let word = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let long = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (mut i, mut rate) = (12, 0);
    while let Some(id) = b.get(i..i + 4) {
        let n = long(i + 4)? as usize;
        if id == b"fmt " {
            if word(i + 10)? != 1 || word(i + 22)? != 16 {
                return None;
            }
            rate = long(i + 12)? as i32;
        } else if id == b"data" {
            let d = &b[i + 8..(i + 8 + n).min(b.len())];
            return Some((d.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(), rate));
        }
        i += 8 + n + (n & 1);
    }
    None
}

#[cfg(not(windows))]
fn main() {}
