"""Fernsay's own server program. Devices send a transcript, the loaded model tidies it, the tidy text goes back.
Any status other than 200 tells the device to use its own backup model."""
import hmac, json, os, pathlib, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from cleanup import clean, faithful, load_key

MAX_BODY = 64 * 1024
MAX_TERMS = 200
MAX_SYSTEM = 8000
SLOT = threading.Semaphore(1)       # the model server has two slots, leave one for everything else

def budget(text):
    """Seconds to wait for the model: short for a sentence, longer for long dictation."""
    return 1.5 + len(text.split()) / 80

def parse(body):
    d = json.loads(body)
    text, terms = d["text"], d.get("terms", [])
    if not isinstance(text, str) or not text.strip():
        raise ValueError("text")
    if not isinstance(terms, list) or len(terms) > MAX_TERMS or not all(isinstance(t, str) and len(t) <= 60 for t in terms):
        raise ValueError("terms")
    system, keep = d.get("system", ""), d.get("keep", 70)
    if not isinstance(system, str) or len(system) > MAX_SYSTEM:
        raise ValueError("system")
    if type(keep) is not int or not 40 <= keep <= 95:
        raise ValueError("keep")
    near = d.get("near", {})
    if not isinstance(near, dict) or not all(isinstance(near.get(k, ""), str) and len(near.get(k, "")) <= n for k, n in (("app", 100), ("kind", 20), ("before", 1000))):
        raise ValueError("near")
    return text.strip(), [t for t in (" ".join(t.split()) for t in terms) if t], system.strip(), keep, near

class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 60

    def reply(self, code, data):
        body = json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        if code != 200:             # an unread request body must not be parsed as the next request
            self.send_header("Connection", "close")
            self.close_connection = True
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        sent = self.headers.get("Authorization", "").encode()
        if not hmac.compare_digest(sent, b"Bearer " + self.server.token):
            return self.reply(401, {"error": "bad token"})
        if self.path != "/v1/clean":
            return self.reply(404, {"error": "not found"})
        try:
            size = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return self.reply(411, {"error": "length required"})
        if not 0 < size <= MAX_BODY:
            return self.reply(413, {"error": "too large"})
        try:
            text, terms, system, keep, near = parse(self.rfile.read(size))
        except (ValueError, KeyError, TypeError):
            return self.reply(400, {"error": "bad request"})
        limit = budget(text)
        if not SLOT.acquire(timeout=0.5):
            return self.reply(503, {"error": "busy"})
        try:
            out, ms = clean(text, self.server.key, limit, terms, system, near)
        except Exception as e:      # stopped, loading, slow or cut off: the device has its own model
            print("model unavailable:", type(e).__name__, flush=True)
            return self.reply(503, {"error": "model unavailable"})
        finally:
            SLOT.release()
        ok = faithful(text, out, terms, keep, near.get("before", ""))
        self.reply(200, {"text": out if ok else text, "cleaned": ok, "ms": round(ms)})

    def log_message(self, *args):   # requests hold dictated text, so nothing about them is logged
        pass

def make_server(host, port, token, key):
    if len(token) < 32:
        raise SystemExit("the Fernsay token must be at least 32 characters")
    s = ThreadingHTTPServer((host, port), Handler)
    s.daemon_threads = True
    s.token, s.key = token.encode(), key
    return s

if __name__ == "__main__":
    token = pathlib.Path(os.environ.get("FERNSAY_TOKEN_FILE", "~/.config/fernsay/token")).expanduser().read_text().strip()
    server = make_server(os.environ.get("FERNSAY_HOST", "127.0.0.1"), int(os.environ.get("FERNSAY_PORT", "8770")), token, load_key())
    print("ready", flush=True)
    server.serve_forever()
