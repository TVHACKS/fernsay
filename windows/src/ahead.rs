//! Long dictations are cleaned a few sentences at a time while you still talk, when the model on this device does the work.
//! android/src/app/fernsay/Ahead.java follows the same rules.

const RATE: usize = 16000;
const BLOCK: usize = RATE / 50;
/// A part is at least this long, so short dictations are never split.
const LEAST: usize = 8 * RATE;
const PAUSE: usize = 30; // blocks: 0.6 s
const WORDS: usize = 20;

/// The middle of the last pause, when there is enough speech before it to clean on its own.
pub fn pause(audio: &[f32]) -> Option<usize> {
    if audio.len() < LEAST + PAUSE * BLOCK {
        return None;
    }
    let (peaks, quiet) = loudness(audio);
    let mut run = 0;
    for i in (LEAST / BLOCK..peaks.len()).rev() {
        run = if peaks[i] <= quiet { run + 1 } else { 0 };
        if run == PAUSE {
            return Some((i + PAUSE / 2) * BLOCK);
        }
    }
    None
}

/// A long recording in pieces of 8 to 25 s, each cut in the quietest 0.2 s. The speech model loses words in longer ones.
pub fn pieces(mut audio: &[f32]) -> Vec<&[f32]> {
    let mut all = vec![];
    while audio.len() > 25 * RATE {
        let peaks: Vec<f32> = audio[..20 * RATE].chunks_exact(BLOCK).map(|b| b.iter().fold(0f32, |m, s| m.max(s.abs()))).collect();
        let near = |i: usize| peaks[i - 5..i + 5].iter().fold(0f32, |m, p| m.max(*p));
        let at = (LEAST / BLOCK..peaks.len() - 5).rev().min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(peaks.len());
        let (piece, rest) = audio.split_at(at * BLOCK);
        all.push(piece);
        audio = rest;
    }
    all.push(audio);
    all
}

fn loudness(audio: &[f32]) -> (Vec<f32>, f32) {
    let peaks: Vec<f32> = audio.chunks_exact(BLOCK).map(|b| b.iter().fold(0f32, |m, s| m.max(s.abs()))).collect();
    let quiet = peaks.iter().fold(0f32, |m, p| m.max(*p)) * 0.08;
    (peaks, quiet)
}

/// Whether there are fewer than 1.5 words for each second of sound. Normal speech has 2 to 5.
pub fn sparse(audio: &[f32], text: &str) -> bool {
    let (peaks, quiet) = loudness(audio);
    text.split_whitespace().count() * 100 < peaks.iter().filter(|p| **p > quiet).count() * 3
}

/// The middle of the longest pause of at least 0.1 s with a second or more on both sides. That is where a piece with another
/// language in it is cut: heard as a whole, the model picks one language and loses what was said in the other.
pub fn split(audio: &[f32]) -> Option<usize> {
    let (peaks, quiet) = loudness(audio);
    let (mut best, mut from) = ((0, 0), 0);
    for (i, p) in peaks.iter().enumerate() {
        if *p > quiet {
            from = i + 1;
        } else if i + 1 - from >= 5.max(best.0 + 1) && from >= 50 && peaks.len() - i > 50 && peaks.get(i + 1).is_none_or(|p| *p > quiet) {
            best = (i + 1 - from, (from + i + 1) / 2);
        }
    }
    (best.0 > 0).then_some(best.1 * BLOCK)
}

/// The phrases of a recording: cut at pauses of 0.3 s or more, a second at least each.
pub fn phrases(audio: &[f32]) -> Vec<&[f32]> {
    let (peaks, quiet) = loudness(audio);
    let (mut all, mut start, mut from) = (vec![], 0, 0);
    for (i, p) in peaks.iter().enumerate() {
        if *p <= quiet && peaks.get(i + 1).is_some_and(|p| *p <= quiet) {
            continue;
        }
        let (to, mid) = (i + usize::from(*p <= quiet), (from + i + usize::from(*p <= quiet)) / 2);
        if to - from >= 15 && mid - start >= 50 && peaks.len() - mid >= 50 {
            all.push(&audio[start * BLOCK..mid * BLOCK]);
            start = mid;
        }
        from = i + 1;
    }
    all.push(&audio[start * BLOCK..]);
    all
}

/// Whether these words are whole sentences and enough of them.
pub fn whole(text: &str) -> bool {
    text.ends_with(['.', '?', '!']) && text.split_whitespace().count() >= WORDS
}

