//! Finds dictionary words in a transcript by how they sound, so only the wanted spelling has to be listed.
//! The sound code and the idea of sparing ordinary words come from btahir/saylark (MIT, see THIRD_PARTY.md).
//! android/src/app/fernsay/Sounds.java follows the same rules, and shared/dictionary-cases.json checks both.
use std::{collections::HashSet, sync::OnceLock};

/// Short words that join a sentence together and are never part of a misheard name.
const JOINING: &str = " a all am an and are as at be by do for from go had has he her his i if in is it its me my no not of on or our she so that the then they this to up us was we were with you your ";

/// Heard right far more often than a name that sounds like them.
const DATES: &str = " monday tuesday wednesday thursday friday saturday sunday january february march april june july august september october november december ";

fn ordinary(word: &str) -> bool {
    static WORDS: OnceLock<HashSet<&str>> = OnceLock::new();
    WORDS.get_or_init(|| include_str!("../../shared/words.txt").lines().collect()).contains(word)
}

/// Whether every part of this name is an ordinary word, so sound alone cannot tell it was meant.
pub fn everyday(name: &str) -> bool {
    name.split([' ', '-']).all(|w| ordinary(&spelling(w)))
}

fn plain(c: char) -> char {
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        c => c,
    }
}

/// Lowercase letters and digits only: "Next.js" and "nextjs" are the same.
fn spelling(s: &str) -> String {
    s.to_lowercase().chars().map(plain).filter(char::is_ascii_alphanumeric).collect()
}

/// A rough English sound code: "real bird" and "Reelbird" are both RLPT.
fn sound(key: &str) -> String {
    let s: Vec<char> = key.chars().collect();
    let mut marks = String::new();
    let mut i = 0;
    while i < s.len() {
        let next = s.get(i + 1).copied().unwrap_or(' ');
        let soft = "eiy".contains(next);
        let (mark, used) = match (s[i], next) {
            ('a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'w' | 'h', _) => ("a", 1),
            ('p', 'h') => ("F", 2),
            ('p' | 'b', _) => ("P", 1),
            ('s', 'c') if s.get(i + 2) == Some(&'h') => ("SK", 3),
            ('s' | 'c', 'h') => ("X", 2),
            ('c', 'k') => ("K", 2),
            ('s' | 'z', _) => ("S", 1),
            ('c', _) if soft => ("S", 1),
            ('g', 'h') => ("K", 2),
            ('d', 'g') => ("J", 2),
            ('g', _) if soft => ("J", 1),
            ('j', _) => ("J", 1),
            ('c' | 'k' | 'q' | 'g', _) => ("K", 1),
            ('t', 'h') => ("0", 2),
            ('t' | 'd', _) => ("T", 1),
            ('v' | 'f', _) => ("F", 1),
            ('x', _) => ("KS", 1),
            (c, _) => {
                marks.push(c.to_ascii_uppercase());
                i += 1;
                continue;
            }
        };
        marks.push_str(mark);
        i += used;
    }
    // An r after a vowel and before a consonant or the end is silent. Vowels only count at the start.
    let m: Vec<char> = marks.chars().collect();
    let mut out = String::new();
    for (i, &c) in m.iter().enumerate() {
        let silent = c == 'R' && i > 0 && m[i - 1] == 'a' && m.get(i + 1) != Some(&'a');
        if c == 'a' && i == 0 {
            out.push('A');
        } else if c != 'a' && !silent && !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// 1 for the same text, 0 for nothing in common.
fn alike(a: &str, b: &str) -> f64 {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    let mut long = 0;
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let cost = corner + usize::from(x != b[j]);
            corner = row[j + 1];
            row[j + 1] = cost.min(corner + 1).min(row[j] + 1);
        }
        long = i + 1;
    }
    let long = long.max(b.len());
    if long == 0 { 1.0 } else { 1.0 - row[b.len()] as f64 / long as f64 }
}

struct Term<'a> {
    word: &'a str,
    key: String,
    sound: String,
    ordinary: bool,
    /// Only seen in the text nearby. The dictionary's words were chosen by the user, so they need less proof.
    near: bool,
}

/// A word of the transcript: where its letters start and end, without punctuation or a closing 's.
struct Piece {
    start: usize,
    end: usize,
    key: String,
    /// Nothing but one stretch of spaces between this word and the one before.
    joined: bool,
}

fn pieces(text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut at = 0;
    for w in text.split(|c: char| c.is_whitespace() || "\u{2013}\u{2014}".contains(c)).filter(|w| !w.is_empty()) {
        let start = at + text[at..].find(w).unwrap_or(0);
        at = start + w.len();
        let core = w.trim_matches(|c: char| !c.is_alphanumeric());
        if core.is_empty() {
            continue;
        }
        let from = start + w.find(core).unwrap_or(0);
        let core = ["'s", "\u{2019}s", "'S"].iter().find_map(|s| core.strip_suffix(s)).unwrap_or(core);
        let joined = out.last().is_some_and(|p| text[p.end..from].chars().all(|c| c == ' '));
        out.push(Piece { start: from, end: from + core.len(), key: spelling(core), joined });
    }
    out
}

