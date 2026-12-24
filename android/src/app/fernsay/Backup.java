package app.fernsay;

import android.content.Context;
import android.os.SystemClock;
import java.io.File;
import java.io.IOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.json.JSONException;
import org.json.JSONObject;

/** The cleanup model on this phone: llama.cpp's server, reachable from this phone only and with a key made for each run. */
final class Backup {
    private static final String VENDOR = "/vendor/lib64";
    private final String key = UUID.randomUUID().toString();
    private final Context context;
    private final Store store;
    final JSONObject prompt;
    private Process server;
    private int port;
    private boolean npu, muesli; // whether its model was trained on Muesli's own prompt
    private List<String> with = List.of(), failed = List.of(); // the settings it runs with, and those that failed on the NPU

    Backup(Context c, JSONObject prompt) {
        context = c;
        store = Store.of(c);
        this.prompt = prompt;
    }

    /** Whether this phone has Qualcomm's NPU and the parts for it. */
    static boolean hasNpu(Context c) {
        return new File(VENDOR, "libcdsprpc.so").exists() && new File(c.getApplicationInfo().nativeLibraryDir, "libfernsay-npu.so").exists();
    }

    /** Starts the server when it is not running with these settings. Requests fail until its model is loaded. */
    private synchronized void ready(Config set) throws IOException {
        File model = store.cleanupModel(set);
        if (!set.here() || model == null) {
            stop();
            throw new IOException(set.here() ? "no backup model" : "switched off");
        }
        List<String> want = List.of(model.getPath(), "" + set.num("cores"), set.text("context"), "" + 60 * set.num("idle"), set.text("device"));
        if (server != null && want.equals(with)) {
            if (server.isAlive()) return;
            if (npu) failed = want; // it ended by itself, so the NPU does not work here
        }
        stop();
        try (ServerSocket s = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            port = s.getLocalPort();
        }
        with = want;
        muesli = model.getName().toLowerCase(java.util.Locale.ROOT).contains("muesli");
        npu = want.get(4).equals("npu") && hasNpu(context) && !failed.equals(want);
        String libs = context.getApplicationInfo().nativeLibraryDir;
        List<String> line = new ArrayList<>(List.of(libs + "/libllama-server.so", "-m", want.get(0), "--host", "127.0.0.1", "--port", "" + port,
                "-t", want.get(1), "-c", want.get(2), "--sleep-idle-seconds", want.get(3), "-np", "1", "--jinja", "--no-ui", "--cache-ram", "256"));
        // Without a memory-mapped file there is one copy of the model in memory, not two.
        line.addAll(npu ? List.of("--load-mode", "none", "--device", "HTP0", "-ngl", "99") : List.of("--device", "none", "-ngl", "0"));
        // Its instructions and the dictation are one message. With small steps the server keeps the part that stays the same.
        if (muesli) line.addAll(List.of("-b", "64", "-ub", "64", "--checkpoint-min-step", "0"));
        ProcessBuilder b = new ProcessBuilder(line);
        b.environment().put("LD_LIBRARY_PATH", npu ? libs + ":" + VENDOR : libs);
        if (npu) b.environment().put("ADSP_LIBRARY_PATH", libs);
        b.environment().put("LLAMA_API_KEY", key);
        b.environment().put("HOME", context.getCacheDir().getPath());
        b.directory(new File(libs)).redirectErrorStream(true).redirectOutput(new File("/dev/null"));
        server = b.start();
    }

    /** Loads the model, the prompt and the text nearby, so the next request is fast. Returns when it is ready or has failed. */
    void warm(Config set, Rules.Near near) throws IOException, InterruptedException {
        for (int t = 0; t < 2; t++) {
            long end = SystemClock.elapsedRealtime() + 40_000;
            while (SystemClock.elapsedRealtime() < end) {
                try {
                    ready(set);
                    tidy("hello there", near, set);
                    return;
                } catch (JSONException | IOException e) {
                    if (!set.here() || store.cleanupModel(set) == null) throw new IOException(e.getMessage());
                    Thread.sleep(250); // still loading
                }
            }
            // It runs but never answers. If that was the NPU, the processor gets a try.
            synchronized (this) {
                if (!npu) break;
                failed = with;
                stop();
            }
        }
        throw new IOException("the model did not start");
    }

    String tidy(String text, Rules.Near near, Config set) throws IOException, JSONException {
        if (server == null) throw new IOException("not started");
        return Tidy.local(port, key, prompt, text, near, set, muesli);
    }

    /** What the "Test" button says about this phone's model. */
    String test(Config set) throws InterruptedException {
        if (store.cleanupModel(set) == null) return "There is no cleanup model on this phone.";
        if (!set.here()) return "This phone's model is switched off. Choose it under \"Where\".";
        synchronized (this) {
            failed = List.of(); // a new test gives the NPU a new chance
        }
        try {
            warm(set, Rules.Near.NONE);
            long t = SystemClock.elapsedRealtime();
            tidy("um hello there, how are you", Rules.Near.NONE, set);
            t = SystemClock.elapsedRealtime() - t;
            String where = npu ? "Works on the NPU." : set.text("device").equals("npu") ? "The NPU did not work, so Fernsay uses the processor." : "Works on the processor.";
            return where + " It answered in " + t + " ms.";
        } catch (IOException | JSONException e) {
            return "The model did not start. Try another model, or the processor.";
        }
    }

    synchronized void stop() {
        if (server == null) return;
        server.destroy();
        server = null;
    }
}
