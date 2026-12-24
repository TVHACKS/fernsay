package app.fernsay;

import android.app.DownloadManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.net.Uri;
import android.util.Log;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Downloads the models in shared/models.json with Android's download manager, which goes on when the app is closed or the
 * connection was lost. A file gets its name only after its checksum is right. */
public final class Models extends BroadcastReceiver {
    private record Item(String to, long size, String sha256, String url) { }
    /** `status` is the download manager's, or 0 when it does not have this file. */
    private record At(int status, int reason, long bytes) { }

    private static final ExecutorService checker = Executors.newSingleThreadExecutor();

    /** Android says that a download is through. */
    @Override
    public void onReceive(Context c, Intent i) {
        PendingResult until = goAsync();
        finish(c.getApplicationContext(), until::finish);
    }

    private static JSONObject list(Context c) {
        try (var in = c.getAssets().open("models.json")) {
            return new JSONObject(new String(in.readAllBytes(), StandardCharsets.UTF_8));
        } catch (IOException | JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    private static List<Item> items(JSONObject list, String what) throws JSONException {
        List<Item> out = new ArrayList<>();
        JSONArray files = list.getJSONObject(what).getJSONArray("files");
        for (int i = 0; i < files.length(); i++) {
            JSONObject f = files.getJSONObject(i);
            out.add(new Item(f.getString("to"), f.getLong("size"), f.getString("sha256"), f.getString("url")));
        }
        return out;
    }

    private static File file(Context c, String name) {
        return new File(c.getExternalFilesDir(null), name);
    }

    private static SharedPreferences ids(Context c) {
        return c.getSharedPreferences("downloads", Context.MODE_PRIVATE);
    }

    private static At at(Context c, Item i) {
        long id = ids(c).getLong(i.to, 0);
        if (id == 0) return new At(0, 0, 0);
        try (Cursor q = c.getSystemService(DownloadManager.class).query(new DownloadManager.Query().setFilterById(id))) {
            if (q == null || !q.moveToFirst()) return new At(0, 0, 0);
            return new At(q.getInt(q.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS)), q.getInt(q.getColumnIndexOrThrow(DownloadManager.COLUMN_REASON)),
                    q.getLong(q.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR)));
        }
    }

    private static boolean here(Context c, Item i) {
        return file(c, i.to).length() == i.size;
    }

    /** Starts what is missing. Without `mobile` it waits for Wi-Fi. */
    static void start(Context c, String what, boolean mobile) throws JSONException {
        JSONObject list = list(c);
        DownloadManager all = c.getSystemService(DownloadManager.class);
        for (Item i : items(list, what)) {
            int status = at(c, i).status;
            if (here(c, i) || status == DownloadManager.STATUS_SUCCESSFUL || status == DownloadManager.STATUS_RUNNING) continue;
            long old = ids(c).getLong(i.to, 0);
            if (old != 0) all.remove(old);
            File part = file(c, i.to + ".part");
            part.getParentFile().mkdirs();
            part.delete();
            ids(c).edit().putLong(i.to, all.enqueue(new DownloadManager.Request(Uri.parse(i.url)).setTitle("Fernsay: " + list.getJSONObject(what).getString("name").toLowerCase(java.util.Locale.ROOT))
                    .setDestinationUri(Uri.fromFile(part)).setAllowedOverMetered(mobile).setAllowedOverRoaming(false))).remove("damaged " + what).apply();
        }
        finish(c, () -> { });
    }

    /** The cleanup model that older versions downloaded. */
    static File old(Context c) throws JSONException {
        return file(c, list(c).getJSONObject("cleanup").getJSONObject("old").getString("to"));
    }

    /** Deletes that model when the better one is here. If it was chosen in Settings, it stays. */
    private static void clear(Context c, JSONObject list) throws JSONException {
        File old = old(c);
        if (items(list, "cleanup").stream().allMatch(i -> here(c, i)) && old.length() == list.getJSONObject("cleanup").getJSONObject("old").getLong("size")
                && !old.getPath().equals(Store.of(c).settings().text("backup"))) old.delete();
    }

