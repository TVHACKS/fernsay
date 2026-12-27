use crate::{ahead, letters};
use std::{ffi::{c_char, c_int, c_void, CString}, path::Path};

extern "C" {
    fn fernsay_speech_open(dir: *const c_char, joiner: *const c_char, threads: c_int) -> *const c_void;
    fn fernsay_speech_text(rec: *const c_void, samples: *const f32, n: c_int, rate: c_int, out: *mut u8, cap: c_int) -> c_int;
    fn fernsay_speech_close(rec: *const c_void);
}

pub struct Speech(*const c_void, u8);
unsafe impl Send for Speech {}

impl Speech {
    /// `allowed` are the letters it may write, see letters.rs.
    pub fn open(dir: &str, threads: i32, allowed: u8) -> Option<Speech> {
        let joiner = CString::new(letters::joiner(Path::new(dir), allowed)).ok()?;
        let dir = CString::new(dir).ok()?;
        let rec = unsafe { fernsay_speech_open(dir.as_ptr(), joiner.as_ptr(), threads) };
        (!rec.is_null()).then_some(Speech(rec, allowed))
    }

    pub fn text(&mut self, samples: &[f32], rate: i32) -> Option<String> {
        let all: Option<Vec<String>> = ahead::pieces(samples).into_iter().map(|p| Some(self.piece(p, rate)?.0)).collect();
        Some(all?.join(" ").replace("  ", " ").trim().to_string())
    }

    /// What was said in one piece, and whether some of it was in a language that is not used here. That part is cut off at the
    /// pauses and left out. The model can also skip such speech and the words around it, so a piece with few words is searched too.
    fn piece(&mut self, samples: &[f32], rate: i32) -> Option<(String, bool)> {
        if self.1 == letters::ALL {
            return Some((self.mixed(samples, rate)?, false));
        }
        let text = self.hear(samples, rate)?;
        let other = letters::other(&text, self.1);
        if !other && !ahead::sparse(samples, &text) {
            return Some((text, false));
        }
        let Some(at) = ahead::split(samples) else { return Some((letters::without(&text, self.1), other)) };
        let (a, b) = (self.piece(&samples[..at], rate)?, self.piece(&samples[at..], rate)?);
        // Without a sign of that language, words found only in the halves are noise.
        Some(if other || a.1 || b.1 { (format!("{} {}", a.0, b.0).trim().to_string(), true) } else { (text, false) })
    }

    /// Several languages: phrases next to each other in the same letters are heard once more together, which reads better. When
    /// words get lost that way, they were in two languages after all, and the phrases stay as they were.
    fn mixed(&mut self, samples: &[f32], rate: i32) -> Option<String> {
        let mut runs: Vec<(usize, usize, String, Option<u8>)> = vec![]; // samples, phrases, text, letters
        for p in ahead::phrases(samples) {
            let text = self.hear(p, rate)?;
            let of = letters::main(&text);
            match runs.last_mut() {
                Some(r) if of.is_none() || r.3.is_none() || of == r.3 => *r = (r.0 + p.len(), r.1 + 1, format!("{} {text}", r.2).trim().to_string(), of.or(r.3)),
                _ => runs.push((p.len(), 1, text, of)),
            }
        }
        let (mut all, mut from) = (vec![], 0);
        for (n, phrases, mut text, _) in runs {
            if phrases > 1 {
                let whole = self.hear(&samples[from..from + n], rate)?;
                if whole.split_whitespace().count() * 100 >= text.split_whitespace().count() * 85 {
                    text = whole;
                }
            }
            all.push(text);
            from += n;
        }
        Some(all.join(" ").trim().to_string())
    }

    fn hear(&mut self, samples: &[f32], rate: i32) -> Option<String> {
        let mut out = vec![0u8; 256 * 1024];
        let n = unsafe { fernsay_speech_text(self.0, samples.as_ptr(), samples.len().try_into().ok()?, rate, out.as_mut_ptr(), out.len() as c_int) };
        out.truncate(usize::try_from(n).ok()?);
        Some(String::from_utf8_lossy(&out).trim().to_string())
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        unsafe { fernsay_speech_close(self.0) }
    }
}