/// Whether the words take back something said just before, so the two belong together.
pub fn corrects(text: &str) -> bool {
    let start: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words: Vec<&str> = start.split_whitespace().take(2).collect();
    matches!(words[..], ["no" | "wait" | "sorry" | "actually" | "scratch" | "rather", ..] | ["nevermind", ..] | ["never", "mind"] | ["i", "mean"] | ["let", "me"] | ["or", "rather"] | ["make" | "delete" | "forget" | "strike" | "take", "that"])
}

/// Puts two cleaned parts together. A list keeps its own lines.
pub fn join(a: &str, b: &str) -> String {
    let item = |l: Option<&str>| l.is_some_and(|l| l.starts_with("- ") || l.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())));
    let gap = if a.is_empty() || b.is_empty() { "" } else if item(a.lines().last()) || item(b.lines().next()) { "\n" } else { " " };
    format!("{a}{gap}{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_in_the_last_long_pause() {
        let said = |s: f32| vec![0.5; (s * RATE as f32) as usize];
        let hush = |s: f32| vec![0.01; (s * RATE as f32) as usize];
        assert_eq!(pause(&[said(5.0), hush(2.0)].concat()), None);
        assert_eq!(pause(&[said(9.0), hush(0.3), said(3.0)].concat()), None);
        let at = pause(&[said(9.0), hush(1.0), said(2.0), hush(1.0), said(1.0)].concat()).unwrap() as f32 / RATE as f32;
        assert!((12.0..13.0).contains(&at), "{at}");
        assert_eq!(pause(&[]), None);
    }

    #[test]
    fn long_recordings_are_cut_where_it_is_quiet() {
        let loud = |s: usize| vec![0.5; s * RATE];
        let lengths = |a: &[f32]| pieces(a).iter().map(|p| p.len() as f32 / RATE as f32).collect::<Vec<_>>();
        assert_eq!(lengths(&loud(25)), [25.0]);
        assert_eq!(lengths(&[]), [0.0]);
        let cut = lengths(&[loud(12), vec![0.01; RATE], loud(20)].concat());
        assert!(cut.len() == 2 && (12.0..13.0).contains(&cut[0]) && cut[0] + cut[1] == 33.0, "{cut:?}");
        assert!(lengths(&loud(70)).iter().all(|s| (5.0..=25.0).contains(s)));
    }

    #[test]
    fn mixed_languages_are_cut_at_the_longest_pause() {
        let loud = |s: f32| vec![0.5; (s * RATE as f32) as usize];
        let hush = |s: f32| vec![0.01; (s * RATE as f32) as usize];
        let at = |a: &[Vec<f32>]| split(&a.concat()).map(|n| (n as f32 / RATE as f32 * 100.0).round() as i32);
        assert_eq!(at(&[loud(2.0), hush(0.2), loud(2.0), hush(0.4), loud(2.0)]), Some(440));
        assert_eq!(at(&[loud(2.0), hush(0.2), loud(2.0), hush(0.4), loud(0.5)]), Some(210));
        assert_eq!(at(&[loud(2.0), hush(0.08), loud(2.0)]), None);
        assert_eq!(at(&[hush(2.0), loud(2.0), hush(2.0)]), None);
        assert_eq!(split(&[]), None);
        let lengths = |a: &[Vec<f32>]| phrases(&a.concat()).iter().map(|p| (p.len() as f32 / RATE as f32 * 100.0).round() as i32).collect::<Vec<_>>();
        assert_eq!(lengths(&[loud(2.0), hush(0.4), loud(2.0), hush(0.2), loud(2.0), hush(0.6), loud(1.0)]), [220, 470, 130]);
        assert_eq!(lengths(&[loud(0.5), hush(0.4), loud(2.0), hush(0.4), loud(0.5)]), [380]);
        assert_eq!(lengths(&[]), [0]);
        let ten = [loud(10.0), hush(5.0)].concat();
        assert!(sparse(&ten, &"word ".repeat(14)) && !sparse(&ten, &"word ".repeat(16)) && !sparse(&[], ""));
    }

    #[test]
    fn parts_go_back_together() {
        assert!(whole(&("word ".repeat(19) + "end.")) && !whole(&"word ".repeat(30)) && !whole("Short one."));
        assert!(corrects("No, wait. On Tuesday.") && corrects("I mean three") && corrects("Scratch that."));
        assert!(!corrects("Now we go") && !corrects("I meant it") && !corrects(""));
        assert_eq!((join("A.", "B."), join("", "B."), join("A.", "")), ("A. B.".into(), "B.".into(), "A.".into()));
        assert_eq!(join("We need:\n- Tape", "Then we go."), "We need:\n- Tape\nThen we go.");
        assert_eq!(join("Do this.", "1. Open it."), "Do this.\n1. Open it.");
        assert_eq!(join("I agree.", "Dr. Lee is in."), "I agree. Dr. Lee is in.");
    }
}
