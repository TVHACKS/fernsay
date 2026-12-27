package app.fernsay;

import android.content.Context;
import android.content.pm.PackageManager;
import android.os.LocaleList;
import android.os.SystemClock;
import android.util.Log;
import android.view.inputmethod.InputMethodManager;
import android.view.inputmethod.InputMethodSubtype;
import com.k2fsa.sherpa.onnx.OfflineModelConfig;
import com.k2fsa.sherpa.onnx.OfflineRecognizer;
import com.k2fsa.sherpa.onnx.OfflineRecognizerConfig;
import com.k2fsa.sherpa.onnx.OfflineStream;
import com.k2fsa.sherpa.onnx.OfflineTransducerModelConfig;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import org.json.JSONException;
import org.json.JSONObject;

/** From a recording to finished text. */
final class Pipeline {
    private final Context context;
    private final Store store;
    private final Backup backup;
    private OfflineRecognizer speech; // used by one thread only, like the four below
    private String loaded = ""; // the model, cores and letters of `speech`
    private int allowed; // the letters it may write, see Letters
    private final List<Part> parts = new ArrayList<>(); // what is already done of the running dictation
    private int done; // how many samples that was
    private final ExecutorService cleaner = Executors.newSingleThreadExecutor();
    private final JSONObject apps; // shared/apps.json
    private volatile Rules.Near near = Rules.Near.NONE; // where the running dictation goes
    private volatile String by = "";
    String last = ""; // timings of the last dictation, without its text
    boolean keep = true; // whether dictations go into the history

