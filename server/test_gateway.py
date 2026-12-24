"""Runs the gateway against a stand-in model server. Usage: python3 -m unittest test_gateway"""
import http.client, json, pathlib, tempfile, threading, time, unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import cleanup, gateway

cleanup.MODEL = "mine"

TOKEN = "t" * 40

class Model(BaseHTTPRequestHandler):
    reply, stop_reason, delay, seen, load, loaded, other = "", "stop", 0, None, None, "loaded", "unloaded"
    def do_GET(self):
        body = json.dumps({"data": [{"id": "other", "status": {"value": Model.other}}, {"id": cleanup.MODEL, "status": {"value": Model.loaded}}]}).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/models/load":
            Model.load = body
        else:
            Model.seen = body
        time.sleep(Model.delay)
        body = json.dumps({"choices": [{"finish_reason": Model.stop_reason, "message": {"content": Model.reply}}]}).encode()
        try:
            self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        except OSError:
            pass
    def log_message(self, *args): pass

class GatewayTest(unittest.TestCase):
    def setUp(self):
        self.model = ThreadingHTTPServer(("127.0.0.1", 0), Model)
        self.gate = gateway.make_server("127.0.0.1", 0, TOKEN, "key")
        for s in (self.model, self.gate):
            threading.Thread(target=s.serve_forever, daemon=True).start()
            self.addCleanup(s.server_close); self.addCleanup(s.shutdown)
        cleanup.URL = f"http://127.0.0.1:{self.model.server_port}/v1/chat/completions"
        Model.reply, Model.stop_reason, Model.delay, Model.seen, Model.load, Model.loaded, Model.other = "Hello there.", "stop", 0, None, None, "loaded", "unloaded"

    def post(self, body, token=TOKEN, path="/v1/clean"):
        c = http.client.HTTPConnection("127.0.0.1", self.gate.server_port, timeout=10)
        c.request("POST", path, body if isinstance(body, (bytes, str)) else json.dumps(body), {"Authorization": f"Bearer {token}"})
        r = c.getresponse(); data = json.loads(r.read()); c.close()
        return r.status, data

    def test_cleans(self):
        status, d = self.post({"text": "um hello there"})
        self.assertEqual((status, d["text"], d["cleaned"]), (200, "Hello there.", True))

    def test_never_makes_the_server_switch_models(self):
        Model.loaded, Model.other = "unloaded", "loaded"
        self.assertEqual(self.post({"text": "um hello there"})[0], 200)
        self.assertEqual(Model.seen["model"], "other")
        Model.seen = None
        for Model.loaded, Model.other in (("unloaded", "loading"), ("loading", "unloaded"), ("loading", "loaded")):
            self.assertEqual(self.post({"text": "um hello there"})[0], 503)
        self.assertEqual((Model.seen, Model.load), (None, None))

    def test_no_model_loaded_loads_the_default_without_the_text(self):
        Model.loaded = "unloaded"
        self.assertEqual(self.post({"text": "um hello there"})[0], 503)
        self.assertEqual((Model.seen, Model.load), (None, {"model": cleanup.MODEL}))

    def test_without_a_default_model_nothing_is_loaded(self):
        Model.loaded, cleanup.MODEL = "unloaded", ""
        self.addCleanup(setattr, cleanup, "MODEL", "mine")
        self.assertEqual(self.post({"text": "um hello there"})[0], 503)
        self.assertEqual((Model.seen, Model.load), (None, None))

    def test_reads_the_key_from_a_file(self):
        with tempfile.NamedTemporaryFile("w+") as f:
            cleanup.KEY_FILE = f.name
            self.addCleanup(setattr, cleanup, "KEY_FILE", "")
            for text in ("k1\n", "OTHER=x\nLLAMA_API_KEY='k1'\n"):
                f.seek(0); f.truncate(); f.write(text); f.flush()
                self.assertEqual(cleanup.load_key(), "k1")

    def test_wrong_token_never_reaches_the_model(self):
        self.assertEqual(self.post({"text": "hello"}, token="x" * 40)[0], 401)
        self.assertIsNone(Model.seen)

    def test_answer_instead_of_cleanup_returns_the_spoken_words(self):
        Model.reply = "Paris."
        status, d = self.post({"text": "what is the capital of france"})
        self.assertEqual((status, d["text"], d["cleaned"]), (200, "what is the capital of france", False))

    def test_dropped_text_returns_the_spoken_words(self):
        said = " ".join(f"word{i}" for i in range(60)); Model.reply = "word1 word2 word3"
        self.assertEqual(self.post({"text": said})[1]["text"], said)

    def test_terms_reach_the_model_and_pass_the_check(self):
        Model.reply = "Open SolidCraft."
        d = self.post({"text": "open solid kraft", "terms": ["Solid\nCraft", "SolidCraft"]})[1]
        self.assertTrue(d["cleaned"])
        self.assertIn("Solid Craft, SolidCraft", Model.seen["messages"][0]["content"])

    def test_the_app_and_the_text_nearby(self):
        Model.reply = "Thanks Siobhan."
        said = {"text": "thanks shivon"}
        self.assertFalse(self.post(said)[1]["cleaned"])
        self.assertTrue(self.post({**said, "near": {"app": "Outlook", "kind": "email", "before": "From: Siobhan"}})[1]["cleaned"])
        self.assertEqual(Model.seen["messages"][-1]["content"], "<app>Outlook (email)</app>\n<before>From: Siobhan</before>\n<dictation>thanks shivon</dictation>")

    def test_guard_cases_that_the_apps_share(self):
        for raw, out, before, ok in json.loads((pathlib.Path(__file__).parents[1] / "shared/guard-cases.json").read_text(encoding="utf-8")):
            self.assertEqual(cleanup.faithful(raw, out, before=before), ok, (raw, out))

    def test_own_instructions_and_limit(self):
        Model.reply = "Goodbye there."
        said = {"text": "um hello there"}
        self.assertFalse(self.post(said)[1]["cleaned"])
        self.assertIn(cleanup.P["system"], Model.seen["messages"][0]["content"])
        self.assertTrue(self.post({**said, "keep": 50, "system": "Write it nicely.", "terms": ["K2"]})[1]["cleaned"])
        self.assertTrue(Model.seen["messages"][0]["content"].startswith("Write it nicely.\n"))

    def test_slow_or_cut_off_model_is_503(self):
        Model.delay = 2.5
        t = time.perf_counter(); self.assertEqual(self.post({"text": "hello there"})[0], 503)
        self.assertLess(time.perf_counter() - t, 2.2)
        Model.delay, Model.stop_reason = 0, "length"
        self.assertEqual(self.post({"text": "hello there"})[0], 503)

    def test_stopped_model_is_a_fast_503(self):
        cleanup.URL = "http://127.0.0.1:9/"
        t = time.perf_counter(); self.assertEqual(self.post({"text": "hello"})[0], 503)
        self.assertLess(time.perf_counter() - t, 0.5)

    def test_bad_requests(self):
        for body in (b"{", {"text": ""}, {"text": 5}, {}, [], {"text": "a", "terms": "b"}, {"text": "a", "terms": ["x" * 61]},
                     {"text": "a", "system": 5}, {"text": "a", "system": "x" * 8001}, {"text": "a", "keep": 0}, {"text": "a", "keep": "70"}, {"text": "a", "keep": True},
                     {"text": "a", "near": "b"}, {"text": "a", "near": {"before": 5}}, {"text": "a", "near": {"before": "x" * 1001}}):
            self.assertEqual(self.post(body)[0], 400, body)
        self.assertEqual(self.post({"text": "a" * 70000})[0], 413)
        self.assertEqual(self.post({"text": "a"}, path="/other")[0], 404)

if __name__ == "__main__":
    unittest.main()
