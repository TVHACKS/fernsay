package app.fernsay;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Dictionary fixes, and tidying by the server's model or the one on this phone. Same rules as windows/src/cleanup.rs. */
final class Tidy {
    record Term(String word, String heard) {}

    /** Writes the dictionary's words where something sounds like them. Older entries may also hold a misheard form to replace. */
    static String fixTerms(String text, List<Term> terms) {
        for (Term t : terms) {
            if (t.heard.isBlank()) continue;
            text = Pattern.compile("(?<![\\p{L}\\p{N}])" + Pattern.quote(t.heard.trim()) + "(?![\\p{L}\\p{N}])", Pattern.CASE_INSENSITIVE | Pattern.UNICODE_CASE)
                    .matcher(text).replaceAll(Matcher.quoteReplacement(t.word));
        }
        return Sounds.fix(text, terms.stream().map(Term::word).toList());
    }

    /** What the rules can do before the model reads it: no "um", the dictionary's words, and the names from the text nearby. */
    static String prepare(String raw, Config set, Rules.Near near) {
        return set.text("source").equals("off") ? fixTerms(raw, set.terms) : Rules.spell(fixTerms(Rules.unfill(raw), set.terms), near);
    }

    private static final Pattern END = Pattern.compile("(?<=[.?!])(?<!\\b(?i:dr|mr|mrs|ms|st|vs)\\.)\\s+");
    private static final Pattern UNDO = Pattern.compile("(?:(?:no|oh|ok|okay|wait|sorry|actually)[ ,]+)*(scratch (?:that|the) last (?:part|sentence)|scratch (?:all of that|all that|everything)|scratch that|strike that)"
            + "(?![\\p{L}\\p{N} '])[.,!?;: ]*(.*)", Pattern.CASE_INSENSITIVE | Pattern.DOTALL);

    /** Deletes what "Scratch that" at the start of a sentence takes back. Everything less clear is up to the model.
     * Same rules as windows/src/cleanup.rs, and shared/undo-cases.json checks both. */
    static String takeBack(String text) {
        List<String> kept = new ArrayList<>();
        boolean found = false;
        for (String s : END.split(text.trim())) {
            Matcher m = UNDO.matcher(s);
            if (!m.matches()) {
                kept.add(s);
                continue;
            }
            found = true;
            if (m.group(1).toLowerCase(Locale.ROOT).matches("scratch (all|every).*")) kept.clear();
            else if (!kept.isEmpty()) kept.remove(kept.size() - 1);
            String rest = m.group(2);
            if (!rest.isEmpty()) kept.add(rest.substring(0, 1).toUpperCase(Locale.ROOT) + rest.substring(1));
        }
        return found ? String.join(" ", kept) : text;
    }

    private static JSONArray words(List<Term> terms) {
        JSONArray a = new JSONArray();
        for (Term t : terms) if (a.length() < 200 && t.word.length() <= 60) a.put(t.word);
        return a;
    }

    private static int count(String text) {
        return text.trim().split("\\s+").length;
    }

    /** Whether the server at the address is Fernsay's own program, and not a model server. */
    private static boolean own(Config set) {
        return set.text("api").equals("fernsay");
    }

    /** Milliseconds that the server may take for this text. Fernsay's own program gives up after 1.5 s plus 1 s per 80 words
     * itself, and may wait 0.5 s for its turn. Other servers can be slower than the machine it was made for. */
    private static int limit(Config set, String text) {
        return 100 * set.num("server_wait") + 1000 * count(text) / (own(set) ? 80 : 20);
    }

    private static Net.Place place(Config set) throws IOException {
        if (set.text("gateway").isBlank()) throw new Net.Wrong("no address");
        return Net.place(set.text("gateway"), own(set));
    }

    /** The servers that are still loading their model. */
    private static final Set<String> WAKING = ConcurrentHashMap.newKeySet();

    /** The whole prompt, to load the model and warm it up. One token is enough: small models chat when they get a greeting. */
    private static JSONObject hello(Config set, JSONObject prompt) throws JSONException {
        return prompt(set, prompt, "hello there", Rules.Near.NONE).put("max_tokens", 1);
    }

