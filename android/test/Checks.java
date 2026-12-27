package app.fernsay;

import java.io.File;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONObject;

/** Runs on a normal JVM: java -ea app.fernsay.Checks prompt.json words.txt dictionary-cases.json learn-cases.json settings.json undo-cases.json rule-cases.json guard-cases.json */
public final class Checks {
    private static byte[] model(String name) {
        ByteBuffer m = ByteBuffer.allocate(64).order(ByteOrder.LITTLE_ENDIAN).put(("before\u0042\u0010" + name + "\u004a").getBytes(StandardCharsets.ISO_8859_1)).put((byte) 0x98).put((byte) 0);
        for (int i = 0; i < 6; i++) m.putFloat(i); // five pieces and a length of time
        return Arrays.copyOf(m.put("after".getBytes()).array(), m.position());
    }

    /** Speech and pauses of these seconds, in turn. */
    private static float[] said(double... secs) {
        float[] all = new float[0];
        for (int i = 0; i < secs.length; i++) {
            int from = all.length;
            all = Arrays.copyOf(all, from + (int) Math.round(secs[i] * Recorder.RATE));
            Arrays.fill(all, from, all.length, i % 2 == 0 ? .5f : .01f);
        }
        return all;
    }

    /** Where that is cut: hundredths of a second, or -1. */
    private static int split(double... secs) {
        int at = Ahead.split(said(secs));
        return at < 0 ? at : Math.round(at * 100f / Recorder.RATE);
    }

    private static List<Integer> phrases(double... secs) {
        return Ahead.phrases(said(secs)).stream().map(n -> Math.round(n * 100f / Recorder.RATE)).toList();
    }

    private static void letters() throws Exception {
        List<String> tokens = List.of("▁the 0", "▁при 1", "é 2", "ω 3", "<blk> 4");
        float ru = 1 - Letters.LESS, el = 3 - Letters.LESS;
        for (var c : Map.of(0, List.of(0f, ru, 2f, el, 4f, 5f), Letters.CYRILLIC, List.of(0f, 1f, 2f, el, 4f, 5f), Letters.GREEK, List.of(0f, ru, 2f, 3f, 4f, 5f)).entrySet()) {
            byte[] old = model("joint_net.2.bias"), m = old.clone();
            same(Letters.close(m, tokens, c.getKey()), true);
            int at = m.length - 29;
            List<Float> got = new ArrayList<>();
            for (int i = 0; i < 6; i++) got.add(ByteBuffer.wrap(m).order(ByteOrder.LITTLE_ENDIAN).getFloat(at + i * 4));
            same(got, c.getValue());
            same(Arrays.equals(m, 0, at, old, 0, at) && Arrays.equals(m, at + 24, m.length, old, at + 24, old.length), true);
        }
        byte[] one = model("joint_net.2.bias"), twice = Arrays.copyOf(one, one.length * 2);
        System.arraycopy(one, 0, twice, one.length, one.length);
        for (byte[] old : List.of(model("joint_net.9.bias"), twice, Arrays.copyOf(one, 40))) {
            byte[] m = old.clone();
            same(Letters.close(m, tokens, 0), false);
            same(Arrays.equals(m, old), true);
        }
        same(Letters.close(one, List.of("при 6"), 0), false);
        same(List.of(Letters.allowed(false, 0), Letters.allowed(false, Letters.GREEK), Letters.allowed(true, 0)), List.of(0, 2, Letters.ALL));
        same(List.of(Letters.ofLanguage("en-US"), Letters.ofLanguage("ru-RU"), Letters.ofLanguage("uk_UA"), Letters.ofLanguage("el"), Letters.ofLanguage("")), List.of(0, 1, 1, 2, 0));
        same(Letters.without("Thumbs up эможи. Привет, see you", 0), "Thumbs up see you");
        same(Letters.without("В 1999 году — да.", 0) + Letters.without("42", 0), "42");
        same(Letters.without("Привет, see you", Letters.CYRILLIC), "Привет, see you");
        same(List.of(Letters.main("Hi, Олег, how are you"), Letters.main("Привет, Bob"), Letters.main("Γεια"), Letters.main("42.")), List.of(0, 1, 2, -1));
        same(Letters.other("Привет", Letters.GREEK) && !Letters.other("Привет", Letters.CYRILLIC) && !Letters.other("Café 10 €", 0), true);
        String dir = System.getenv("FERNSAY_MODEL"); // makes the copy in a real model folder
        if (dir != null) same(Letters.joiner(new File(dir), 0).getName(), "joiner.letters.onnx");
    }

