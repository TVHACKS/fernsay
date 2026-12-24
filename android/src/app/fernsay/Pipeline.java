package app.fernsay;

import android.content.Context;
import android.content.pm.PackageManager;
import android.os.SystemClock;
import android.util.Log;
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
    private String loaded = ""; // the model and cores of `speech`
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

    /** Loads the speech model the settings name, when it is not loaded yet. */
    void loadSpeech() {
        Config set = store.settings();
        File dir = store.speechModel(set);
        String want = dir + " " + set.num("speech_cores");
        if (speech != null && want.equals(loaded)) return;
        if (speech != null) speech.release();
        speech = null;
        if (dir == null) return;
        OfflineTransducerModelConfig t = new OfflineTransducerModelConfig();
        t.setEncoder(new File(dir, "encoder.int8.onnx").getPath());
        t.setDecoder(new File(dir, "decoder.int8.onnx").getPath());
        t.setJoiner(new File(dir, "joiner.int8.onnx").getPath());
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
            OfflineStream s = speech.createStream();
            s.acceptWaveform(from == 0 && end == audio.length ? audio : Arrays.copyOfRange(audio, from, end), Recorder.RATE);
            speech.decode(s);
            raw.append(speech.getResult(s).getText().trim()).append(' ');
            s.release();
            from = end;
        }
        return raw.toString().replace("  ", " ").trim();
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
