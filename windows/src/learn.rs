//! Notices when you correct a word that Fernsay wrote. android/src/app/fernsay/Learn.java follows the same rules, and
//! shared/learn-cases.json checks both.
use crate::sounds;

/// Words this near to the change have to be the ones Fernsay wrote.
const NEAR: usize = 3;
const MOST: usize = 3;

struct Word<'a> {
    text: &'a str,
    start: usize,
}

fn words(text: &str) -> Vec<Word<'_>> {
    text.split_whitespace().filter_map(|w| {
        let t = w.trim_matches(|c: char| !c.is_alphanumeric());
        (!t.is_empty()).then(|| Word { text: t, start: t.as_ptr() as usize - text.as_ptr() as usize })
    }).collect()
}

fn same(a: &[Word], b: &[Word]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.text == b.text)
}

/// The spelling you put in place of a word that sounds like it, when it is worth adding to the dictionary.
/// `wrote` is what Fernsay typed, and `now` is what the text field holds.
pub fn learn(wrote: &str, now: &str, listed: &[String]) -> Option<String> {
    let (a, b) = (words(wrote), words(now));
    let mut best: Option<(usize, String)> = None;
    for k in 0..a.len() {
        let before = &a[k.saturating_sub(NEAR)..k];
        for n in 1..=MOST.min(a.len() - k) {
            let after = &a[k + n..(k + n + NEAR).min(a.len())];
            if before.is_empty() && after.is_empty() {
                continue;
            }
            for i in before.len()..b.len() {
                if !same(before, &b[i - before.len()..i]) {
                    continue;
                }
                for m in 1..=MOST.min(b.len() - i) {
                    let end = i + m + after.len();
                    // A change of the last word counts only at the end of the field.
                    if end > b.len() || !same(after, &b[i + m..end]) || after.is_empty() && end != b.len() || best.as_ref().is_some_and(|x| x.0 <= n + m) {
                        continue;
                    }
                    let (old, last) = (&wrote[a[k].start..a[k + n - 1].start + a[k + n - 1].text.len()], &b[i + m - 1]);
                    let new = &now[b[i].start..last.start + last.text.len()];
                    // The same word at either end means the real change is smaller.
                    if a[k].text == b[i].text || a[k + n - 1].text == last.text || !(3..=30).contains(&new.chars().count()) || listed.iter().any(|t| t.to_lowercase() == new.to_lowercase()) {
                        continue;
                    }
                    // With the word in the dictionary, the old text would have come out right.
                    if !sounds::everyday(new) && sounds::fix(old, [new].into_iter()) == new {
                        best = Some((n + m, new.to_string()));
                    }
                }
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_cases() {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../shared/learn-cases.json")).unwrap();
        let listed: Vec<String> = v["listed"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().into()).collect();
        for c in v["cases"].as_array().unwrap() {
            let [wrote, now, want] = [0, 1, 2].map(|i| c[i].as_str().unwrap());
            assert_eq!(super::learn(wrote, now, &listed).unwrap_or_default(), want, "{wrote} -> {now}");
        }
    }
}