    public static void main(String[] a) throws Exception {
        Sounds.load(Files.newInputStream(Path.of(a[1])));
        JSONObject shared = new JSONObject(Files.readString(Path.of(a[2])));
        List<String> listed = shared.getJSONArray("terms").toList().stream().map(String::valueOf).toList();
        for (Object c : shared.getJSONArray("cases")) same(Sounds.fix(((JSONArray) c).getString(0), listed), ((JSONArray) c).getString(1));

        List<Tidy.Term> t = List.of(new Tidy.Term("SolidCraft", "solid kraft"), new Tidy.Term("K2", ""), new Tidy.Term("$1", "one dollar"));
        same(Tidy.fixTerms("Open Solid Kraft. One dollar, not one dollars", t), "Open SolidCraft. $1, not one dollars");

        for (Object c : new JSONArray(Files.readString(Path.of(a[5])))) same(Tidy.takeBack(((JSONArray) c).getString(0)), ((JSONArray) c).getString(1));

        JSONObject rules = new JSONObject(Files.readString(Path.of(a[6])));
        for (String rule : rules.keySet()) for (Object o : rules.getJSONArray(rule)) {
            JSONArray c = (JSONArray) o;
            JSONObject at = c.length() < 3 ? new JSONObject() : c.getJSONObject(2);
            Rules.Near near = new Rules.Near(at.optString("app"), at.optString("kind"), at.optString("before"));
            String text = c.getString(0);
            same(rule.equals("unfill") ? Rules.unfill(text) : rule.equals("spell") ? Rules.spell(text, near) : Rules.fit(text, near), c.getString(1));
        }

        JSONObject learn = new JSONObject(Files.readString(Path.of(a[3])));
        List<String> known = learn.getJSONArray("listed").toList().stream().map(String::valueOf).toList();
        for (Object o : learn.getJSONArray("cases")) {
            JSONArray c = (JSONArray) o;
            String got = Learn.learn(c.getString(0), c.getString(1), known);
            same(got == null ? "" : got, c.getString(2));
        }

        Config.load(Files.readString(Path.of(a[4])));
        Config plain = new Config(new JSONObject());
        same(List.of(plain.num("hold"), plain.text("device"), plain.num("idle"), plain.on("buzz"), plain.color("color"), Config.has("key")), List.of(250, "npu", 5, true, Look.BLACK, false));
        Config odd = new Config(new JSONObject("{hold:-5,size:1e9,opacity:'80',color:'red',accent:'#ABCDEF',source:'cloud',buzz:1,shrink:0.4}"));
        same(List.of(odd.num("hold"), odd.num("size"), odd.num("opacity"), odd.color("color"), odd.text("accent"), odd.text("source"), odd.on("buzz"), odd.num("shrink")), List.of(100, 140, 100, Look.BLACK, "#abcdef", "auto", true, 0));

        ahead();
        letters();
        JSONObject prompt = new JSONObject(Files.readString(Path.of(a[0])));
        Config set = config("");
        set.terms.addAll(t);
        for (Object o : new JSONArray(Files.readString(Path.of(a[7])))) {
            JSONArray c = (JSONArray) o;
            if (Tidy.faithful(c.getString(0), c.getString(1), "", c.getString(2), prompt, 70) != c.getBoolean(3)) throw new AssertionError(c);
        }
        Rules.Near none = Rules.Near.NONE;
        String said = "um whats the capital of peru";
        same(Tidy.local(serve(200, chat("What's the capital of Peru?", "stop")), "k", prompt, said, none, set, false), "What's the capital of Peru?");
        same(Tidy.local(serve(200, chat("Lima, which lies on the coast.", "stop")), "k", prompt, said, none, set, false), said);
        fails(() -> Tidy.local(serve(200, chat("What's the", "length")), "k", prompt, said, none, set, false));
        Config bare = new Config(new JSONObject()), word = new Config(new JSONObject("{terms:[{word:Fernsay}]}"));
        java.util.function.BiFunction<Config, Rules.Near, String> asked = (c, near) -> Tidy.muesli(c, prompt, "um hi", near).getJSONArray("messages").getJSONObject(0).getString("content").split("phrasing\\.", 2)[1];
        same(asked.apply(bare, none), "\n\num hi");
        same(asked.apply(word, new Rules.Near("Slack", "chat", "Ask Siobhan. ")), "\n\n<APP-CONTEXT>\nApp: Slack\nOCR screen text: Ask Siobhan.\nFernsay\n</APP-CONTEXT>\n\num hi");
        same(asked.apply(word, none), "\n\n<APP-CONTEXT>\nApp: Unknown\nOCR screen text: Fernsay\n</APP-CONTEXT>\n\num hi");
        same(asked.apply(bare, new Rules.Near("X", "", "é".repeat(3000))).split("CONTEXT>\n", 2)[1].split("</APP")[0].length(), 1200);
        same(Tidy.remote("hi", Rules.Near.NONE, config("http://127.0.0.1:" + serve(200, "{\"text\":\"Hi é.\"}") + "/"), prompt), "Hi é.");
        for (String[] c : new String[][] {{"127.0.0.1:" + serve(503, "{\"text\":\"x\"}"), "busy"}, {"127.0.0.1:" + serve(401, "{}"), "password"}, {"127.0.0.1:" + serve(200, "{}"), "Something else"},
                {"127.0.0.1:9", "No answer"}, {"not an address", "does not work"}, {"http://8.8.8.8", "https"}}) {
            fails(() -> Tidy.remote("hi", Rules.Near.NONE, config(c[0]), prompt));
            if (!Tidy.test(config(c[0]), prompt).contains(c[1])) throw new AssertionError(c[0] + ": " + Tidy.test(config(c[0]), prompt));
        }
        same(Tidy.test(config(""), prompt), "Type the server's address first.");
        fails(() -> Tidy.remote("hi", Rules.Near.NONE, new Config(new JSONObject().put("gateway", "127.0.0.1:9").put("token", "k\r\nX: y")), prompt));
        addresses();
        servers(prompt);

        File dir = Files.createTempDirectory("fernsay").toFile(), outside = Files.createTempDirectory("fernsay").toFile();
        Store s = new Store(dir, outside);
        same(s.settings().terms.size(), 0);
        Files.writeString(new File(outside, "setup.json").toPath(), "{\"gateway\":\"h:1\",\"token\":\"t\"}");
        same(s.config().getString("token"), "t");
        same(new File(outside, "setup.json").exists(), false);
        s.save(s.config().put("terms", new JSONArray("[{word:K2},{word:Bailey,heard:'bay lee'},{},{word:Y}]")));
        s.setTerm("", "Zed");
        s.setTerm("k2", "K2 Plus");
        s.setTerm("", "zed");
        s.setTerm("Y", "");
        s.setTerm("Bailey", "Bailey");
        same(s.settings().terms, List.of(new Tidy.Term("K2 Plus", ""), new Tidy.Term("Bailey", "bay lee"), new Tidy.Term("zed", "")));
        same(s.config().getString("token"), "t");
        s.set("opacity", 40);
        s.reset(new JSONArray("['opacity','terms']"));
        same(List.of(s.settings().num("opacity"), s.settings().terms.size(), s.settings().text("token")), List.of(100, 3, "t"));
        // A later setup file changes only what it names. One with a single setting once erased a user's dictionary.
        Files.writeString(new File(outside, "setup.json").toPath(), "{\"opacity\":47}");
        same(List.of(s.settings().num("opacity"), s.settings().terms.size(), s.settings().text("token")), List.of(47, 3, "t"));
        same(s.speechModel(s.settings()) == null && s.cleanupModel(s.settings()) == null, true);
        Files.createFile(new File(outside, "a.gguf").toPath());
        Files.createFile(new File(outside, "backup.gguf").toPath());
        same(s.cleanupModel(s.settings()).getName(), "backup.gguf");
        s.set("backup", new File(outside, "a.gguf").getPath());
        same(s.cleanupModel(s.settings()).getName(), "a.gguf");
        long now = 10 * 24 * 3600;
        s.history(now - 7 * 24 * 3600, new JSONObject().put("text", "old"));
        s.history(now - 120, new JSONObject().put("heard", "um hi").put("text", "Hi.\n- \"a\""));
        s.history(now, new JSONObject().put("text", "B"));
        same(s.takes(now).length(), 2);
        same(s.takes(now).getJSONObject(0).getString("text"), "Hi.\n- \"a\"");
        s.forget(now, now, "not this");
        s.forget(now, now - 120, "Hi.\n- \"a\"");
        same(s.takes(now).length(), 1);
        s.set("days", 0);
        s.history(now, new JSONObject().put("text", "C"));
        s.set("days", 7);
        same(s.takes(now).length(), 0);
        s.clearHistory();
        same(s.takes(now).length(), 0);

        same(Look.ink(Look.BLACK, Look.WHITE), Look.WHITE);
        same(Look.ink(Look.WHITE, Look.WHITE), Look.BLACK);
        same(Look.ink(0xFF123A3F, 0xFFF2A638), 0xFFF2A638);
        for (int c = 0; c < 0x1000000; c += 0x010F0B) {
            if (Look.contrast(c, Look.ink(c, 0xFFF2A638)) < 4.2) throw new AssertionError("marks too faint on " + Integer.toHexString(c));
        }
        same(Look.loud(.004f), 0f);
        same(Look.loud(1), 1f);
        System.out.println("checks passed");
        System.exit(0);
    }

