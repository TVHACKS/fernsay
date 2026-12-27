//! The speech model knows 25 languages and guesses anew for each piece of speech, so English can come out in Russian. It takes
//! no language, but letters that nobody here uses can be made less likely. Speech that still comes out in them is another
//! language, and is left out. Same rules as Letters.java.
use std::{fs, path::Path};

pub const CYRILLIC: u8 = 1;
pub const GREEK: u8 = 2;
/// Every language may be written, so the app looks for a change of language at each pause.
pub const ALL: u8 = CYRILLIC | GREEK;
/// How a tensor's name and the start of its numbers look in the file. The last layer adds one number to each word piece's score.
const LAST: &[u8] = b"\x42\x10joint_net.2.bias\x4a";
/// How much lower other letters score. Enough for a short English word, too little to hide real Russian. With every language
/// allowed it is needed too: short English phrases came out in Cyrillic without it.
const LESS: f32 = 4.0;

/// Which of the two the model may write. `device` is for its language and the keyboard in use.
pub fn allowed(mixed: bool, device: u8) -> u8 {
    if mixed { ALL } else { device }
}

/// What the language with this Windows number is written in.
pub fn of_language(language: u16) -> u8 {
    match language & 0x3FF {
        0x02 | 0x19 | 0x22 | 0x23 | 0x3F => CYRILLIC, // Bulgarian, Russian, Ukrainian, Belarusian, Kazakh
        0x08 => GREEK,
        _ => 0,
    }
}

fn of_text(piece: &str) -> u8 {
    piece.chars().fold(0, |all, c| all | match c {
        '\u{370}'..='\u{3FF}' | '\u{1F00}'..='\u{1FFF}' => GREEK,
        '\u{400}'..='\u{52F}' => CYRILLIC,
        _ => 0,
    })
}

/// Whether the text has letters that are not allowed.
pub fn other(text: &str, allowed: u8) -> bool {
    of_text(text) & !allowed != 0
}

/// The letters most of the text is in: CYRILLIC, GREEK or 0 for others. None without any letters.
pub fn main(text: &str) -> Option<u8> {
    let count = |of: u8| text.chars().filter(|c| c.is_alphabetic() && of_text(c.encode_utf8(&mut [0; 4])) == of).count();
    [0, CYRILLIC, GREEK].into_iter().map(|of| (count(of), of)).filter(|c| c.0 > 0).max_by_key(|c| c.0).map(|c| c.1)
}

/// The text without the words in other letters. Numbers and dashes left alone by that are not worth keeping.
pub fn without(text: &str, allowed: u8) -> String {
    if !other(text, allowed) {
        return text.to_string();
    }
    let left: Vec<&str> = text.split_whitespace().filter(|w| !other(w, allowed)).collect();
    if left.iter().any(|w| w.chars().any(char::is_alphabetic)) { left.join(" ") } else { String::new() }
}

/// Makes the word pieces with other letters less likely. `tokens` has a piece and its number on each line. False when this is
/// not the kind of model it knows; then `joiner` is as it was.
fn close(joiner: &mut [u8], tokens: &str, allowed: u8) -> bool {
    let found: Vec<usize> = joiner.windows(LAST.len()).enumerate().filter(|(_, w)| *w == LAST).map(|(i, _)| i + LAST.len()).collect();
    let [mut at] = found[..] else { return false };
    let mut size = 0usize;
    for shift in (0..28).step_by(7) {
        let Some(&b) = joiner.get(at) else { return false };
        at += 1;
        size |= ((b & 0x7F) as usize) << shift;
        if b < 0x80 {
            break;
        }
    }
    let Some(scores) = joiner.get_mut(at..at + size) else { return false };
    let shut: Option<Vec<usize>> = tokens.lines().filter_map(|l| l.rsplit_once(' ')).filter(|(piece, _)| other(piece, allowed)).map(|(_, n)| n.trim().parse().ok().filter(|n| n * 4 + 4 <= size)).collect();
    let Some(shut) = shut else { return false };
    for n in shut {
        let score: &mut [u8; 4] = (&mut scores[n * 4..n * 4 + 4]).try_into().expect("four bytes");
        *score = (f32::from_le_bytes(*score) - LESS).to_le_bytes();
    }
    true
}

