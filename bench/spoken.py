"""Real recordings from start to end: what a speech model heard (raw/speech-HEARD.jsonl), the app's rules, a cleanup model, the rules again.

  spoken.py run HEARD LABEL STYLE [--url http://127.0.0.1:8099]   writes raw/spoken-HEARD-LABEL.jsonl; STYLE none leaves the model out
  spoken.py score                                                 word error rate against what the speaker meant to write
"""
import json, re, sys
import compare, cleanup  # compare adds the server folder to the path
from compare import RAW

# The app a text of this kind usually goes to.
AT = {"email": ("Gmail", "email"), "personal_messaging": ("WhatsApp", "chat"), "work_chat": ("Slack", "chat"), "docs_notes": ("Google Docs", "document"),
      "long_form": ("Google Docs", "document"), "code": ("Cursor", "code"), "ai_prompt": ("", "")}

def run(heard, label, style, url):
    rows = [json.loads(l) for l in open(RAW / f"speech-{heard}.jsonl", encoding="utf-8")]
    at = [dict(zip(("app", "kind"), AT[r["domain"]])) for r in rows]
    given = compare.rules("before", [(r["text"], x) for r, x in zip(rows, at)])
    if style != "none":
        compare.ask(url, style, "warm up", {})
    out = []
    for r, x, text in zip(rows, at, given):
        said, end, model, tokens, ms = compare.ask(url, style, text, x) if style != "none" and text else (text, "stop", "", 0, 0)
        said = compare.finish(said)
        ok = end != "length" and cleanup.faithful(text, said)
        out.append({"id": r["id"], "domain": r["domain"], "spoken": r["spoken"], "intended": r["intended"], "heard": r["text"], "model": said, "ok": ok, "ms": round(ms), "speech_ms": r["ms"], "s": r["s"]})
    for o, text in zip(out, compare.rules("after", [(o["model"] if o["ok"] else g, x) for o, g, x in zip(out, given, at)])):
        o["text"] = text
    (RAW / f"spoken-{heard}-{label}.jsonl").write_text("".join(json.dumps(o, ensure_ascii=False) + "\n" for o in out), encoding="utf-8")
    print("DONE spoken", heard, label, flush=True)

def bare(t):
    return " ".join(re.findall(r"[a-z0-9']+", t.lower().replace("’", "'")))

def lists(t):
    return len(re.findall(r"(?m)^\s*(?:[-*•]|\d+[.)]) ", t))

def score():
    import jiwer, statistics as st
    print(f"{'':34}{'words wrong':>12}{'exact words':>12}{'lists ok':>10}{'guard':>7}{'ms':>7}")
    for p in sorted(RAW.glob("spoken-*.jsonl")):
        rows = [json.loads(l) for l in open(p, encoding="utf-8")]
        want, got = [bare(r["intended"]) for r in rows], [bare(r["text"]) for r in rows]
        same = sum((lists(r["intended"]) > 0) == (lists(r["text"]) > 0) for r in rows)
        print(f"{p.stem[7:]:34}{100 * jiwer.wer(want, got):11.1f}%{sum(a == b for a, b in zip(want, got)):8d}/{len(rows)}{same:7d}/{len(rows)}{sum(not r['ok'] for r in rows):6d}{st.median(r['ms'] for r in rows):7.0f}")

if __name__ == "__main__":
    a = sys.argv[1:]
    url = (a.pop(a.index("--url") + 1), a.remove("--url"))[0] if "--url" in a else "http://127.0.0.1:8099"
    run(*a[1:4], url) if a[0] == "run" else score()
