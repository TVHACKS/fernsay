"""Turns a raw transcript into typed text using a llama.cpp model server, or one with the same router addresses."""
import json, os, pathlib, re, time, urllib.request

URL = os.environ.get("FERNSAY_LLM_URL", "http://127.0.0.1:8080/v1/chat/completions")
KEY_FILE = os.environ.get("FERNSAY_LLM_KEY_FILE", "")   # holds the key alone, or a line LLAMA_API_KEY=...
MODEL = os.environ.get("FERNSAY_MODEL", "")             # loaded when no model is
# The Windows app builds the same file in, so every device tidies text the same way.
P = json.loads(pathlib.Path(__file__).with_name("prompt.json").read_text(encoding="utf-8"))
NUMBERS = set(P["numbers"])

def words(t): return re.findall(r"[a-z0-9]+", t.lower().replace("'", "").replace("\u2019", ""))

def faithful(raw, out, terms=(), keep=70):
    """False when the model answered, invented or dropped text; the caller then inserts the raw transcript."""
    said = words(raw)
    spoken = set(said) | set(words(" ".join(terms)))
    typed = [w for w in words(out) if not w.isdigit() and w not in NUMBERS]
    heard = f" {' '.join(said)} "
    if not words(out):      # nothing is left after "scratch that"
        return heard.endswith(tuple(f" {u} " for u in P["undo"]))
    if not typed or (len(said) > 30 and len(typed) < len(said) / 2 and not any(f" {u} " in heard for u in P["undo"])):
        return False
    return sum(w in spoken for w in typed) / len(typed) >= keep / 100

def wrap(t): return f"<dictation>{t}</dictation>"

def loaded_model(key):
    """The server holds one model at a time, and naming another one stops whatever is using it. So use the loaded one.
    With none loaded, ask for MODEL and raise: loading takes about 20 s, and until then the device cleans the text itself."""
    head = {"Authorization": f"Bearer {key}", "Content-Type": "application/json"}
    with urllib.request.urlopen(urllib.request.Request(URL.replace("/chat/completions", "/models"), headers=head), timeout=0.5) as r:
        states = {m["id"]: m["status"]["value"] for m in json.load(r)["data"]}
    if set(states.values()) <= {"loaded", "unloaded"}:      # anything else is a switch in progress
        for name, state in states.items():
            if state == "loaded":
                return name
        if not MODEL:
            raise RuntimeError("no model is loaded, and FERNSAY_MODEL names none to load")
        load = urllib.request.Request(URL.replace("/v1/chat/completions", "/models/load"), json.dumps({"model": MODEL}).encode(), head)
        urllib.request.urlopen(load, timeout=0.5).close()   # the server keeps loading after this returns or times out
    raise RuntimeError("no model is loaded")

def clean(text, key, timeout=5, terms=(), system=""):
    model = loaded_model(key)
    hint = P["terms"] + ", ".join(terms) if terms else ""
    msgs = [{"role": "system", "content": (system or P["system"]) + hint}]
    for raw, done in P["shots"]:
        msgs += [{"role": "user", "content": wrap(raw)}, {"role": "assistant", "content": done}]
    msgs.append({"role": "user", "content": wrap(text)})
    body = {"model": model, "temperature": 0, "max_tokens": 200 + 3 * len(text.split()),
            "chat_template_kwargs": {"enable_thinking": False}, "messages": msgs}
    req = urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json", "Authorization": f"Bearer {key}"})
    t = time.perf_counter()
    with urllib.request.urlopen(req, timeout=timeout) as r:
        choice = json.load(r)["choices"][0]
    if choice.get("finish_reason") == "length":
        raise ValueError("cleanup was cut off")
    out = choice["message"]["content"].strip()
    return out, (time.perf_counter() - t) * 1000

def load_key():
    if not KEY_FILE:
        return ""
    text = pathlib.Path(KEY_FILE).expanduser().read_text(encoding="utf-8")
    line = next((l.split("=", 1)[1] for l in text.splitlines() if l.startswith("LLAMA_API_KEY=")), text)
    return line.strip().strip("'\"")
