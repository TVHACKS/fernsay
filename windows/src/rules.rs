//! What a rule does more reliably than a small model: leaving out "um", taking the spelling of a name from the text in front of
//! the cursor, and fitting the text in there.
//! android/src/app/fernsay/Rules.java follows the same rules, and shared/rule-cases.json checks both.
use crate::sounds;

/// Where the text goes. All of it is empty when the switch "Use the text nearby" is off or the app does not tell.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Near {
    pub app: String,
    /// "chat", "email", "document", "code" or empty.
    pub kind: String,
    /// The last characters in front of the cursor.
    pub before: String,
}

/// How much of the text in front of the cursor is used.
pub const MOST: usize = 300;

const ENDS: [char; 3] = ['.', '?', '!'];

/// Which app or website this is, from shared/apps.json: its name and kind. `titles` are the parts of a browser window's title.
pub fn known(app: &str, titles: &[&str]) -> Option<(String, String)> {
    static ALL: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| serde_json::from_str(include_str!("../../shared/apps.json")).expect("shared/apps.json"));
    let find = |part: &str| {
        let part = part.trim().to_lowercase();
        let kinds = all.as_object()?;
        kinds.iter().find_map(|(kind, names)| names.as_array()?.iter().filter_map(|n| n.as_str()).find(|n| n.to_lowercase() == part).map(|n| (n.to_string(), kind.clone())))
    };
    std::iter::once(app).chain(titles.iter().copied()).find_map(find)
}

/// Whether most of these words are English, which some of the rules are only made for.
fn english(text: &str) -> bool {
    let words: Vec<&str> = text.split(|c: char| !c.is_alphabetic() && c != '\'' && c != '\u{2019}').filter(|w| !w.is_empty()).collect();
    let known = words.iter().filter(|w| sounds::everyday(w.split(['\'', '\u{2019}']).next().unwrap_or("")) || matches!(**w, "I" | "a")).count();
    !words.is_empty() && known * 10 >= words.len() * 6
}

