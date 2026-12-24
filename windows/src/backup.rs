//! The cleanup model on this device: llama.cpp's server, reachable from this machine only, closed with the app.
use crate::{app::fail_soft, cleanup::{self, Local}, rules::Near, store::{self, Settings}};
use std::{collections::hash_map::RandomState, hash::BuildHasher, mem::{size_of, zeroed}, net::TcpListener, os::windows::{io::AsRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::{Child, Command, Stdio}, ptr::null, sync::{Mutex, PoisonError}, time::{Duration, Instant}};
use windows_sys::Win32::System::{JobObjects::*, Threading::CREATE_NO_WINDOW};

struct Server {
    child: Child,
    /// What it was started with. Other settings need a new start.
    with: Vec<String>,
    at: Local,
    npu: bool,
}

struct State {
    server: Option<Server>,
    /// The settings that failed on the NPU, so they run on the processor.
    no_npu: Vec<String>,
}

static NOW: Mutex<State> = Mutex::new(State { server: None, no_npu: vec![] });

/// llama.cpp, which comes with the program and lies beside it.
fn llama() -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name("llama")
}

/// Whether this build came with the parts for Qualcomm's NPU.
pub fn has_npu() -> bool {
    llama().join("fernsay-npu.dll").exists()
}

/// The running server for these settings, started when needed. Requests fail until its model is loaded.
/// None when the settings leave this device's model out, or there is no model.
pub fn ready(dir: &Path, set: &Settings) -> Option<Local> {
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    let model = matches!(set.text("source"), "auto" | "device").then(|| store::cleanup_model(dir, set)).flatten();
    let Some(model) = model else {
        stop(&mut now);
        return None;
    };
    let with = [model, set.text("device").into(), set.num("cores").to_string(), (set.num("idle") * 60).to_string(), set.text("context").into()].to_vec();
    if let Some(s) = now.server.as_mut().filter(|s| s.with == with) {
        if matches!(s.child.try_wait(), Ok(None)) {
            return Some(s.at.clone());
        }
        // It ended by itself. On the NPU that means the NPU does not work here.
        if s.npu {
            now.no_npu = with.clone();
        }
    }
    stop(&mut now);
    let npu = with[1] == "npu" && has_npu() && now.no_npu != with;
    let server = start(with, npu)?;
    let at = server.at.clone();
    now.server = Some(server);
    Some(at)
}

fn stop(now: &mut State) {
    if let Some(mut s) = now.server.take() {
        let _ = s.child.kill();
        let _ = s.child.wait();
    }
}

/// Starts the server and loads the prompt into it. Takes seconds, so call it from a thread of its own.
/// Returns whether it answered, how long the last answer took, and whether the NPU did it.
pub fn warm(dir: &Path, set: &Settings) -> Option<(Duration, bool)> {
    for _ in 0..2 {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(60) {
            let at = ready(dir, set)?;
            if cleanup::local(set, &at, "hello there", &Near::default()).is_ok() {
                let t = Instant::now();
                let _ = cleanup::local(set, &at, "um hello there, how are you", &Near::default());
                let npu = NOW.lock().unwrap_or_else(PoisonError::into_inner).server.as_ref().is_some_and(|s| s.npu);
                return Some((t.elapsed(), npu));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        // It runs but never answers. If that was the NPU, the processor gets a try.
        let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(with) = now.server.as_ref().filter(|s| s.npu).map(|s| s.with.clone()) else { return None };
        now.no_npu = with;
        stop(&mut now);
    }
    None
}

/// What the "Test" button says about this device's model.
pub fn test(dir: &Path, set: &Settings) -> String {
    if store::cleanup_model(dir, set).is_none() {
        return "There is no cleanup model on this device.".into();
    }
    if !matches!(set.text("source"), "auto" | "device") {
        return "This device's model is switched off. Choose it under \"Where\".".into();
    }
    // A new test gives the NPU a new chance.
    NOW.lock().unwrap_or_else(PoisonError::into_inner).no_npu.clear();
    match warm(dir, set) {
        Some((t, true)) => format!("Works on the NPU. It answered in {} ms.", t.as_millis()),
        Some((t, false)) if set.text("device") == "npu" => format!("The NPU did not work, so Fernsay uses the processor. It answered in {} ms.", t.as_millis()),
        Some((t, false)) => format!("Works on the processor. It answered in {} ms.", t.as_millis()),
        None => "The model did not start. Try another model, or the processor.".into(),
    }
}

fn start(with: Vec<String>, npu: bool) -> Option<Server> {
    let addr = TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok()?;
    // Other programs on this machine can reach the port, so each start gets a key of its own.
    let key: String = (0..4).map(|i| format!("{:016x}", RandomState::new().hash_one(i))).collect();
    let muesli = Path::new(&with[0]).file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("muesli"));
    let child = Command::new(llama().join("llama-server.exe"))
        .args(["-m", &with[0], "--host", "127.0.0.1", "--port", &addr.port().to_string(), "-t", &with[2], "--sleep-idle-seconds", &with[3], "-c", &with[4]])
        // Without a memory-mapped file there is one copy of the model in memory, not two.
        .args(["-np", "1", "--jinja", "--no-ui", "--load-mode", "none", "--cache-ram", "256"])
        // Its instructions and the dictation are one message. With small steps the server keeps the part that stays the same.
        .args(if muesli { &["-b", "64", "-ub", "64", "--checkpoint-min-step", "0"][..] } else { &[] })
        .args(if npu { ["--device", "HTP0", "-ngl", "99"] } else { ["--device", "none", "-ngl", "0"] })
        .env("LLAMA_API_KEY", &key)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let child = match child {
        Ok(c) => c,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                std::thread::spawn(move || fail_soft(&format!("Fernsay can't start the cleanup model on this device.\n{e}")));
            });
            return None;
        }
    };
    unsafe {
        // Windows closes the job, and the server with it, when this app ends for any reason.
        let job = CreateJobObjectW(null(), null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as _, size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        AssignProcessToJobObject(job, child.as_raw_handle() as _);
    }
    Some(Server { child, with, at: Local { addr, key, muesli }, npu })
}
