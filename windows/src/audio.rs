//! Records the microphone as 16 kHz mono. Audio stays in memory only. Also makes the two soft tones.
use std::{collections::BTreeMap, sync::{atomic::{AtomicBool, AtomicU32, Ordering}, Arc, Mutex}};
use std::thread::JoinHandle;
use windows_sys::Win32::{Foundation::CloseHandle, Media::Audio::*, System::Threading::{CreateEventW, WaitForSingleObject}};

pub const RATE: i32 = 16000;
const BLOCK: usize = 320; // 20 ms

/// What the microphone is hearing, for the pill and the live words.
#[derive(Default)]
pub struct Live {
    pub stop: AtomicBool,
    /// The recording is as long as it may get.
    pub full: AtomicBool,
    rms: AtomicU32,
    peak: AtomicU32,
    pub audio: Mutex<Vec<f32>>,
}

impl Live {
    /// The loudness of the newest 20 ms, and the highest peak since the last call.
    pub fn level(&self) -> (f32, f32) {
        (f32::from_bits(self.rms.load(Ordering::Relaxed)), f32::from_bits(self.peak.swap(0, Ordering::Relaxed)))
    }

    fn hear(&self, new: Vec<f32>) {
        let peak = new.iter().fold(f32::from_bits(self.peak.load(Ordering::Relaxed)), |m, s| m.max(s.abs()));
        self.peak.store(peak.to_bits(), Ordering::Relaxed);
        self.rms.store((new.iter().map(|s| s * s).sum::<f32>() / new.len().max(1) as f32).sqrt().to_bits(), Ordering::Relaxed);
        self.audio.lock().unwrap().extend(new);
    }
}

pub struct Recorder {
    pub live: Arc<Live>,
    thread: JoinHandle<bool>,
}

impl Recorder {
    /// `mic` is a name from `microphones`. If it is empty or not plugged in, Windows' own choice is used.
    pub fn start(mic: &str, minutes: u64) -> Recorder {
        let live = Arc::new(Live::default());
        let (to, id) = (live.clone(), microphones().iter().position(|m| m == mic).map_or(WAVE_MAPPER, |i| i as u32));
        Recorder { live, thread: std::thread::spawn(move || if cfg!(feature = "fake") { pretend(&to) } else { unsafe { record(&to, id, minutes as usize * 60 * RATE as usize) } }) }
    }

    pub fn stop(&self) {
        self.live.stop.store(true, Ordering::Relaxed);
    }

    /// The recording, or None when the microphone could not be opened.
    pub fn finish(self) -> Option<Vec<f32>> {
        self.stop();
        self.thread.join().ok()?.then(|| std::mem::take(&mut *self.live.audio.lock().unwrap()))
    }
}

/// Names as Windows gives them here: at most 31 letters.
pub fn microphones() -> Vec<String> {
    unsafe {
        (0..waveInGetNumDevs()).map(|i| {
            let mut c: WAVEINCAPSW = std::mem::zeroed();
            waveInGetDevCapsW(i as usize, &mut c, std::mem::size_of::<WAVEINCAPSW>() as u32);
            let name = c.szPname;
            String::from_utf16_lossy(&name).trim_end_matches('\0').to_string()
        }).collect()
    }
}

/// A short soft tone that glides up when a dictation starts and down when it ends. From btahir/saylark (MIT).
pub fn tone(start: bool, volume: u64) {
    // Windows plays from this memory after the call, so tones are never freed. There are at most twenty volumes.
    static TONES: Mutex<BTreeMap<u64, &[Vec<u8>; 2]>> = Mutex::new(BTreeMap::new());
    let wav = &TONES.lock().unwrap().entry(volume).or_insert_with(|| Box::leak(Box::new([(840.0, 560.0), (620.0, 840.0)].map(|(from, to)| {
        const N: u32 = 4851; // 0.11 s at 44.1 kHz
        let mut b = Vec::from(*b"RIFF");
        b.extend((36 + N * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(44100u32.to_le_bytes());
        b.extend(88200u32.to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend((N * 2).to_le_bytes());
        let mut phase = 0f64;
        for i in 0..N {
            let t = i as f64 / N as f64;
            phase += std::f64::consts::TAU * (from + (to - from) * t) / 44100.0;
            let loud = 0.0044 * volume as f64 * (i as f64 / 265.0).min(1.0) * (1.0 - t).powf(1.6);
            b.extend(((phase.sin() * loud * 32767.0) as i16).to_le_bytes());
        }
        b
    }))))[start as usize];
    unsafe { PlaySoundW(wav.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// Plays voice.wav into the app at its real speed, then silence.
fn pretend(live: &Live) -> bool {
    let (all, _) = crate::read_wav(&crate::app::dir().join("voice.wav").to_string_lossy()).unwrap_or_default();
    let began = std::time::Instant::now();
    let mut blocks = all.chunks(BLOCK);
    while !live.stop.load(Ordering::Relaxed) {
        while live.audio.lock().unwrap().len() < (began.elapsed().as_secs_f32() * RATE as f32) as usize {
            live.hear(blocks.next().map_or(vec![0.001; BLOCK], |b| b.to_vec()));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    true
}

unsafe fn record(live: &Live, id: u32, longest: usize) -> bool {
    let event = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
    let format = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
    let mut mic: HWAVEIN = std::mem::zeroed();
    if waveInOpen(&mut mic, id, &format, event as usize, 0, CALLBACK_EVENT) != 0 {
        CloseHandle(event);
        return false;
    }
    let size = std::mem::size_of::<WAVEHDR>() as u32;
    let mut blocks = vec![[0i16; BLOCK]; 16];
    let mut heads: Vec<WAVEHDR> = blocks.iter_mut().map(|b| WAVEHDR { lpData: b.as_mut_ptr().cast(), dwBufferLength: BLOCK as u32 * 2, ..std::mem::zeroed() }).collect();
    let heads_ptr = heads.as_mut_ptr();
    let count = heads.len();
    for i in 0..count {
        waveInPrepareHeader(mic, heads_ptr.add(i), size);
        waveInAddBuffer(mic, heads_ptr.add(i), size);
    }
    let started = waveInStart(mic) == 0;
    live.audio.lock().unwrap().reserve(RATE as usize * 30);
    let mut next = 0;
    let mut last = !started;
    loop {
        if !last {
            WaitForSingleObject(event, 100);
            let full = live.audio.lock().unwrap().len() >= longest;
            live.full.store(full, Ordering::Relaxed);
            if full || live.stop.load(Ordering::Relaxed) {
                waveInReset(mic); // hands back the partly filled block too
                last = true;
            }
        }
        for _ in 0..count {
            let h = heads_ptr.add(next);
            if std::ptr::read_volatile(std::ptr::addr_of!((*h).dwFlags)) & WHDR_DONE == 0 {
                break;
            }
            let n = std::ptr::addr_of!((*h).dwBytesRecorded).read_unaligned() as usize / 2;
            let data = std::ptr::addr_of!((*h).lpData).read_unaligned() as *const i16;
            let new: Vec<f32> = std::slice::from_raw_parts(data, n.min(BLOCK)).iter().map(|&s| s as f32 / 32768.0).collect();
            live.hear(new);
            if last {
                std::ptr::addr_of_mut!((*h).dwFlags).write_unaligned(0);
            } else {
                waveInAddBuffer(mic, h, size);
            }
            next = (next + 1) % count;
        }
        if last {
            break;
        }
    }
    waveInReset(mic);
    waveInClose(mic);
    CloseHandle(event);
    started
}