    /** Asks the server for a sign of life. False when its model is still loading; an exception when it does not answer. */
    static boolean knock(Config set, JSONObject prompt) throws IOException, JSONException, InterruptedException {
        int limit = limit(set, "");
        if (own(set)) {
            remote("hello there", Rules.Near.NONE, set, prompt, limit);
            return true;
        }
        Net.Place at = place(set);
        String key = set.text("token"), model = set.text("server_model");
        if (!at.home()) {
            // Services charge for each word, so they get one instead of the whole prompt.
            chat(at, key, model, new JSONObject().put("max_tokens", 1).put("messages", new JSONArray().put(message("user", "Hi"))), limit);
            return true;
        }
        // At home the whole prompt gets the model loaded and warm. Some servers stop loading when the app hangs up, so this
        // request goes on by itself when it takes longer, and this phone does the cleanup until it is through.
        String name = at + " " + model;
        if (!WAKING.add(name)) return false;
        JSONObject body = hello(set, prompt);
        CompletableFuture<Boolean> told = new CompletableFuture<>();
        new Thread(() -> {
            try {
                chat(at, key, model, body, 180_000);
                told.complete(true);
            } catch (IOException | JSONException e) {
                told.completeExceptionally(e);
            } finally {
                WAKING.remove(name);
            }
        }).start();
        try {
            return told.get(limit, TimeUnit.MILLISECONDS);
        } catch (TimeoutException e) {
            return false;
        } catch (ExecutionException e) {
            throw new IOException(e.getCause());
        }
    }

    /** The names of the models that the server has. */
    static List<String> models(Config set) throws IOException, JSONException {
        List<String> out = new ArrayList<>();
        if (own(set)) return out;
        JSONArray all = Net.ask(place(set), "/models", set.text("token"), null, 10_000).getJSONArray("data");
        for (int i = 0; i < all.length(); i++) if (!all.getJSONObject(i).optString("id").isEmpty()) out.add(all.getJSONObject(i).getString("id"));
        return out;
    }

    /** What the "Test" button says about the server. */
    static String test(Config set, JSONObject prompt) {
        try {
            Net.Place at = place(set);
            if (!own(set)) {
                try {
                    List<String> all = models(set);
                    if (all.isEmpty()) return "Connected, but this server has no model yet.";
                    if (!all.contains(set.text("server_model"))) return "Connected. Now choose a model.";
                } catch (Net.Refused e) {
                    if (e.status == 401 || e.status == 403 || e.status >= 500) throw e; // not every server has a list
                }
            }
            int most = own(set) ? 5000 : 90_000;
            String text = "um so I think we should meet at three no wait at four tomorrow";
            long t = System.nanoTime();
            // This can include loading the model.
            if (own(set)) remote("hello there", Rules.Near.NONE, set, prompt, most);
            else chat(at, set.text("token"), set.text("server_model"), hello(set, prompt), most);
            long first = (System.nanoTime() - t) / 1_000_000;
            t = System.nanoTime();
            remote(text, Rules.Near.NONE, set, prompt, most);
            long took = (System.nanoTime() - t) / 1_000_000, waits = limit(set, text);
            String said = "Connected. It answered in " + took + " ms.";
            if (took > waits) {
                said = String.format(Locale.ROOT, "Connected, but it took %.1f s to answer. Fernsay waits %.1f s, so this phone will do the cleanup. Try a smaller model, or raise \"Wait for the server at most\" under Advanced.", took / 1000f, waits / 1000f);
            } else if (first > 2 * waits) {
                said += " Loading the model took " + first / 1000 + " s. While it loads, this phone does the cleanup.";
            }
            return at.home() ? said : said + " The text you dictate goes to this service.";
        } catch (JSONException e) {
            return "Something else answered at this address.";
        } catch (IOException e) {
            return trouble(e, own(set));
        }
    }

    /** An error in words that help. */
    static String trouble(IOException e, boolean own) {
        if (e instanceof Wordy) return "Connected, but this model wrote far too much for one sentence. Choose another one: models that think first and very small models often do not work.";
        if (e instanceof Net.Wrong) {
            return switch (String.valueOf(e.getMessage())) {
                case "no address" -> "Type the server's address first.";
                case "not safe" -> "This address is outside your home network, so it has to start with https://. Otherwise others could read your text and key on the way.";
                case "key" -> "The key has characters in it that no key has. Copy it again.";
                default -> "This address does not work. It should look like " + (own ? "192.168.1.20:8770." : "192.168.1.20:11434 or https://example.com/v1.");
            };
        }
        if (e instanceof Net.Refused r) {
            String said = String.valueOf(r.getMessage());
            return switch (r.status) {
                case 401, 403 -> "The server is there, but the key or password is wrong or missing.";
                case 402, 429 -> "The service refused: too many requests, or no credit left. " + said;
                case 503 -> "Connected, but its model is busy or not loaded. Until it is back, this phone does the cleanup.";
                default -> said.isEmpty() ? "Something else answered at this address (status " + r.status + ")." : "The server refused (status " + r.status + "): " + said;
            };
        }
        return "No answer. Check the address, that the server is running, and that this phone is on the same network or VPN.";
    }