    /** Checks the files that have arrived and gives them their names, in the order of the list: the last file of the speech
     * model makes its folder count as one. */
    static void finish(Context c, Runnable then) {
        checker.execute(() -> {
            try {
                JSONObject list = list(c);
                boolean more = false;
                for (String what : List.of("speech", "cleanup")) {
                    for (Item i : items(list, what)) {
                        if (here(c, i)) continue;
                        File part = file(c, i.to + ".part");
                        if (at(c, i).status != DownloadManager.STATUS_SUCCESSFUL || !part.exists()) break;
                        if (part.length() == i.size && sha256(part).equals(i.sha256)) {
                            Files.move(part.toPath(), file(c, i.to).toPath());
                            more = true;
                        } else {
                            part.delete();
                            ids(c).edit().remove(i.to).putBoolean("damaged " + what, true).apply();
                            break;
                        }
                    }
                }
                if (more) Store.of(c).changed.run(); // loads them
                clear(c, list);
            } catch (IOException | JSONException | NoSuchAlgorithmException e) {
                Log.w("Fernsay", "download not finished: " + e);
            } finally {
                then.run();
            }
        });
    }

    private static String sha256(File f) throws IOException, NoSuchAlgorithmException {
        MessageDigest d = MessageDigest.getInstance("SHA-256");
        try (InputStream in = Files.newInputStream(f.toPath())) {
            byte[] b = new byte[1 << 20];
            for (int n; (n = in.read(b)) > 0; ) d.update(b, 0, n);
        }
        return HexFormat.of().formatHex(d.digest());
    }

    /** "671 MB" or "1.2 GB". */
    private static String big(long bytes) {
        return bytes < 1_000_000_000 ? bytes / 1_000_000 + " MB" : String.format(java.util.Locale.ROOT, "%.1f GB", bytes / 1e9);
    }

    /** One line for the Home page: what the model is for, or how far its download is. */
    static JSONObject need(Context c, String what, String why) throws JSONException {
        JSONObject list = list(c);
        long size = 0, done = 0;
        boolean running = false, arrived = false;
        String note = ids(c).getBoolean("damaged " + what, false) ? "The download was damaged. Try again." : "", button = null;
        for (Item i : items(list, what)) {
            size += i.size;
            if (here(c, i)) {
                done += i.size;
                continue;
            }
            At at = at(c, i);
            done += at.bytes;
            switch (at.status) {
                case DownloadManager.STATUS_RUNNING, DownloadManager.STATUS_PENDING -> running = true;
                case DownloadManager.STATUS_SUCCESSFUL -> arrived = true;
                case DownloadManager.STATUS_PAUSED -> {
                    running = true;
                    if (at.reason == DownloadManager.PAUSED_QUEUED_FOR_WIFI) {
                        note = "Waiting for Wi-Fi.";
                        button = "Use mobile data";
                    } else {
                        note = "No connection. It goes on by itself.";
                    }
                }
                case DownloadManager.STATUS_FAILED -> note = at.reason == DownloadManager.ERROR_INSUFFICIENT_SPACE ? "This phone is full. Free some space and try again."
                        : "The download did not work (" + at.reason + "). Try again.";
                default -> { }
            }
        }
        JSONObject out = new JSONObject().put("id", what).put("title", list.getJSONObject(what).getString("name"));
        String far = big(done) + " of " + big(size);
        if (running) return out.put("why", note.isEmpty() ? far : note).put("at", done / (double) size).putOpt("button", button);
        if (arrived && note.isEmpty()) {
            finish(c, () -> { });
            return out.put("why", "Checking the files…").put("at", 1);
        }
        return out.put("why", note.isEmpty() ? why : note).put("button", done > 0 ? "Continue" : "Download " + big(size));
    }
}
