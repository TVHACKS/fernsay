package app.fernsay;

import android.content.Context;
import android.content.SharedPreferences;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Iterator;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Settings and the text history, in the app's private folder. The screens and the button share one. */
final class Store {
    private static final long DAY = 24 * 3600;
    private final File dir, shared;

    private static Store one;

    static synchronized Store of(Context c) {
        if (one == null) {
            try (var in = c.getAssets().open("settings.json")) {
                Config.load(new String(in.readAllBytes(), StandardCharsets.UTF_8));
                one = new Store(c.getFilesDir(), c.getExternalFilesDir(null));
                // Until version 0.3 the button's look was kept apart.
                SharedPreferences old = c.getSharedPreferences("look", Context.MODE_PRIVATE);
                if (old.contains("color")) one.set("color", String.format("#%06x", old.getInt("color", 0) & 0xFFFFFF));
                if (old.contains("opacity")) one.set("opacity", old.getInt("opacity", 100));
                old.edit().clear().apply();
            } catch (IOException | JSONException e) {
                throw new IllegalStateException(e);
            }
        }
        return one;
    }

    private Config now;
    /** Runs after each change to the settings, on the thread that made it. */
    volatile Runnable changed = () -> { };

    Store(File dir, File shared) {
        this.dir = dir;
        this.shared = shared;
    }

    /** Speech model folders and cleanup model files, by name. */
    List<File> models(boolean speech) {
        File[] all = shared.listFiles(f -> speech ? new File(f, "tokens.txt").exists() : f.getName().endsWith(".gguf"));
        return all == null ? List.of() : Arrays.stream(all).sorted().toList();
    }

    /** What Fernsay downloads, the best one first. The others are from older versions. */
    private static final List<String> CLEANUP = List.of("cleanup-muesli.gguf", "backup.gguf");

    /** The chosen speech model, or the first one there is, or null. */
    File speechModel(Config set) {
        File mine = new File(set.text("model"));
        if (new File(mine, "tokens.txt").exists()) return mine;
        return models(true).stream().findFirst().orElse(null);
    }

    /** The chosen cleanup model for this phone, or the best one there is, or null. */
    File cleanupModel(Config set) {
        File mine = new File(set.text("backup"));
        if (mine.isFile()) return mine;
        for (String n : CLEANUP) if (new File(shared, n).exists()) return new File(shared, n);
        return models(false).stream().findFirst().orElse(null);
    }

    private static String read(File f) throws IOException {
        return f.exists() ? new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8) : "";
    }

    private static void write(File f, String text) throws IOException {
        File part = new File(f.getPath() + ".part");
        Files.write(part.toPath(), text.getBytes(StandardCharsets.UTF_8));
        Files.move(part.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING);
    }

    /** gateway, token and terms. A setup.json copied over by cable changes only the settings it names, and is removed. */
    synchronized JSONObject config() {
        try {
            File setup = new File(shared, "setup.json");
            if (setup.exists()) {
                JSONObject given = new JSONObject(read(setup));
                String kept = read(new File(dir, "config.json"));
                JSONObject all = kept.isEmpty() ? new JSONObject() : new JSONObject(kept);
                for (Iterator<String> i = given.keys(); i.hasNext();) {
                    String k = i.next();
                    all.put(k, given.get(k));
                }
                write(new File(dir, "config.json"), all.toString());
                Files.delete(setup.toPath());
            }
            return new JSONObject(read(new File(dir, "config.json")));
        } catch (IOException | JSONException e) {
            return new JSONObject();
        }
    }

    /** The settings as they are now, read again only after a change. */
    synchronized Config settings() {
        if (now == null || new File(shared, "setup.json").exists()) now = new Config(config());
        return now;
    }

    synchronized void save(JSONObject config) throws IOException {
        write(new File(dir, "config.json"), config.toString());
        now = null;
        changed.run();
    }

    /** Puts these settings back to their defaults. */
    synchronized void reset(JSONArray names) throws IOException {
        JSONObject all = config();
        for (int i = 0; i < names.length(); i++) if (Config.has(names.optString(i))) all.remove(names.optString(i));
        save(all);
    }

    synchronized void set(String name, Object value) throws IOException, JSONException {
        save(config().put(name, value));
    }

    /** Puts `now` where `old` was in the dictionary, or adds it, or only takes `old` out. A word is listed once. */
    synchronized void setTerm(String old, String now) throws IOException, JSONException {
        if (old.equals(now)) return;
        JSONObject set = config();
        List<Object> all = new ArrayList<>();
        int at = -1;
        for (Tidy.Term t : new Config(set).terms) {
            if (t.word().equalsIgnoreCase(old)) at = all.size();
            else if (!t.word().equalsIgnoreCase(now)) all.add(new JSONObject().put("word", t.word()).put("heard", t.heard()));
        }
        if (!now.isEmpty()) all.add(at < 0 ? all.size() : at, new JSONObject().put("word", now));
        save(set.put("terms", new JSONArray(all)));
    }

    private List<JSONObject> recent(long now) throws IOException {
        List<JSONObject> out = new ArrayList<>();
        for (String line : read(new File(dir, "history.jsonl")).split("\n")) {
            try {
                JSONObject o = new JSONObject(line);
                if (o.getLong("at") + settings().num("days") * DAY > now) out.add(o);
            } catch (JSONException e) {
                // a line that cannot be read is dropped
            }
        }
        return out;
    }

    private void keep(List<JSONObject> all) throws IOException {
        StringBuilder s = new StringBuilder();
        for (JSONObject o : all) s.append(o).append('\n');
        write(new File(dir, "history.jsonl"), s.toString());
    }

    /** Removes old entries, and adds one when given: heard and text, and app, exe, secs and ms when known. */
    synchronized void history(long now, JSONObject entry) throws IOException, JSONException {
        List<JSONObject> all = recent(now);
        if (entry != null && settings().num("days") > 0) all.add(entry.put("at", now));
        keep(all);
    }

    /** The dictations that are still kept, oldest first. */
    synchronized JSONArray takes(long now) throws IOException {
        return new JSONArray(recent(now));
    }

    /** Deletes one dictation, found by its time and text. */
    synchronized void forget(long now, long at, String text) throws IOException {
        List<JSONObject> all = recent(now);
        all.removeIf(o -> o.optLong("at") == at && o.optString("text").equals(text));
        keep(all);
    }

    synchronized void clearHistory() throws IOException {
        Files.deleteIfExists(new File(dir, "history.jsonl").toPath());
    }
}