    private static Config config(String gateway) throws Exception {
        return new Config(new JSONObject().put("gateway", gateway).put("token", "k").put("api", "fernsay"));
    }

    private static void ahead() {
        java.util.function.BiFunction<Float, Float, float[]> sound = (loud, s) -> {
            float[] x = new float[(int) (s * Recorder.RATE)];
            java.util.Arrays.fill(x, loud);
            return x;
        };
        float[] all = new float[20 * Recorder.RATE];
        int at = 0;
        for (float[] x : new float[][] {sound.apply(.5f, 9f), sound.apply(.01f, 1f), sound.apply(.5f, 2f), sound.apply(.01f, 1f), sound.apply(.5f, 1f)}) {
            System.arraycopy(x, 0, all, at, x.length);
            at += x.length;
        }
        int cut = Ahead.pause(all, 0, at);
        same(cut > 12 * Recorder.RATE && cut < 13 * Recorder.RATE, true);
        same(Ahead.pause(all, cut, at), -1);
        same(Ahead.pause(all, 0, 9 * Recorder.RATE), -1);
        same(Ahead.cuts(all).size() + Ahead.cuts(new float[0]).size(), 0);
        float[] more = java.util.Arrays.copyOf(all, 33 * Recorder.RATE);
        java.util.Arrays.fill(more, at, more.length, .5f);
        same(Ahead.cuts(more).size(), 1);
        cut = Ahead.cuts(more).get(0);
        same(cut > 12 * Recorder.RATE && cut < 13 * Recorder.RATE, true);
        same(split(2, .2, 2, .4, 2), 440);
        same(phrases(2, .4, 2, .2, 2, .6, 1), List.of(220, 690, 820));
        same(phrases(.5, .4, 2, .4, .5), List.of(380));
        same(phrases(), List.of(0));
        same(split(2, .2, 2, .4, .5), 210);
        same(split(2, .08, 2), -1);
        same(split(0, 2, 2, 2), -1);
        same(Ahead.split(new float[0]), -1);
        float[] ten = new float[15 * Recorder.RATE];
        Arrays.fill(ten, 0, 10 * Recorder.RATE, .5f);
        same(Ahead.sparse(ten, "word ".repeat(14)) && !Ahead.sparse(ten, "word ".repeat(16)) && !Ahead.sparse(new float[0], ""), true);
        same(Ahead.whole("word ".repeat(19) + "end.") && !Ahead.whole("word ".repeat(30)) && !Ahead.whole("Short one."), true);
        same(Ahead.corrects("No, wait. On Tuesday.") && Ahead.corrects("I mean three") && Ahead.corrects("Scratch that."), true);
        same(Ahead.corrects("Now we go") || Ahead.corrects("I meant it") || Ahead.corrects(""), false);
        same(Ahead.join("A.", "B.") + Ahead.join("", "B.") + Ahead.join("A.", ""), "A. B.B.A.");
        same(Ahead.join("We need:\n- Tape", "Then we go."), "We need:\n- Tape\nThen we go.");
        same(Ahead.join("Do this.", "1. Open it."), "Do this.\n1. Open it.");
        same(Ahead.join("I agree.", "Dr. Lee is in."), "I agree. Dr. Lee is in.");
    }