fn upper(w: &str) -> String {
    let mut c = w.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Leaves out "um", "uh", "you know" between commas and a small word that is said twice ("if, if we").
pub fn unfill(text: &str) -> String {
    const TWICE: &str = " a an and as at be but for if in is it of on or our the then they to we with you ";
    let english = english(text);
    let all: Vec<&str> = text.split_whitespace().collect();
    let core = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let mut out: Vec<String> = Vec::new();
    let (mut found, mut capital, mut skip) = (false, false, false);
    for (i, w) in all.iter().enumerate() {
        if std::mem::take(&mut skip) {
            continue;
        }
        let (me, next) = (core(w), all.get(i + 1).map(|n| core(n)));
        let after = out.last().is_none_or(|p: &String| !p.ends_with(char::is_alphanumeric));
        let filler = match me.as_str() {
            "uh" | "uhh" | "uhm" | "umm" | "erm" | "äh" | "ähm" | "öhm" | "euh" => true,
            "um" => english,
            "er" => english && w.ends_with("r,"),
            _ => false,
        } && (after || next.is_some()); // "how do I stop saying um?"
        // "without, you know, wrecking": both commas belong to it.
        if english && me == "you" && next.as_deref() == Some("know") && all[i + 1].ends_with("know,") && !w.ends_with(',') && out.last().is_some_and(|p| p.ends_with(',')) {
            let last = out.last_mut().expect("checked");
            last.pop();
            (found, skip) = (true, true);
            continue;
        }
        let twice = english && next.as_ref() == Some(&me) && TWICE.contains(&format!(" {me} ")) && !w.ends_with(ENDS);
        if filler || twice {
            found = true;
            capital |= w.starts_with(char::is_uppercase);
            if let (Some(mark), Some(last)) = (w.chars().last().filter(|c| ENDS.contains(c)), out.last_mut().filter(|p| !p.ends_with(ENDS))) {
                *last = format!("{}{mark}", last.trim_end_matches(','));
            }
            continue;
        }
        out.push(if std::mem::take(&mut capital) { upper(w) } else { w.to_string() });
    }
    if found { out.join(" ") } else { text.to_string() }
}

/// The names in the text in front of the cursor: words with a capital that are no ordinary English words, and names from code.
fn names(before: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for w in before.split(|c: char| !c.is_alphanumeric() && !"-_'\u{2019}".contains(c)) {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let w = w.strip_suffix("'s").or(w.strip_suffix("\u{2019}s")).unwrap_or(w);
        let (long, big) = (w.chars().count(), w.chars().filter(|c| c.is_uppercase()).count());
        if (3..=40).contains(&long) && !w.contains(char::is_numeric) && (big > 0 || w.contains('_')) && (big < long || long <= 5) && !sounds::everyday(w) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Spells a name the way the text in front of the cursor does, when it sounds the same.
pub fn spell(text: &str, near: &Near) -> String {
    if !near.before.is_empty() && english(text) { sounds::fix_near(text, &names(&near.before)) } else { text.to_string() }
}

/// Fits the finished text in at the cursor: a capital after a sentence but not inside one, and no period after a short chat message.
pub fn fit(text: &str, near: &Near) -> String {
    let mut out = text.to_string();
    if near.kind == "code" || text.is_empty() {
        return out;
    }
    let first = text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}').next().unwrap_or("");
    let rest_small = !first.chars().skip(1).any(char::is_uppercase);
    let last_line = near.before.rsplit('\n').next().unwrap_or("").trim_end();
    let inside = last_line.ends_with(|c: char| c.is_alphanumeric() || ",;(".contains(c)) && near.before.trim_end().len() >= last_line.len() && !near.before.ends_with('\n');
    let is_i = first == "I" || first.starts_with("I'") || first.starts_with("I\u{2019}");
    if inside && rest_small && !is_i && first.starts_with(char::is_uppercase) && sounds::everyday(first.split(['\'', '\u{2019}']).next().unwrap_or("")) {
        let mut c = text.chars();
        out = c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect());
    } else if !inside && rest_small && first.starts_with(char::is_lowercase) {
        out = upper(text);
    }
    let marks = out.char_indices().filter(|&(i, c)| ENDS.contains(&c) && out[i + 1..].chars().next().is_none_or(char::is_whitespace)).count();
    let last_word = out.split_whitespace().last().unwrap_or("");
    if near.kind == "chat" && out.ends_with('.') && marks == 1 && !out.contains('\n') && last_word.matches('.').count() == 1 {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn near(v: &Value) -> Near {
        let t = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Near { app: t("app"), kind: t("kind"), before: t("before") }
    }

    #[test]
    fn shared_cases() {
        let v: Value = serde_json::from_str(include_str!("../../shared/rule-cases.json")).unwrap();
        let mut wrong = vec![];
        for (rule, cases) in v.as_object().unwrap() {
            for c in cases.as_array().unwrap() {
                let (text, want, at) = (c[0].as_str().unwrap(), c[1].as_str().unwrap(), near(&c[2]));
                let got = match rule.as_str() {
                    "unfill" => unfill(text),
                    "spell" => spell(text, &at),
                    _ => fit(text, &at),
                };
                if got != want {
                    wrong.push(format!("{rule}: {got:?} should be {want:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn knows_apps_and_websites() {
        let is = |app: &str, titles: &[&str]| known(app, titles).map(|k| format!("{} {}", k.0, k.1)).unwrap_or_default();
        assert_eq!(is("slack", &[]), "Slack chat");
        assert_eq!(is("Google Chrome", &["Inbox (3)", "me@example.com", "Gmail"]), "Gmail email");
        assert_eq!(is("Google Chrome", &["Why I left Slack", "A blog"]), "");
    }

    /// For bench/compare.py: applies the app's own rules to the lines of FERNSAY_RULES, so the benchmark measures what ships.
    #[test]
    fn bench() {
        let Ok(file) = std::env::var("FERNSAY_RULES") else { return };
        let mut out = String::new();
        for line in std::fs::read_to_string(&file).unwrap().lines() {
            let v: Value = serde_json::from_str(line).unwrap();
            let (at, text) = (near(&v), v["text"].as_str().unwrap());
            let terms: Vec<&str> = v["terms"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).collect();
            let done = if v["step"] == "before" { crate::cleanup::take_back(&spell(&sounds::fix(&unfill(text), terms.into_iter()), &at)) } else { fit(text, &at) };
            out += &(serde_json::to_string(&done).unwrap() + "\n");
        }
        std::fs::write(file + ".out", out).unwrap();
    }
}