    /** Has the server tidy the transcript. Any exception means: use the model on this phone. */
    static String remote(String text, Rules.Near near, Config set, JSONObject prompt) throws IOException, JSONException {
        return remote(text, near, set, prompt, limit(set, text));
    }

    private static String remote(String text, Rules.Near near, Config set, JSONObject prompt, int limit) throws IOException, JSONException {
        Net.Place at = place(set);
        if (!own(set)) return checked(text, near, chat(at, set.text("token"), set.text("server_model"), prompt(set, prompt, text, near), limit), prompt, set);
        JSONObject body = new JSONObject().put("text", text).put("terms", words(set.terms));
        if (!set.text("system").isBlank()) body.put("system", set.text("system"));
        if (!near.equals(Rules.Near.NONE)) body.put("near", new JSONObject().put("app", near.app()).put("kind", near.kind()).put("before", near.before()));
        if (set.num("keep") != 70) body.put("keep", set.num("keep"));
        return Net.ask(at, "/v1/clean", set.text("token"), body, limit).getString("text");
    }

    /** Tidies with the model server on this phone. */
    static String local(int port, String key, JSONObject prompt, String text, Rules.Near near, Config set, boolean muesli) throws IOException, JSONException {
        JSONObject ask = muesli ? muesli(set, prompt, text, near) : prompt(set, prompt, text, near);
        return checked(text, near, chat(new Net.Place("http://127.0.0.1:" + port + "/v1", true), key, "", ask, 1000 * set.num("device_wait")), prompt, set);
    }

    /** The instructions, the examples and the transcript. */
    private static JSONObject prompt(Config set, JSONObject prompt, String text, Rules.Near near) throws JSONException {
        JSONArray words = words(set.terms);
        String system = (set.text("system").isBlank() ? prompt.getString("system") : set.text("system")) + (words.length() == 0 ? "" : prompt.getString("terms") + join(words));
        JSONArray messages = new JSONArray().put(message("system", system));
        JSONArray shots = prompt.getJSONArray("shots");
        for (int i = 0; i < shots.length(); i++) {
            JSONArray shot = shots.getJSONArray(i);
            JSONObject at = shot.optJSONObject(2);
            messages.put(message("user", wrap(shot.getString(0), at == null ? Rules.Near.NONE : new Rules.Near(at.optString("app"), at.optString("kind"), at.optString("before")))));
            messages.put(message("assistant", shot.getString(1)));
        }
        messages.put(message("user", wrap(text, near)));
        return new JSONObject().put("max_tokens", 200 + 3 * count(text)).put("messages", messages);
    }

    /** The prompt that the Muesli models were trained on: all of it in one message, without examples. */
    static JSONObject muesli(Config set, JSONObject prompt, String text, Rules.Near near) throws JSONException {
        String rules = set.text("system").isBlank() ? prompt.getString("muesli") : set.text("system"), words = join(words(set.terms)), before = near.before().strip();
        String seen = before + (before.isEmpty() || words.isEmpty() ? "" : "\n") + words, at = "";
        if (!near.app().isEmpty() || !seen.isEmpty()) {
            String inner = "App: " + (near.app().isEmpty() ? "Unknown" : near.app()) + "\n" + (seen.isEmpty() ? "" : "OCR screen text: " + seen + "\n");
            if (inner.codePointCount(0, inner.length()) > 1200) inner = inner.substring(0, inner.offsetByCodePoints(0, 1200));
            at = "<APP-CONTEXT>\n" + inner + "</APP-CONTEXT>\n\n";
        }
        return new JSONObject().put("max_tokens", 200 + 3 * count(text)).put("messages", new JSONArray().put(message("user", rules + "\n\n" + at + text)));
    }

    /** What a request may do without, in the order it is left out when a server rejects it. The first two switch thinking off. */
    private static final List<List<String>> EXTRAS = List.of(List.of("reasoning_effort"), List.of("chat_template_kwargs"), List.of("temperature", "max_tokens"));
    /** How many of the extras each server and model did not take. */
    private static final Map<String, Integer> LEFT_OUT = new ConcurrentHashMap<>();

    /** The model answered, but was still writing when it had used up its tokens. */
    private static final class Wordy extends IOException { }

