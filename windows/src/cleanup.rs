//! Dictionary fixes, and tidying by the server's model or the one on this device.
use crate::{net::{ask, bad, Place}, rules::{self, Near}, sounds, store::Settings};
use serde_json::{json, Value};
use std::{collections::HashMap, io::{ErrorKind, Result}, net::SocketAddr, sync::{mpsc, Mutex, PoisonError}, time::{Duration, Instant}};

/// A word the speaker uses, and optionally what it gets misheard as.
pub struct Term {
    pub word: String,
    pub heard: Option<String>,
}

/// Writes the dictionary's words where something sounds like them. Older entries may also hold a misheard form to replace.
pub fn fix_terms(text: &str, terms: &[Term]) -> String {
    let mut out = text.to_string();
    for t in terms {
        let Some(heard) = t.heard.as_deref().map(str::trim).filter(|h| !h.is_empty()) else { continue };
        let mut done = String::new();
        let mut rest = out.as_str();
        let mut before: Option<char> = None;
        while let Some(c) = rest.chars().next() {
            let starts = !before.is_some_and(char::is_alphanumeric);
            match starts.then(|| match_len(rest, heard)).flatten() {
                Some(n) => {
                    done.push_str(&t.word);
                    before = rest[..n].chars().last();
                    rest = &rest[n..];
                }
                None => {
                    done.push(c);
                    before = Some(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
        out = done;
    }
    sounds::fix(&out, terms.iter().map(|t| t.word.as_str()))
}

/// What the rules can do before the model reads it: no "um", the dictionary's words, and the names from the text nearby.
pub fn prepare(raw: &str, set: &Settings, near: &Near) -> String {
    if set.text("source") == "off" {
        return fix_terms(raw, &set.terms);
    }
    rules::spell(&fix_terms(&rules::unfill(raw), &set.terms), near)
}

/// Length of `heard` at the start of `text` when it ends on a word boundary.
fn match_len(text: &str, heard: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for h in heard.chars() {
        let (_, c) = chars.next()?;
        if !c.to_lowercase().eq(h.to_lowercase()) {
            return None;
        }
    }
    match chars.next() {
        Some((_, c)) if c.is_alphanumeric() => None,
        Some((i, _)) => Some(i),
        None => Some(text.len()),
    }
}

/// Ways to say that the sentence before does not count, and whether they mean everything before.
const UNDO: [(&str, bool); 9] = [("scratch that last part", false), ("scratch that last sentence", false), ("scratch the last part", false), ("scratch the last sentence", false),
    ("scratch all of that", true), ("scratch all that", true), ("scratch everything", true), ("scratch that", false), ("strike that", false)];

fn sentences(text: &str) -> Vec<&str> {
    let (mut out, mut from) = (Vec::new(), 0);
    for (i, _) in text.match_indices(['.', '?', '!']) {
        let rest = &text[i + 1..];
        let next = rest.trim_start();
        let short = ["dr", "mr", "mrs", "ms", "st", "vs"].iter().any(|a| text[from..i].rsplit(' ').next().is_some_and(|w| w.eq_ignore_ascii_case(a)));
        if next.len() < rest.len() && !short {
            out.push(text[from..=i].trim());
            from = i + 1;
        }
    }
    out.push(text[from..].trim());
    out.retain(|s| !s.is_empty());
    out
}

/// What follows "scratch that" in a sentence that starts with it, and whether it takes back everything.
fn undo(mut s: &str) -> Option<(&str, bool)> {
    let after = |s: &'_ str, p: &str| s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p));
    while let Some(w) = ["no", "oh", "ok", "okay", "wait", "sorry", "actually"].iter().find(|w| after(s, w) && s[w.len()..].starts_with([' ', ','])) {
        s = s[w.len()..].trim_start_matches([' ', ',']);
    }
    let (p, all) = UNDO.iter().find(|(p, _)| after(s, p) && !s[p.len()..].starts_with(|c: char| c.is_alphanumeric() || c == ' ' || c == '\''))?;
    Some((s[p.len()..].trim_start_matches(['.', ',', '!', '?', ';', ':', ' ']), *all))
}

/// Deletes what "Scratch that" at the start of a sentence takes back. Everything less clear is up to the model.
/// android/src/app/fernsay/Tidy.java follows the same rules, and shared/undo-cases.json checks both.
pub fn take_back(text: &str) -> String {
    let all = sentences(text);
    if !all.iter().any(|s| undo(s).is_some()) {
        return text.to_string();
    }
    let mut kept: Vec<String> = Vec::new();
    for s in all {
        let Some((rest, every)) = undo(s) else {
            kept.push(s.to_string());
            continue;
        };
        kept.truncate(if every { 0 } else { kept.len().saturating_sub(1) });
        let mut letters = rest.chars();
        if let Some(first) = letters.next() {
            kept.push(first.to_uppercase().chain(letters).collect());
        }
    }
    kept.join(" ")
}

/// The model server on this device.
#[derive(Clone)]
pub struct Local {
    pub addr: SocketAddr,
    pub key: String,
    /// Whether its model is a Muesli model, which was trained on a prompt of its own.
    pub muesli: bool,
}

/// Runs while you talk: true when the server's model answers. If not, it gets the model on this device ready. That model also reads
/// the text nearby then, so it only has to read the dictation later.
pub fn scout(set: &Settings, backup: Option<&Local>, near: &Near) -> bool {
    let server = matches!(set.text("source"), "auto" | "server") && knock(set).unwrap_or(false);
    if !server {
        let _ = backup.map(|b| local(set, b, "hello there", near));
    }
    server
}

/// The finished text and where it was tidied: the server when `server` is true, else this device, else as spoken.
pub fn tidy(set: &Settings, backup: Option<&Local>, heard: &str, near: &Near, server: bool) -> (String, &'static str) {
    if heard.trim().is_empty() {
        return (String::new(), "as spoken");
    }
    if let Some(t) = server.then(|| remote(set, heard, near, wait(set, heard)).ok()).flatten() {
        return (t, "server");
    }
    match backup.and_then(|b| local(set, b, heard, near).ok()) {
        Some(t) => (t, "this device"),
        None => (heard.to_string(), "as spoken"),
    }
}

/// Whether the server at the address is Fernsay's own program, and not a model server.
fn own(set: &Settings) -> bool {
    set.text("api") == "fernsay"
}

/// How long the server may take for this text. Fernsay's own program gives up after 1.5 s plus 1 s per 80 words itself,
/// and may wait 0.5 s for its turn. Other servers can be slower than the machine it was made for.
fn wait(set: &Settings, text: &str) -> Duration {
    let words = text.split_whitespace().count() as u64;
    Duration::from_millis(set.num("server_wait") * 100 + 1000 * words / if own(set) { 80 } else { 20 })
}

fn place(set: &Settings) -> Result<Place> {
    if set.text("gateway").trim().is_empty() {
        return Err(bad("no address"));
    }
    Place::new(set.text("gateway"), own(set))
}

/// The whole prompt, to load the model and warm it up. One token is enough: small models chat when they get a greeting.
fn hello(set: &Settings) -> Value {
    let mut body = prompt(set, "hello there", &Near::default());
    body["max_tokens"] = 1.into();
    body
}

/// Asks the server for a sign of life.
fn knock(set: &Settings) -> Result<bool> {
    /// The servers that are still loading their model.
    static WAKING: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let limit = wait(set, "");
    if own(set) {
        return remote(set, "hello there", &Near::default(), limit).map(|_| true);
    }
    let (at, key, model) = (place(set)?, set.text("token").to_string(), set.text("server_model").to_string());
    if !at.home {
        // Services charge for each word, so they get one instead of the whole prompt.
        return chat(&at, &key, &model, json!({"max_tokens": 1, "messages": [{"role": "user", "content": "Hi"}]}), limit).map(|_| true);
    }
    // At home the whole prompt gets the model loaded and warm. Some servers stop loading when the app hangs up, so this
    // request goes on by itself when it takes longer, and this device does the cleanup until it is through.
    let name = format!("{at:?} {model}");
    let waking = || WAKING.lock().unwrap_or_else(PoisonError::into_inner);
    if waking().contains(&name) {
        return Ok(false);
    }
    waking().push(name.clone());
    let body = hello(set);
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(chat(&at, &key, &model, body, Duration::from_secs(180)).is_ok());
        waking().retain(|n| *n != name);
    });
    Ok(told.recv_timeout(limit).unwrap_or(false))
}

/// The names of the models that the server has.
pub fn models(set: &Settings) -> Result<Vec<String>> {
    if own(set) {
        return Ok(vec![]);
    }
    let v = ask(&place(set)?, "/models", set.text("token"), None, Duration::from_secs(10))?;
    let all = v["data"].as_array().ok_or_else(|| bad("no models"))?;
    Ok(all.iter().filter_map(|m| m["id"].as_str()).map(str::to_string).collect())
}

/// What the "Test" button says about the server. `models` is what the function of that name gave.
pub fn test(set: &Settings, models: &Result<Vec<String>>) -> String {
    let began = Instant::now();
    let limit = Duration::from_secs(if own(set) { 5 } else { 90 });
    let at = match (place(set), models) {
        (Err(e), _) => return trouble(&e, own(set)),
        // Not every server has a list, and one that is not there has no model either.
        (_, Err(e)) if !e.to_string().starts_with("status 4") => return trouble(e, own(set)),
        (_, Err(e)) if ["status 401", "status 403"].iter().any(|s| e.to_string().starts_with(s)) => return trouble(e, own(set)),
        (_, Ok(all)) if all.is_empty() && !own(set) => return "Connected, but this server has no model yet.".into(),
        (_, Ok(all)) if !all.is_empty() && !all.iter().any(|m| m == set.text("server_model")) => return "Connected. Now choose a model.".into(),
        (Ok(at), _) => at,
    };
    let up = if own(set) { remote(set, "hello there", &Near::default(), limit) } else { chat(&at, set.text("token"), set.text("server_model"), hello(set), limit) };
    if let Err(e) = up {
        return trouble(&e, own(set));
    }
    // The first answer can include loading the model.
    let first = began.elapsed();
    let again = Instant::now();
    let text = "um so I think we should meet at three no wait at four tomorrow";
    if let Err(e) = remote(set, text, &Near::default(), limit) {
        return trouble(&e, own(set));
    }
    let (took, most) = (again.elapsed(), wait(set, text));
    let mut said = format!("Connected. It answered in {} ms.", took.as_millis());
    if took > most {
        said = format!("Connected, but it took {:.1} s to answer. Fernsay waits {:.1} s, so this device will do the cleanup. Try a smaller model, or raise \"Wait for the server at most\" under Advanced.", took.as_secs_f32(), most.as_secs_f32());
    } else if first > most * 2 {
        said += &format!(" Loading the model took {} s. While it loads, this device does the cleanup.", first.as_secs().max(1));
    }
    if !at.home {
        said += " The text you dictate goes to this service.";
    }
    said
}

/// An error in words that help.
fn trouble(e: &std::io::Error, own: bool) -> String {
    let (why, looks) = (e.to_string(), if own { "192.168.1.20:8770" } else { "192.168.1.20:11434 or https://example.com/v1" });
    let status = why.strip_prefix("status ").map(|s| s.split_once(' ').unwrap_or((s, "")));
    match (status, why.as_str()) {
        (_, "no address") => "Type the server's address first.".into(),
        (_, "address") => format!("This address does not work. It should look like {looks}."),
        (_, "not safe") => "This address is outside your home network, so it has to start with https://. Otherwise others could read your text and key on the way.".into(),
        (_, "key") => "The key has characters in it that no key has. Copy it again.".into(),
        (_, "wordy") => "Connected, but this model wrote far too much for one sentence. Choose another one: models that think first and very small models often do not work.".into(),
        (Some(("401" | "403", _)), _) => "The server is there, but the key or password is wrong or missing.".into(),
        (Some(("503", _)), _) => "Connected, but its model is busy or not loaded. Until it is back, this device does the cleanup.".into(),
        (Some(("402" | "429", said)), _) => format!("The service refused: too many requests, or no credit left. {said}"),
        (Some((code, "")), _) => format!("Something else answered at this address (status {code})."),
        (Some((code, said)), _) => format!("The server refused (status {code}): {said}"),
        _ if e.kind() == ErrorKind::InvalidData => format!("Something else answered at this address ({why})."),
        _ => "No answer. Check the address, that the server is running, and that this device is on the same network or VPN.".into(),
    }
}

/// Has the server tidy the transcript. Any error means: use the model on this device.
fn remote(set: &Settings, text: &str, near: &Near, limit: Duration) -> Result<String> {
    let at = place(set)?;
    if !own(set) {
        return checked(set, text, near, chat(&at, set.text("token"), set.text("server_model"), prompt(set, text, near), limit)?);
    }
    let mut body = json!({"text": text, "terms": words(set)});
    if !set.text("system").trim().is_empty() {
        body["system"] = set.text("system").into();
    }
    if *near != Near::default() {
        body["near"] = json!({"app": near.app, "kind": near.kind, "before": near.before});
    }
    if set.num("keep") != 70 {
        body["keep"] = set.num("keep").into();
    }
    let v = ask(&at, "/v1/clean", set.text("token"), Some(&body), limit)?;
    v["text"].as_str().map(str::to_string).ok_or_else(|| bad("no text"))
}

/// Tidies with the model server on this device.
pub fn local(set: &Settings, at: &Local, text: &str, near: &Near) -> Result<String> {
    let limit = Duration::from_secs(set.num("device_wait"));
    let ask = if at.muesli { muesli(set, text, near) } else { prompt(set, text, near) };
    checked(set, text, near, chat(&Place::here(at.addr), &at.key, "", ask, limit)?)
}

/// The prompt that the Muesli models were trained on: all of it in one message, without examples.
fn muesli(set: &Settings, text: &str, near: &Near) -> Value {
    let mine = set.text("system");
    let rules = if mine.trim().is_empty() { told()["muesli"].as_str().unwrap_or("") } else { mine };
    let seen = [near.before.trim(), &words(set).join(", ")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n");
    let mut at = String::new();
    if !(near.app.is_empty() && seen.is_empty()) {
        let seen = if seen.is_empty() { seen } else { format!("OCR screen text: {seen}\n") };
        let inner: String = format!("App: {}\n{seen}", if near.app.is_empty() { "Unknown" } else { &near.app }).chars().take(1200).collect();
        at = format!("<APP-CONTEXT>\n{inner}</APP-CONTEXT>\n\n");
    }
    json!({"max_tokens": 200 + 3 * text.split_whitespace().count(), "messages": [{"role": "user", "content": format!("{rules}\n\n{at}{text}")}]})
}

fn words(set: &Settings) -> Vec<&str> {
    set.terms.iter().map(|t| t.word.as_str()).filter(|w| w.chars().count() <= 60).take(200).collect()
}

fn told() -> &'static Value {
    static ALL: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../../server/prompt.json")).expect("server/prompt.json"))
}

/// The instructions, the examples and the transcript.
fn prompt(set: &Settings, text: &str, near: &Near) -> Value {
    let (p, words, mine) = (told(), words(set), set.text("system"));
    let mut system = if mine.trim().is_empty() { p["system"].as_str().unwrap_or("") } else { mine }.to_string();
    if !words.is_empty() {
        system += p["terms"].as_str().unwrap_or("");
        system += &words.join(", ");
    }
    let user = |t: &str, app: &str, kind: &str, before: &str| {
        let app = if app.is_empty() { String::new() } else { format!("<app>{app} ({})</app>\n", if kind.is_empty() { "other" } else { kind }) };
        let before = if before.trim().is_empty() { String::new() } else { format!("<before>{before}</before>\n") };
        json!({"role": "user", "content": format!("{app}{before}<dictation>{t}</dictation>")})
    };
    let mut messages = vec![json!({"role": "system", "content": system})];
    for s in p["shots"].as_array().into_iter().flatten() {
        let at = |k: &str| s[2][k].as_str().unwrap_or("");
        messages.push(user(s[0].as_str().unwrap_or(""), at("app"), at("kind"), at("before")));
        messages.push(json!({"role": "assistant", "content": s[1]}));
    }
    messages.push(user(text, &near.app, &near.kind, &near.before));
    json!({"max_tokens": 200 + 3 * text.split_whitespace().count(), "messages": messages})
}

/// What a request may do without, in the order it is left out when a server rejects it. The first two switch thinking off.
const EXTRAS: [&[&str]; 3] = [&["reasoning_effort"], &["chat_template_kwargs"], &["temperature", "max_tokens"]];

/// Asks a model, by the OpenAI standard that most servers follow. Empty when the model wrote nothing.
fn chat(at: &Place, key: &str, model: &str, mut body: Value, limit: Duration) -> Result<String> {
    /// How many of the extras each server and model did not take.
    static LEFT_OUT: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    let until = Instant::now() + limit;
    let known = |f: &mut dyn FnMut(&mut HashMap<String, usize>)| f(LEFT_OUT.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default());
    let name = format!("{}:{}{} {model}", at.host, at.port, at.path);
    let one = body["max_tokens"] == 1;
    body["temperature"] = 0.into();
    body["reasoning_effort"] = "none".into();
    body["chat_template_kwargs"] = json!({"enable_thinking": false});
    if !model.is_empty() {
        body["model"] = model.into();
    }
    let mut less = 0;
    known(&mut |all| less = all.get(&name).copied().unwrap_or(0));
    let v = loop {
        for extra in EXTRAS[..less].iter().copied().flatten() {
            body.as_object_mut().map(|b| b.remove(*extra));
        }
        let left = until.checked_duration_since(Instant::now()).ok_or(ErrorKind::TimedOut)?;
        match ask(at, "/chat/completions", key, Some(&body), left) {
            Err(e) if less < EXTRAS.len() && ["status 400", "status 422"].iter().any(|s| e.to_string().starts_with(s)) => less += 1,
            other => break other?,
        }
    };
    known(&mut |all| {
        all.insert(name.clone(), less);
    });
    let choice = &v["choices"][0];
    if one && choice.is_object() {
        return Ok(String::new());
    }
    if choice["finish_reason"] == "length" {
        return Err(bad("wordy"));
    }
    let out = choice["message"]["content"].as_str().ok_or_else(|| bad("no text"))?;
    // Some servers put what the model thought in front of its answer.
    match out.rsplit_once("</think>") {
        Some((_, answer)) => Ok(answer.trim().to_string()),
        None if out.trim_start().starts_with("<think>") => Err(bad("wordy")),
        None => Ok(out.trim().to_string()),
    }
}

/// The model's text, or the transcript itself when the model strayed from it.
fn checked(set: &Settings, text: &str, near: &Near, out: String) -> Result<String> {
    Ok(if faithful(text, &out, &words(set), &near.before, told(), set.num("keep") as usize) { out } else { text.to_string() })
}

/// Same rule as `faithful` in server/cleanup.py: false when the model answered, invented or dropped text. Names may come from the text
/// in front of the cursor, but not whole phrases.
fn faithful(raw: &str, out: &str, terms: &[&str], before: &str, prompt: &Value, keep: usize) -> bool {
    let words = |t: &str| -> Vec<String> {
        let t = t.to_lowercase().replace(['\'', '\u{2019}', '\u{2bc}'], "");
        t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (said, near, typed) = (words(raw), words(before), words(out));
    if typed.windows(4).any(|four| near.windows(4).any(|n| n == four) && !said.windows(4).any(|s| s == four)) {
        return false;
    }
    let extra = words(&terms.join(" "));
    let number = |w: &String| w.chars().all(char::is_numeric) || prompt["numbers"].as_array().is_some_and(|n| n.iter().any(|x| x == w));
    let heard = format!(" {} ", said.join(" "));
    let undo = || prompt["undo"].as_array().into_iter().flatten().map(|u| format!(" {} ", u.as_str().unwrap_or("-")));
    if typed.is_empty() {
        return undo().any(|u| heard.ends_with(&u)); // nothing is left after "scratch that"
    }
    let typed: Vec<String> = typed.into_iter().filter(|w| !number(w)).collect();
    if typed.is_empty() || (said.len() > 30 && typed.len() * 2 < said.len() && !undo().any(|u| heard.contains(&u))) {
        return false;
    }
    typed.iter().filter(|w| said.contains(w) || extra.contains(w) || near.contains(w)).count() * 100 >= typed.len() * keep
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener};

    fn term(word: &str, heard: &str) -> Term {
        Term { word: word.into(), heard: (!heard.is_empty()).then(|| heard.into()) }
    }

    #[test]
    fn fixes_whole_words_only() {
        let t = [term("SolidCraft", "solid kraft"), term("Bailey", "bay lee"), term("K2", "")];
        assert_eq!(fix_terms("Open Solid Kraft, then call Bay Lee.", &t), "Open SolidCraft, then call Bailey.");
        assert_eq!(fix_terms("one dollar, not one dollars", &[term("$1", "one dollar")]), "$1, not one dollars");
        assert_eq!(fix_terms("é solid kraft é", &t), "é SolidCraft é");
        assert_eq!(fix_terms("", &t), "");
    }

    #[test]
    fn scratch_that_takes_back_the_sentence_before() {
        let cases: Vec<(String, String)> = serde_json::from_str(include_str!("../../shared/undo-cases.json")).unwrap();
        for (said, left) in cases {
            assert_eq!(take_back(&said), left, "{said}");
        }
    }

    #[test]
    fn the_guard_judges_like_the_server() {
        let cases: Vec<(String, String, String, bool)> = serde_json::from_str(include_str!("../../shared/guard-cases.json")).unwrap();
        for (raw, out, before, ok) in cases {
            assert_eq!(faithful(&raw, &out, &[], &before, told(), 70), ok, "{raw}: {out}");
        }
    }

    #[test]
    fn the_app_and_the_text_nearby_go_along() {
        let near = Near { app: "Outlook".into(), kind: "email".into(), before: "From: Siobhan".into() };
        let (a, asked) = server(vec![said("Thanks Siobhan."), reply(200, r#"{"text":"Thanks Siobhan."}"#)]);
        assert_eq!(remote(&any(a, "m"), "thanks shivon", &near, SOON).unwrap(), "Thanks Siobhan.");
        assert_eq!(remote(&set(&a.to_string()), "thanks shivon", &near, SOON).unwrap(), "Thanks Siobhan.");
        let body = |r: String| serde_json::from_str::<Value>(r.split_once("\r\n\r\n").unwrap().1).unwrap();
        let first = body(asked.recv().unwrap());
        assert_eq!(first["messages"].as_array().unwrap().last().unwrap()["content"], "<app>Outlook (email)</app>\n<before>From: Siobhan</before>\n<dictation>thanks shivon</dictation>");
        assert_eq!(body(asked.recv().unwrap())["near"]["before"], "From: Siobhan");
    }

    /// Answers one request after the other, each with the next reply, and hands on what it was asked.
    fn server(replies: Vec<String>) -> (SocketAddr, mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (tell, asked) = mpsc::channel();
        std::thread::spawn(move || {
            for reply in replies {
                let (mut s, _) = l.accept().unwrap();
                let (mut b, mut got) = ([0u8; 4096], Vec::new());
                while let Ok(n @ 1..) = s.read(&mut b) {
                    got.extend_from_slice(&b[..n]);
                    let t = String::from_utf8_lossy(&got);
                    let size = t.split_once("Content-Length: ").map_or(Some(0), |(_, r)| r.split("\r\n").next()?.parse::<usize>().ok());
                    if got.windows(4).position(|w| w == b"\r\n\r\n").zip(size).is_some_and(|(head, size)| got.len() >= head + 4 + size) {
                        break;
                    }
                }
                let _ = tell.send(String::from_utf8_lossy(&got).to_string());
                let _ = s.write_all(reply.as_bytes());
            }
        });
        (addr, asked)
    }

    fn serve(reply: &str) -> SocketAddr {
        server(vec![reply.to_string()]).0
    }

    fn reply(status: u16, body: &str) -> String {
        format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    fn said(text: &str) -> String {
        reply(200, &json!({"choices": [{"finish_reason": "stop", "message": {"content": text}}]}).to_string())
    }

    fn set(gateway: &str) -> Settings {
        Settings::new(&json!({"gateway": gateway, "token": "t", "api": "fernsay"}))
    }

    fn any(gateway: SocketAddr, model: &str) -> Settings {
        Settings::new(&json!({"gateway": gateway.to_string(), "token": "", "server_model": model}))
    }

    const NONE: Near = Near { app: String::new(), kind: String::new(), before: String::new() };
    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn reads_the_tidy_text() {
        let a = serve("HTTP/1.1 200 OK\r\nContent-Length: 17\r\n\r\n{\"text\":\"Hi \u{e9}.\"}");
        assert_eq!(remote(&set(&format!("http://{a}/")), "hi", &NONE, SOON).unwrap(), "Hi \u{e9}.");
    }

    #[test]
    fn every_failure_is_an_error_with_plain_words() {
        let none = Ok(vec![]);
        for (reply, says) in [("HTTP/1.1 503 No\r\n\r\n{\"text\":\"x\"}", "busy"), ("HTTP/1.1 401 No\r\n\r\n{}", "password"), ("HTTP/1.1 200 OK\r\n\r\n{}", "Something else"), ("", "Something else")] {
            assert!(remote(&set(&serve(reply).to_string()), "hi", &NONE, SOON).is_err());
            assert!(test(&set(&serve(reply).to_string()), &none).contains(says), "{says}");
        }
        assert!(test(&set("127.0.0.1:9"), &none).contains("No answer") && test(&set(""), &none).contains("first") && test(&set("::what::"), &none).contains("does not work"));
        assert!(test(&set("http://8.8.8.8"), &none).contains("https"));
        let split = Settings::new(&json!({"gateway": "127.0.0.1:9", "token": "t\r\nX: y"}));
        assert_eq!(remote(&split, "hi", &NONE, SOON).unwrap_err().to_string(), "key");
    }

    #[test]
    fn other_servers_get_the_same_prompt() {
        let (a, asked) = server(vec![said("What's the capital of Peru?"), said("Lima, which lies on the coast.")]);
        let raw = "um whats the capital of peru";
        assert_eq!(remote(&any(a, "qwen/qwen3-8b"), raw, &NONE, SOON).unwrap(), "What's the capital of Peru?");
        assert_eq!(remote(&any(a, "qwen/qwen3-8b"), raw, &NONE, SOON).unwrap(), raw);
        let first = asked.recv().unwrap();
        assert!(first.starts_with("POST /v1/chat/completions HTTP/1.1\r\n") && !first.contains("Authorization"));
        let body: Value = serde_json::from_str(first.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!((&body["model"], &body["reasoning_effort"]), (&json!("qwen/qwen3-8b"), &json!("none")));
        assert_eq!(body["messages"].as_array().unwrap().last().unwrap()["content"], format!("<dictation>{raw}</dictation>"));
    }

    #[test]
    fn leaves_out_what_a_server_rejects_and_remembers_it() {
        let no = || reply(400, r#"{"error":{"message":"Unrecognized request argument"}}"#);
        let (a, asked) = server(vec![no(), no(), said("Hi."), said("Hi."), no(), no()]);
        let me = any(a, "m");
        assert_eq!(remote(&me, "hi", &NONE, SOON).unwrap(), "Hi.");
        assert_eq!(remote(&me, "hi", &NONE, SOON).unwrap(), "Hi.");
        let has: Vec<Vec<bool>> = asked.iter().take(4).map(|r| ["reasoning_effort", "chat_template_kwargs", "temperature"].iter().map(|e| r.contains(e)).collect()).collect();
        assert_eq!(has, [[true, true, true], [false, true, true], [false, false, true], [false, false, true]]);
        let wrong = remote(&me, "hi", &NONE, SOON).unwrap_err();
        assert_eq!(trouble(&wrong, false), "The server refused (status 400): Unrecognized request argument");
    }

    #[test]
    fn thoughts_are_not_text() {
        for (wrote, left) in [("<think>\nHe says hi.\n</think>\n\nHi.", Some("Hi.")), ("He says hi.</think>Hi.", Some("Hi.")), ("<think>He says", None)] {
            assert_eq!(remote(&any(serve(&said(wrote)), ""), "hi", &NONE, SOON).ok().as_deref(), left);
        }
    }

    #[test]
    fn lists_the_models_and_says_what_to_do() {
        let list = |ids: &[&str]| reply(200, &json!({"data": ids.iter().map(|i| json!({"id": i})).collect::<Vec<_>>()}).to_string());
        let try_it = |replies: Vec<String>, model: &str| {
            let me = any(server(replies).0, model);
            let all = models(&me);
            test(&me, &all)
        };
        assert!(try_it(vec![list(&["a", "b"])], "").contains("choose a model"));
        assert!(try_it(vec![list(&["a", "b"])], "of another server").contains("choose a model"));
        assert!(try_it(vec![list(&[])], "").contains("no model yet"));
        assert!(try_it(vec![list(&["a", "b"]), said("Hello there."), said("Hello there, how are you?")], "b").starts_with("Connected. It answered in"));
        assert!(try_it(vec![reply(404, ""), said("Hello there."), said("Hello there, how are you?")], "b").starts_with("Connected. It answered in"));
        assert!(try_it(vec![reply(401, "{}")], "b").contains("key or password"));
        assert!(try_it(vec![list(&["a", "b"]), reply(404, r#"{"error":"model 'b' not found"}"#)], "b").contains("model 'b' not found"));
        assert_eq!(models(&any(serve(&list(&["a", "x/b"])), "")).unwrap(), ["a", "x/b"]);
    }

    #[test]
    fn a_server_that_is_loading_is_left_to_it() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let me = Settings::new(&json!({"gateway": l.local_addr().unwrap().to_string(), "server_wait": 10}));
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_millis(1300));
            l.set_nonblocking(true).unwrap();
            let _ = tell.send(l.accept().is_err()); // no second request while it loads
            let mut b = [0u8; 65536];
            let _ = s.read(&mut b);
            let _ = tell.send(s.write_all(said("Hello there.").as_bytes()).is_ok()); // the app has not hung up
        });
        assert!(!scout(&me, None, &NONE) && !scout(&me, None, &NONE));
        assert!(told.recv().unwrap() && told.recv().unwrap());
    }

    #[test]
    fn backup_keeps_the_spoken_words_when_the_model_answers() {
        let good = "HTTP/1.1 200 OK\r\n\r\n{\"choices\":[{\"finish_reason\":\"stop\",\"message\":{\"content\":\" What's the capital of Peru?\"}}]}";
        let answer = "HTTP/1.1 200 OK\r\n\r\n{\"choices\":[{\"finish_reason\":\"stop\",\"message\":{\"content\":\"Lima, which lies on the coast.\"}}]}";
        let cut = "HTTP/1.1 200 OK\r\n\r\n{\"choices\":[{\"finish_reason\":\"length\",\"message\":{\"content\":\"What's the\"}}]}";
        let said = "um whats the capital of peru";
        assert_eq!(local(&set(""), &here(good), said, &NONE).unwrap(), "What's the capital of Peru?");
        assert_eq!(local(&set(""), &here(answer), said, &NONE).unwrap(), said);
        assert!(local(&set(""), &here(cut), said, &NONE).is_err());
    }

    fn here(reply: &'static str) -> Local {
        Local { addr: serve(reply), key: "k".into(), muesli: false }
    }

    #[test]
    fn muesli_gets_the_prompt_it_was_trained_on() {
        let said = |near: &Near, terms: Value| muesli(&Settings::new(&json!({"terms": terms})), "um hi", near)["messages"][0]["content"].as_str().unwrap().split_once("phrasing.").unwrap().1.to_string();
        assert_eq!(said(&NONE, json!([])), "\n\num hi");
        let near = Near { app: "Slack".into(), kind: "chat".into(), before: "Ask Siobhan. ".into() };
        assert_eq!(said(&near, json!([{"word": "Fernsay"}])), "\n\n<APP-CONTEXT>\nApp: Slack\nOCR screen text: Ask Siobhan.\nFernsay\n</APP-CONTEXT>\n\num hi");
        assert_eq!(said(&NONE, json!([{"word": "Fernsay"}])), "\n\n<APP-CONTEXT>\nApp: Unknown\nOCR screen text: Fernsay\n</APP-CONTEXT>\n\num hi");
        let long = said(&Near { before: "é".repeat(3000), ..near }, json!([]));
        assert_eq!(long.split_once("CONTEXT>\n").unwrap().1.split_once("</APP").unwrap().0.chars().count(), 1200);
    }

    #[test]
    fn falls_back_in_order() {
        let at = |reply| set(&serve(reply).to_string());
        let pc = "HTTP/1.1 200 OK\r\n\r\n{\"text\":\"Hi.\"}";
        let mine = "HTTP/1.1 200 OK\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"Hi!\"}}]}";
        let down = "HTTP/1.1 503 No\r\n\r\n{}";
        assert_eq!(tidy(&at(pc), None, "hi", &NONE, true), ("Hi.".into(), "server"));
        assert_eq!(tidy(&at(down), Some(&here(mine)), "hi", &NONE, true), ("Hi!".into(), "this device"));
        assert_eq!(tidy(&at(down), Some(&here(down)), "hi", &NONE, true), ("hi".into(), "as spoken"));
        assert_eq!(tidy(&at(pc), None, "hi", &NONE, false), ("hi".into(), "as spoken"));
        assert!(scout(&at(pc), None, &NONE) && !scout(&at(down), Some(&here(mine)), &NONE));
        let alone = Settings::new(&json!({"gateway": serve(pc).to_string(), "source": "device", "api": "fernsay"}));
        assert!(!scout(&alone, None, &NONE) && !scout(&Settings::new(&json!({})), None, &NONE));
        assert_eq!(tidy(&set(""), None, "hi", &NONE, true), ("hi".into(), "as spoken"));
    }
}