    private static void addresses() throws Exception {
        same(Net.place(" 127.0.0.1 ", true).url(), "http://127.0.0.1:8770");
        String[][] all = {
            {"192.168.1.20:11434", "http://192.168.1.20:11434/v1 true"}, {"http://10.0.0.2:1234/v1/", "http://10.0.0.2:1234/v1 true"},
            {"HTTP://localhost:8080/v1/chat/completions", "http://localhost:8080/v1 true"}, {"100.101.102.103:8000", "http://100.101.102.103:8000/v1 true"},
            {"[fd00::5]:8000", "http://[fd00::5]:8000/v1 true"}, {"https://192.168.1.20", "https://192.168.1.20:443/v1 true"}, {"8.8.8.8", "https://8.8.8.8:443/v1 false"},
            {"https://8.8.8.8/api/v1", "https://8.8.8.8:443/api/v1 false"}, {"https://8.8.8.8/v1beta/openai/models", "https://8.8.8.8:443/v1beta/openai false"}};
        for (String[] a : all) same(Net.place(a[0], false).url() + " " + Net.place(a[0], false).home(), a[1]);
        for (String a : new String[] {"", "not an address", "::what::", "a@127.0.0.1", "127.0.0.1:0", "127.0.0.1:99999", "http://", "127.0.0.1\r\nX: y", "http://8.8.8.8:8000", "http://100.128.0.1"}) {
            fails(() -> Net.place(a, false));
        }
    }

