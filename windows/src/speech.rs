use crate::ahead;
use std::ffi::{c_char, c_int, c_void, CString};

extern "C" {
    fn fernsay_speech_open(dir: *const c_char, threads: c_int) -> *const c_void;
    fn fernsay_speech_text(rec: *const c_void, samples: *const f32, n: c_int, rate: c_int, out: *mut u8, cap: c_int) -> c_int;
    fn fernsay_speech_close(rec: *const c_void);
}

pub struct Speech(*const c_void);
unsafe impl Send for Speech {}

impl Speech {
    pub fn open(dir: &str, threads: i32) -> Option<Speech> {
        let dir = CString::new(dir).ok()?;
        let rec = unsafe { fernsay_speech_open(dir.as_ptr(), threads) };
        (!rec.is_null()).then_some(Speech(rec))
    }

    pub fn text(&mut self, samples: &[f32], rate: i32) -> Option<String> {
        let all: Option<Vec<String>> = ahead::pieces(samples).into_iter().map(|p| self.piece(p, rate)).collect();
        Some(all?.join(" ").replace("  ", " ").trim().to_string())
    }

    fn piece(&mut self, samples: &[f32], rate: i32) -> Option<String> {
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
