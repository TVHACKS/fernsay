"""Speech models on the 151 public recordings of the Voice Arena dictation set (CC BY-NC 4.0: only for measuring).
speech.py MODEL_FOLDER LABEL [threads]          writes raw/speech-LABEL.jsonl
speech.py MODEL_FOLDER LABEL threads SECONDS    joins recordings to texts of that length: at once against cut in quiet places
 Needs sherpa-onnx, soundfile, pyarrow, jiwer."""
import io, json, pathlib, re, sys, time
import jiwer, numpy as np, pyarrow.parquet as pq, sherpa_onnx, soundfile as sf

B = pathlib.Path("/mnt/models/fernsay-bench")
folder, label, threads = pathlib.Path(sys.argv[1]), sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 4

def one(stem):
    return str(next(p for p in sorted(folder.glob(stem + "*.onnx"))))

rec = sherpa_onnx.OfflineRecognizer.from_transducer(one("encoder"), one("decoder"), one("joiner"), str(folder / "tokens.txt"), num_threads=threads, model_type="nemo_transducer")

def bare(t):
    return " ".join(re.findall(r"[a-z0-9']+", t.lower().replace("’", "'")))

rows = pq.read_table(B / "voicearena.parquet").to_pylist()
assert len(rows) == 151
LOW = np.sinc(2 * 7600 * np.arange(-128, 129) / 44100) * np.hanning(257); LOW /= LOW.sum()

def sound(r):
    x, rate = sf.read(io.BytesIO(r["audio"]["bytes"]), dtype="float32")
    n = int(len(x) * 16000 / rate)     # the apps record at 16 kHz
    return np.interp(np.arange(n) * rate / 16000, np.arange(len(x)), np.convolve(x, LOW, "same")).astype("float32")

def hear(x):
    t0 = time.perf_counter()
    s = rec.create_stream(); s.accept_waveform(16000, x); rec.decode_stream(s)
    return s.result.text.strip(), (time.perf_counter() - t0) * 1000

def pieces(x):
    """Same rule as `pieces` in windows/src/ahead.rs: pieces of 8 to 25 s, cut in the quietest 0.2 s."""
    while len(x) > 25 * 16000:
        peaks = np.abs(x[: 20 * 16000]).reshape(-1, 320).max(1)
        around = [peaks[i - 5:i + 5].max() for i in range(400, 995)]
        cut = (400 + len(around) - 1 - int(np.argmin(around[::-1]))) * 320
        yield x[:cut]
        x = x[cut:]
    yield x

if len(sys.argv) > 4:
    groups, size = [[]], 0
    for r in rows:
        if size > float(sys.argv[4]): groups.append([]); size = 0
        groups[-1].append(r); size += r["audio_length_s"]
    said, once, cut, ms = [], [], [], [0, 0]
    for g in groups[:int(960 / float(sys.argv[4]))]:
        x = np.concatenate([sound(r) for r in g])
        said.append(bare(" ".join(r["spoken_text"] for r in g)))
        text, t = hear(x); once.append(bare(text)); ms[0] += t
        got = [hear(p) for p in pieces(x)]; cut.append(bare(" ".join(t for t, _ in got))); ms[1] += sum(t for _, t in got)
    print(f"{label}: {len(said)} texts of {sys.argv[4]} s | at once {100 * jiwer.wer(said, once):.2f}% wrong, {ms[0] / 1000:.0f} s | cut {100 * jiwer.wer(said, cut):.2f}% wrong, {ms[1] / 1000:.0f} s", flush=True)
    sys.exit()

said, heard, spent, audio = [], [], 0, 0
with open(B / "raw" / f"speech-{label}.jsonl", "w", encoding="utf-8") as f:
    for r in rows:
        text, ms = hear(sound(r))
        spent += ms; audio += r["audio_length_s"]
        said.append(bare(r["spoken_text"])); heard.append(bare(text))
        f.write(json.dumps({"id": r["id"], "domain": r["domain"], "spoken": r["spoken_text"], "intended": r["intended_text"], "text": text, "ms": round(ms), "s": r["audio_length_s"]}, ensure_ascii=False) + "\n")
print(f"{label}: word error rate {100 * jiwer.wer(said, heard):.2f}% | {audio * 1000 / spent:.0f} times real time, {threads} threads", flush=True)