    Pipeline(Context c) {
        context = c;
        store = Store.of(c);
        try {
            backup = new Backup(c, new JSONObject(new String(c.getAssets().open("prompt.json").readAllBytes(), StandardCharsets.UTF_8)));
            apps = new JSONObject(new String(c.getAssets().open("apps.json").readAllBytes(), StandardCharsets.UTF_8));
            Sounds.load(c.getAssets().open("words.txt"));
            store.history(now(), null);
        } catch (IOException | JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    static long now() {
        return System.currentTimeMillis() / 1000;
    }

    void stop() {
        cleaner.shutdownNow();
        backup.stop();
    }

    String testHere() throws InterruptedException {
        return backup.test(store.settings());
    }

    /** The app and the text in front of the cursor for the next dictation. */
    void nearby(String app, String before) {
        try {
            near = app == null ? Rules.Near.NONE : new Rules.Near(name(app), Rules.kind(apps, app), before);
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    /** While you talk: is the server's model answering? If not, get the one on this phone ready. `here` leaves the server out. */
    boolean findCleaner(boolean here) throws InterruptedException {
        Config set = store.settings();
        if (set.server() && !here) {
            try {
                if (Tidy.knock(set, backup.prompt)) return true;
                Log.i("Fernsay", "server is loading its model");
            } catch (IOException | JSONException e) {
                Log.i("Fernsay", "server not available: " + e.getMessage());
            }
        }
        if (!set.here()) return false;
        try {
            backup.warm(set, near);
        } catch (IOException e) {
            Log.w("Fernsay", "backup not available: " + e.getMessage());
        }
        return false;
    }

    /** The alphabets the speech model may write, by the setting, the languages of the phone and the one the keyboard is set to. A
     * Russian keyboard that is only installed does not count: people who have one also speak English. */
    private int letters(Config set) {
        int device = 0;
        LocaleList mine = context.getResources().getConfiguration().getLocales();
        for (int i = 0; i < mine.size(); i++) device |= Letters.ofLanguage(mine.get(i).toLanguageTag());
        InputMethodSubtype now = context.getSystemService(InputMethodManager.class).getCurrentInputMethodSubtype();
        if (now != null) device |= Letters.ofLanguage(now.getLanguageTag());
        return Letters.allowed(set.on("mixed"), device);
    }

    /** Loads the speech model the settings name, when it is not loaded yet. */
    void loadSpeech() {
        Config set = store.settings();
        File dir = store.speechModel(set);
        allowed = letters(set);
        String want = dir + " " + set.num("speech_cores") + " " + allowed;
        if (speech != null && want.equals(loaded)) return;
        if (speech != null) speech.release();
        speech = null;
        if (dir == null) return;
        OfflineTransducerModelConfig t = new OfflineTransducerModelConfig();
        t.setEncoder(new File(dir, "encoder.int8.onnx").getPath());
        t.setDecoder(new File(dir, "decoder.int8.onnx").getPath());
        t.setJoiner(Letters.joiner(dir, allowed).getPath());
        OfflineModelConfig m = new OfflineModelConfig();
        m.setTransducer(t);
        m.setTokens(new File(dir, "tokens.txt").getPath());
        m.setModelType("nemo_transducer");
        m.setNumThreads(set.num("speech_cores"));
        OfflineRecognizerConfig c = new OfflineRecognizerConfig();
        c.setModelConfig(m);
        speech = new OfflineRecognizer(null, c);
        loaded = want;
    }

    private String hear(float[] audio) {
        List<Integer> ends = Ahead.cuts(audio);
        ends.add(audio.length);
        StringBuilder raw = new StringBuilder();
        int from = 0;
        for (int end : ends) {
            raw.append(piece(from == 0 && end == audio.length ? audio : Arrays.copyOfRange(audio, from, end)).text).append(' ');
            from = end;
        }
        return raw.toString().replace("  ", " ").trim();
    }

    private record Piece(String text, boolean other) { }

    /** What was said in one piece, and whether some of it was in a language that is not used here. That part is cut off at the
     * pauses and left out. The model can also skip such speech and the words around it, so a piece with few words is searched too. */
    private Piece piece(float[] audio) {
        if (allowed == Letters.ALL) return new Piece(mixed(audio), false);
        String text = decode(audio);
        boolean other = Letters.other(text, allowed);
        if (!other && !Ahead.sparse(audio, text)) return new Piece(text, false);
        int at = Ahead.split(audio);
        if (at < 0) return new Piece(Letters.without(text, allowed), other);
        Piece a = piece(Arrays.copyOfRange(audio, 0, at)), b = piece(Arrays.copyOfRange(audio, at, audio.length));
        // Without a sign of that language, words found only in the halves are noise.
        return other || a.other || b.other ? new Piece((a.text + " " + b.text).trim(), true) : new Piece(text, false);
    }

    private static final class Run {
        int from, to, phrases = 1, of;
        String text;
    }

    /** Several languages: phrases next to each other in the same letters are heard once more together, which reads better. When
     * words get lost that way, they were in two languages after all, and the phrases stay as they were. */
    private String mixed(float[] audio) {
        List<Run> runs = new ArrayList<>();
        int from = 0;
        for (int end : Ahead.phrases(audio)) {
            Run now = new Run(), last = runs.isEmpty() ? null : runs.get(runs.size() - 1);
            now.from = from;
            now.to = from = end;
            now.text = decode(Arrays.copyOfRange(audio, now.from, end));
            now.of = Letters.main(now.text);
            if (last == null || now.of >= 0 && last.of >= 0 && now.of != last.of) {
                runs.add(now);
                continue;
            }
            last.to = end;
            last.phrases++;
            last.text = (last.text + " " + now.text).trim();
            if (now.of >= 0) last.of = now.of;
        }
        StringBuilder all = new StringBuilder();
        for (Run r : runs) {
            String whole = r.phrases > 1 ? decode(Arrays.copyOfRange(audio, r.from, r.to)) : "";
            all.append(r.phrases > 1 && Ahead.words(whole) * 100 >= Ahead.words(r.text) * 85 ? whole : r.text).append(' ');
        }
        return all.toString().trim();
    }

    private String decode(float[] audio) {
        OfflineStream s = speech.createStream();
        s.acceptWaveform(audio, Recorder.RATE);
        speech.decode(s);
        String text = speech.getResult(s).getText().trim();
        s.release();
        return text;
    }

    /** Some sentences of a dictation: as heard, with the dictionary's words, and the cleanup that is running. */
    private record Part(String raw, String heard, Future<String> clean) { }

    /** Starts the cleanup of what was heard. A correction is cleaned together with what it corrects. */
    private void add(String raw, Config set, boolean server) {
        String heard = Tidy.prepare(raw, set, near);
        boolean every = heard.toLowerCase(Locale.ROOT).startsWith("scratch all");
        for (boolean more = Ahead.corrects(heard); more && !parts.isEmpty(); more = every) {
            Part before = parts.remove(parts.size() - 1);
            before.clean.cancel(false);
            raw = before.raw + " " + raw;
            heard = before.heard + " " + heard;
        }
        String text = Tidy.takeBack(heard);
        parts.add(new Part(raw, heard, cleaner.submit(() -> clean(text, set, server))));
    }

    private String clean(String heard, Config set, boolean server) throws InterruptedException {
        if (heard.isBlank()) return "";
        try {
            if (server) {
                String text = Tidy.remote(heard, near, set, backup.prompt);
                by = "server";
                return text;
            }
        } catch (IOException | JSONException e) {
            Log.w("Fernsay", "server stopped answering: " + e.getMessage());
        }
        try {
            if (set.here()) {
                if (server) backup.warm(set, near);
                String text = backup.tidy(heard, near, set);
                by = "this phone";
                return text;
            }
        } catch (IOException | JSONException e) {
            Log.w("Fernsay", "inserted as spoken: " + e.getMessage());
        }
        by = "as spoken";
        return heard;
    }

    /** While you talk, and when this phone does the cleanup: gets finished sentences out of the way. */
    void follow(Recorder rec, Future<Boolean> ready) throws InterruptedException {
        parts.clear();
        done = 0;
        Config set = store.settings();
        if (!set.on("ahead") || !set.here()) return;
        loadSpeech();
        for (int tried = 0; speech != null && rec.on(); ) {
            int cut = server(ready, 0) == Boolean.FALSE ? rec.pause(done) : -1;
            if (cut <= tried) {
                Thread.sleep(400);
                continue;
            }
            tried = cut;
            String raw = hear(rec.part(done, cut));
            if (Ahead.whole(raw)) {
                add(raw, set, false);
                done = cut;
            }
        }
    }

    /** Whether the server answers, or null when that is not known within this many seconds. */
    private static Boolean server(Future<Boolean> ready, int seconds) throws InterruptedException {
        try {
            return ready.get(seconds, TimeUnit.SECONDS);
        } catch (TimeoutException e) {
            return null;
        } catch (ExecutionException e) {
            return false;
        }
    }

    /** Recording to finished text. Null when there was no speech, empty when the speaker took it all back. `app` is the package you spoke into, or null. */
    String write(float[] audio, Future<Boolean> ready, String app) throws InterruptedException {
        long t0 = SystemClock.elapsedRealtime();
        Config set = store.settings();
        if (audio == null) throw new IllegalStateException("The microphone is not available");
        float loudest = 0;
        for (float s : audio) loudest = Math.max(loudest, Math.abs(s));
        if (audio.length < Recorder.RATE / 5 || loudest < set.num("quiet") / 1000f) return null;
        loadSpeech();
        if (speech == null) throw new IllegalStateException("The speech model is missing");
        String rest = audio.length - done < Recorder.RATE / 5 ? "" : hear(done == 0 ? audio : Arrays.copyOfRange(audio, done, audio.length));
        long t1 = SystemClock.elapsedRealtime();
        if (!rest.isEmpty()) {
            // Loading the backup from cold can take long. Text as spoken beats waiting for that.
            Boolean server = server(ready, 3);
            add(rest, server == null ? asSpoken(set) : set, Boolean.TRUE.equals(server) && parts.isEmpty());
        }
        if (parts.isEmpty()) return null;
        String raw = "", text = "";
        for (Part p : parts) {
            raw = Ahead.join(raw, p.raw);
            try {
                text = Ahead.join(text, p.clean.get());
            } catch (ExecutionException e) {
                text = Ahead.join(text, p.heard);
            }
        }
        if (!set.text("source").equals("off")) text = Rules.fit(text, near);
        int early = parts.size() - 1;
        parts.clear();
        done = 0;
        last = "speech " + (t1 - t0) + " ms, cleanup " + (SystemClock.elapsedRealtime() - t1) + " ms, " + by + (early > 0 ? ", " + early + " parts done early" : "");
        Log.i("Fernsay", last);
        try {
            JSONObject entry = new JSONObject().put("heard", raw).put("text", text.isEmpty() ? raw : text).put("secs", audio.length / (double) Recorder.RATE).put("ms", SystemClock.elapsedRealtime() - t0);
            if (app != null) entry.put("exe", app).put("app", name(app));
            if (keep) store.history(now(), entry);
        } catch (IOException | JSONException e) {
            Log.w("Fernsay", "history not saved: " + e.getMessage());
        }
        return text;
    }

    /** The same settings without any cleanup. */
    private static Config asSpoken(Config set) {
        try {
            Config off = new Config(new JSONObject(set.all().toString()).put("source", "off"));
            off.terms.addAll(set.terms);
            return off;
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    private String name(String app) {
        try {
            PackageManager all = context.getPackageManager();
            return all.getApplicationLabel(all.getApplicationInfo(app, 0)).toString();
        } catch (PackageManager.NameNotFoundException e) {
            return "";
        }
    }
}