/// The file of this model's last part to use: its own, or a copy beside it that prefers the allowed letters, or Latin ones when all are.
pub fn joiner(dir: &Path, allowed: u8) -> String {
    let own = dir.join("joiner.int8.onnx");
    let copy = dir.join("joiner.letters.onnx");
    let prefer = if allowed == ALL { 0 } else { allowed };
    let made = (|| {
        let mut all = fs::read(&own).ok()?;
        (close(&mut all, &fs::read_to_string(dir.join("tokens.txt")).ok()?, prefer) && fs::write(&copy, all).is_ok()).then_some(())
    })().is_some();
    if made { copy } else { own }.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: &str = "▁the 0\n▁при 1\né 2\nω 3\n<blk> 4\n";

    fn model(name: &[u8]) -> Vec<u8> {
        let mut m = [b"before\x42\x10".as_slice(), name, b"\x4a\x98\x00"].concat(); // 24 bytes: five pieces and a length of time
        for i in 0..6 {
            m.extend((i as f32).to_le_bytes());
        }
        m.extend(b"after");
        m
    }

    fn scores(allowed: u8) -> Vec<f32> {
        let (before, mut m) = (model(b"joint_net.2.bias"), model(b"joint_net.2.bias"));
        assert!(close(&mut m, TOKENS, allowed));
        let at = m.len() - 29;
        assert!(m[..at] == before[..at] && m[at + 24..] == before[at + 24..]);
        m[at..at + 24].chunks(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    #[test]
    fn other_letters_become_less_likely() {
        assert_eq!(scores(0), [0.0, 1.0 - LESS, 2.0, 3.0 - LESS, 4.0, 5.0]);
        assert_eq!(scores(CYRILLIC), [0.0, 1.0, 2.0, 3.0 - LESS, 4.0, 5.0]);
        assert_eq!(scores(GREEK), [0.0, 1.0 - LESS, 2.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn words_in_other_letters_are_left_out() {
        assert_eq!(without("Thumbs up эможи. Привет, see you", 0), "Thumbs up see you");
        assert_eq!([without("В 1999 году — да.", 0), without("42", 0)], ["", "42"]);
        assert_eq!(without("Привет, see you", CYRILLIC), "Привет, see you");
        assert_eq!([main("Hi, Олег, how are you"), main("Привет, Bob"), main("Γεια"), main("42.")], [Some(0), Some(CYRILLIC), Some(GREEK), None]);
        assert!(other("Привет", GREEK) && !other("Привет", CYRILLIC) && !other("Café 10 €", 0));
    }

    #[test]
    fn unknown_models_stay_as_they_are() {
        let twice = [model(b"joint_net.2.bias"), model(b"joint_net.2.bias")].concat();
        for (m, tokens) in [(model(b"joint_net.9.bias"), TOKENS), (twice, TOKENS), (model(b"joint_net.2.bias"), "при 6\n"), (model(b"joint_net.2.bias")[..40].to_vec(), TOKENS)] {
            let mut new = m.clone();
            assert!(!close(&mut new, tokens, 0));
            assert_eq!(new, m);
        }
    }

    #[test]
    fn the_device_decides_unless_a_setting_does() {
        assert_eq!([allowed(false, 0), allowed(false, GREEK), allowed(true, 0)], [0, GREEK, ALL]);
        assert_eq!([0x0409, 0x0419, 0x0422, 0x0408, 0x0407].map(of_language), [0, CYRILLIC, CYRILLIC, GREEK, 0]);
    }

    /// FERNSAY_MODEL=folder cargo test real_model: makes the copy in a real model folder.
    #[test]
    fn real_model() {
        if let Ok(dir) = std::env::var("FERNSAY_MODEL") {
            assert!(joiner(Path::new(&dir), 0).ends_with("joiner.letters.onnx"));
        }
    }
}