    /** Other model servers: the same prompt, the fields that some of them reject, thoughts, and lists of models. */
    private static void servers(JSONObject prompt) throws Exception {
        String raw = "um whats the capital of peru", no = "{\"error\":{\"message\":\"Unrecognized request argument\"}}", fine = chat("Hello there.", "stop");
        List<String> asked = new java.util.concurrent.CopyOnWriteArrayList<>();
        int port = serve(asked, 400, no, 400, no, 200, chat("What's the capital of Peru?", "stop"), 200, chat("Lima, which lies on the coast.", "stop"), 400, no, 400, no);
        Config me = other(port, "qwen/qwen3-8b");
        same(Tidy.remote(raw, Rules.Near.NONE, me, prompt), "What's the capital of Peru?");
        same(Tidy.remote(raw, Rules.Near.NONE, me, prompt), raw);
        List<String> has = asked.stream().map(r -> (r.contains("reasoning_effort") ? "r" : "") + (r.contains("chat_template_kwargs") ? "c" : "") + (r.contains("temperature") ? "t" : "")).toList();
        same(has, List.of("rct", "ct", "t", "t"));
        JSONObject body = new JSONObject(asked.get(0));
        same(body.getString("model"), "qwen/qwen3-8b");
        same(body.getJSONArray("messages").getJSONObject(body.getJSONArray("messages").length() - 1).getString("content"), "<dictation>" + raw + "</dictation>");
        List<String> last = new java.util.concurrent.CopyOnWriteArrayList<>();
        same(Tidy.remote("thanks shivon", new Rules.Near("Outlook", "email", "From: Siobhan"), other(serve(last, 200, chat("Thanks Siobhan.", "stop")), "m"), prompt), "Thanks Siobhan.");
        body = new JSONObject(last.get(0));
        same(body.getJSONArray("messages").getJSONObject(body.getJSONArray("messages").length() - 1).getString("content"), "<app>Outlook (email)</app>\n<before>From: Siobhan</before>\n<dictation>thanks shivon</dictation>");
        try {
            Tidy.remote("hi", Rules.Near.NONE, me, prompt);
            throw new AssertionError("should have failed");
        } catch (java.io.IOException e) {
            same(Tidy.trouble(e, false), "The server refused (status 400): Unrecognized request argument");
        }
        same(Tidy.remote("hi", Rules.Near.NONE, other(serve(200, chat("<think>\\nHe says hi.\\n</think>\\n\\nHi.", "stop")), ""), prompt), "Hi.");
        fails(() -> Tidy.remote("hi", Rules.Near.NONE, other(serve(200, chat("<think>He says", "stop")), ""), prompt));
        String two = "{\"data\":[{\"id\":\"a\"},{\"id\":\"x/b\"}]}";
        same(Tidy.models(other(serve(200, two), "")), List.of("a", "x/b"));
        for (Object[] c : new Object[][] {{"", "choose a model", 200, two}, {"gone", "choose a model", 200, two}, {"a", "no model yet", 200, "{\"data\":[]}"},
                {"a", "Connected. It answered in", 200, two, 200, fine, 200, fine}, {"a", "Connected. It answered in", 404, "", 200, fine, 200, fine},
                {"a", "key or password", 401, "{}"}, {"a", "model 'a' not found", 200, two, 404, "{\"error\":\"model 'a' not found\"}"}}) {
            String said = Tidy.test(other(serve(new java.util.ArrayList<>(), java.util.Arrays.copyOfRange(c, 2, c.length)), (String) c[0]), prompt);
            if (!said.contains((String) c[1])) throw new AssertionError(c[1] + ": " + said);
        }
        // A server that is still loading keeps its request, and gets no second one meanwhile.
        var s = com.sun.net.httpserver.HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        var through = new java.util.concurrent.CompletableFuture<Boolean>();
        var count = new java.util.concurrent.atomic.AtomicInteger();
        s.createContext("/", x -> {
            count.incrementAndGet();
            try {
                Thread.sleep(2300);
                x.sendResponseHeaders(200, fine.length());
                x.getResponseBody().write(fine.getBytes(StandardCharsets.UTF_8));
                x.close();
                through.complete(true);
            } catch (Exception e) {
                through.complete(false);
            }
        });
        s.start();
        Config slow = new Config(new JSONObject().put("gateway", "127.0.0.1:" + s.getAddress().getPort()).put("server_wait", 10));
        same(List.of(Tidy.knock(slow, prompt), Tidy.knock(slow, prompt), through.get(), count.get()), List.of(false, false, true, 1));
    }