/// The vowel sound a word ends with. An e alone is silent.
fn close(key: &str) -> Option<char> {
    let key = key.strip_suffix("ie").map_or(key, |_| "i");
    key.chars().last().filter(|c| "aiouy".contains(*c)).map(|c| if c == 'y' { 'i' } else { c })
}

/// How sure it is that these words are the term, or None. Higher is surer.
fn score(words: &[Piece], key: &str, term: &Term) -> Option<f64> {
    if key == term.key {
        return (!term.ordinary).then_some(3.0);
    }
    let many = words.len() > 1;
    let usual = words.iter().all(|w| ordinary(&w.key));
    // An ordinary word on its own ("cloud") stays: only the sentence can tell, and that is the model's job.
    if term.ordinary || key.len() < 4 || term.key.len() < 4 || (usual && !many) {
        return None;
    }
    if many && words.iter().any(|w| JOINING.contains(&format!(" {} ", w.key))) {
        return None;
    }
    let (short, long) = (key.len().min(term.key.len()), key.len().max(term.key.len()));
    let p = if short * 20 < long * 9 { 0.0 } else { alike(key, &term.key) };
    if p < 0.45 {
        return None;
    }
    let heard = sound(key);
    let s = alike(&heard, &term.sound);
    let same = s == 1.0;
    // Erica is not Eric, though both may be in the conversation.
    if term.near && (DATES.contains(&format!(" {key} ")) || !same || p < 0.55 || close(key) != close(&term.key)) {
        return None;
    }
    let sure = if term.near { !usual || p >= 0.65 } else if usual { same && p >= 0.65 } else { (s >= 0.8 && p >= 0.7) || (same && heard.len() >= 4) };
    sure.then_some(s + p)
}

/// The score of a stretch of words, and the "s" to keep when it is a plural.
fn rate(span: &[Piece], t: &Term) -> Option<(f64, &'static str)> {
    let key: String = span.iter().map(|w| w.key.as_str()).collect();
    let one = key.strip_suffix('s').filter(|_| !t.key.ends_with('s'));
    let plural = one.and_then(|k| score(span, k, t)).map(|s| (s, "s"));
    let single = score(span, &key, t).map(|s| (s, ""));
    if plural.map(|p| p.0) > single.map(|s| s.0) { plural } else { single }
}

/// Writes the listed words where the transcript has something that sounds like them.
pub fn fix<'a>(text: &str, words: impl Iterator<Item = &'a str>) -> String {
    write(text, words, false)
}

/// The same with names from the text nearby.
pub fn fix_near(text: &str, names: &[&str]) -> String {
    write(text, names.iter().copied(), true)
}

fn write<'a>(text: &str, words: impl Iterator<Item = &'a str>, near: bool) -> String {
    // ".NET" and "C++" are left to the model: without their signs they are an ordinary word or a single letter.
    let edges = |w: &&str| w.starts_with(char::is_alphanumeric) && w.ends_with(char::is_alphanumeric);
    let terms: Vec<Term> = words.filter(edges).map(|word| {
        let key = spelling(word);
        Term { word, sound: sound(&key), ordinary: everyday(word), key, near }
    }).filter(|t| !t.key.is_empty()).collect();
    let all = pieces(text);
    let mut out = String::new();
    let (mut done, mut i) = (0, 0);
    while i < all.len() {
        let mut best: Option<(f64, usize, String)> = None;
        for n in 1..=3.min(all.len() - i) {
            let span = &all[i..i + n];
            if n > 1 && !span[n - 1].joined {
                break;
            }
            for t in &terms {
                let Some((s, end)) = rate(span, t) else { continue };
                // "big solid kraft" is close to SolidCraft, but "solid kraft" is closer.
                let less = |part| n > 1 && rate(part, t).is_some_and(|(p, _)| p >= s);
                // The longest stretch wins, so "Claude Code" beats "Claude".
                if !less(&span[1..]) && !less(&span[..n - 1]) && best.as_ref().is_none_or(|b| (n, s) > (b.1, b.0)) {
                    best = Some((s, n, format!("{}{end}", t.word)));
                }
            }
        }
        match best {
            Some((_, n, word)) => {
                out.push_str(&text[done..all[i].start]);
                out.push_str(&word);
                done = all[i + n - 1].end;
                i += n;
            }
            None => i += 1,
        }
    }
    out + &text[done..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cases() {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../shared/dictionary-cases.json")).unwrap();
        let terms: Vec<&str> = v["terms"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
        let wrong: Vec<_> = v["cases"].as_array().unwrap().iter().filter_map(|c| {
            let got = fix(c[0].as_str().unwrap(), terms.iter().copied());
            (got != c[1].as_str().unwrap()).then(|| format!("{got:?} should be {}", c[1]))
        }).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// FERNSAY_TEXT=file cargo test plain_text -- --nocapture lists what the test words would change in ordinary writing.
    #[test]
    fn plain_text() {
        let Ok(file) = std::env::var("FERNSAY_TEXT") else { return };
        let v: serde_json::Value = serde_json::from_str(include_str!("../../shared/dictionary-cases.json")).unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        let start = std::time::Instant::now();
        for l in text.lines() {
            let got = fix(l, v["terms"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()));
            if got != l {
                println!("- {l}\n+ {got}");
            }
        }
        println!("{} words in {:?}", text.split_whitespace().count(), start.elapsed());
    }
}