    /** Asks a model, by the OpenAI standard that most servers follow. Empty when the model wrote nothing. */
    private static String chat(Net.Place at, String key, String model, JSONObject body, int limit) throws IOException, JSONException {
        long until = System.nanoTime() + limit * 1_000_000L;
        String name = at.url() + " " + model;
        boolean one = body.optInt("max_tokens") == 1;
        body.put("temperature", 0).put("reasoning_effort", "none").put("chat_template_kwargs", new JSONObject().put("enable_thinking", false));
        if (!model.isEmpty()) body.put("model", model);
        JSONObject reply = null;
        for (int less = LEFT_OUT.getOrDefault(name, 0); reply == null; less++) {
            for (List<String> some : EXTRAS.subList(0, less)) some.forEach(body::remove);
            long left = (until - System.nanoTime()) / 1_000_000;
            if (left <= 0) throw new java.net.SocketTimeoutException();
            try {
                reply = Net.ask(at, "/chat/completions", key, body, left);
                LEFT_OUT.put(name, less);
            } catch (Net.Refused e) {
                if (less == EXTRAS.size() || e.status != 400 && e.status != 422) throw e;
            }
        }
        JSONObject choice = reply.getJSONArray("choices").getJSONObject(0);
        if (one) return "";
        if (choice.optString("finish_reason").equals("length")) throw new Wordy();
        JSONObject message = choice.getJSONObject("message");
        if (message.isNull("content")) throw new IOException("no text");
        String out = message.getString("content").trim();
        // Some servers put what the model thought in front of its answer.
        int end = out.lastIndexOf("</think>");
        if (end < 0 && out.startsWith("<think>")) throw new Wordy();
        return end < 0 ? out : out.substring(end + 8).trim();
    }

    /** The model's text, or the transcript itself when the model strayed from it. */
    private static String checked(String text, Rules.Near near, String out, JSONObject prompt, Config set) {
        return faithful(text, out, join(words(set.terms)), near.before(), prompt, set.num("keep")) ? out : text;
    }

    /** What the model gets for one dictation: where it goes, the text in front of the cursor, and the words. */
    private static String wrap(String t, Rules.Near near) {
        return (near.app().isEmpty() ? "" : "<app>" + near.app() + " (" + (near.kind().isEmpty() ? "other" : near.kind()) + ")</app>\n")
                + (near.before().isBlank() ? "" : "<before>" + near.before() + "</before>\n") + "<dictation>" + t + "</dictation>";
    }

    private static JSONObject message(String role, String content) throws JSONException {
        return new JSONObject().put("role", role).put("content", content);
    }

    private static String join(JSONArray a) {
        StringBuilder s = new StringBuilder();
        for (int i = 0; i < a.length(); i++) s.append(i == 0 ? "" : ", ").append(a.optString(i));
        return s.toString();
    }

    private static List<String> split(String t) {
        List<String> out = new ArrayList<>();
        for (String w : t.toLowerCase(Locale.ROOT).replaceAll("['’ʼ]", "").split("[^\\p{L}\\p{N}]+")) if (!w.isEmpty()) out.add(w);
        return out;
    }

    /** The words in fours, each with the three after it. */
    private static Set<List<String>> fours(List<String> w) {
        Set<List<String>> out = new HashSet<>();
        for (int i = 0; i + 4 <= w.size(); i++) out.add(List.copyOf(w.subList(i, i + 4)));
        return out;
    }

    /** Same rule as `faithful` in server/cleanup.py: false when the model answered, invented or dropped text. Names may come from
     * the text in front of the cursor, but not whole phrases. */
    static boolean faithful(String raw, String out, String terms, String before, JSONObject prompt, int keep) {
        List<String> said = split(raw), typed = split(out), near = split(before);
        Set<List<String>> copied = fours(typed);
        copied.retainAll(fours(near));
        copied.removeAll(fours(said));
        if (!copied.isEmpty()) return false;
        Set<String> spoken = new HashSet<>(said), skip = new HashSet<>();
        spoken.addAll(split(terms));
        spoken.addAll(near);
        JSONArray numbers = prompt.optJSONArray("numbers"), undo = prompt.optJSONArray("undo");
        for (int i = 0; i < numbers.length(); i++) skip.add(numbers.optString(i));
        String heard = " " + String.join(" ", said) + " ";
        boolean back = false, all = false;
        for (int i = 0; i < undo.length(); i++) {
            back |= heard.contains(" " + undo.optString(i) + " ");
            all |= heard.endsWith(" " + undo.optString(i) + " ");
        }
        if (typed.isEmpty()) return all; // nothing is left after "scratch that"
        typed.removeIf(w -> skip.contains(w) || w.chars().allMatch(Character::isDigit));
        if (typed.isEmpty() || (said.size() > 30 && typed.size() * 2 < said.size() && !back)) return false;
        return typed.stream().filter(spoken::contains).count() * 100 >= (long) typed.size() * keep;
    }
}