    private static Config other(int port, String model) throws Exception {
        return new Config(new JSONObject().put("gateway", "127.0.0.1:" + port).put("server_model", model));
    }

    private static String chat(String text, String why) {
        return "{\"choices\":[{\"finish_reason\":\"" + why + "\",\"message\":{\"content\":\"" + text + "\"}}]}";
    }

    private static int serve(int status, String reply) throws Exception {
        return serve(new java.util.ArrayList<>(), status, reply);
    }

    /** Answers with each status and reply in turn, and then with the last one. Puts what it was asked into `asked`. */
    private static int serve(List<String> asked, Object... replies) throws Exception {
        var s = com.sun.net.httpserver.HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        var at = new java.util.concurrent.atomic.AtomicInteger();
        s.createContext("/", x -> {
            asked.add(new String(x.getRequestBody().readAllBytes(), StandardCharsets.UTF_8));
            int i = Math.min(at.getAndIncrement(), replies.length / 2 - 1) * 2;
            byte[] b = ((String) replies[i + 1]).getBytes(StandardCharsets.UTF_8);
            x.sendResponseHeaders((Integer) replies[i], b.length == 0 ? -1 : b.length);
            x.getResponseBody().write(b);
            x.close();
        });
        s.start();
        return s.getAddress().getPort();
    }

    private static void same(Object got, Object want) {
        if (!got.equals(want)) throw new AssertionError("got " + got + ", want " + want);
    }

    private interface Try { void run() throws Exception; }

    private static void fails(Try t) throws Exception {
        try {
            t.run();
        } catch (java.io.IOException | org.json.JSONException e) {
            return;
        }
        throw new AssertionError("should have failed");
    }
}
