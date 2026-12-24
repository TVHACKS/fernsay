package app.fernsay;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.os.Bundle;
import android.util.Base64;
import android.util.Log;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.JavascriptInterface;
import android.webkit.WebView;
import android.widget.FrameLayout;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** The app's screens: window.html, the same page as on Windows. It sends JSON to `tell`, and its `take` gets the answers. */
public final class Settings extends Activity {
    private static final int ICON = 72; // pixels
    private Store store;
    private FrameLayout root;
    private WebView page;
    private final JSONObject icons = new JSONObject(); // by package

    @SuppressLint("SetJavaScriptEnabled")
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        store = Store.of(this);
        Models.finish(getApplicationContext(), () -> { });
        page = new WebView(this);
        page.getSettings().setJavaScriptEnabled(true);
        page.addJavascriptInterface(new Object() {
            @JavascriptInterface
            public void tell(String message) {
                heard(message);
            }
        }, "fernsay");
        root = new FrameLayout(this);
        root.addView(page);
        root.setOnApplyWindowInsetsListener((v, all) -> {
            Insets in = all.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            v.setPadding(in.left, in.top, in.right, in.bottom);
            return WindowInsets.CONSUMED;
        });
        setContentView(root);
        dress();
        page.loadDataWithBaseURL(null, asset("window.html"), "text/html", "utf-8", null);
    }

    /** The colours around the page follow its theme, which can differ from the phone's. */
    private void dress() {
        String theme = store.settings().text("theme");
        boolean night = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        boolean dark = theme.equals("dark") || !theme.equals("light") && night;
        root.setBackgroundColor(dark ? 0xFF1E1E1E : 0xFFFFFFFF);
        page.setBackgroundColor(dark ? 0xFF1E1E1E : 0xFFFFFFFF);
        int bars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        getWindow().getInsetsController().setSystemBarsAppearance(dark ? 0 : bars, bars);
    }

    private String asset(String name) {
        try (var in = getAssets().open(name)) {
            return new String(in.readAllBytes(), StandardCharsets.UTF_8);
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        page.evaluateJavascript("window.take&&tell({do:'load'})", null); // a permission may have changed
    }

    @Override
    protected void onDestroy() {
        page.destroy();
        super.onDestroy();
    }

    /** Runs on the page's own thread. */
    private void heard(String message) {
        try {
            JSONObject m = new JSONObject(message);
            switch (m.getString("do")) {
                case "copy" -> getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Fernsay", m.getString("text")));
                case "forget" -> store.forget(Pipeline.now(), m.getLong("at"), m.getString("text"));
                case "clear" -> store.clearHistory();
                case "term" -> store.setTerm(m.getString("old"), m.getString("new"));
                case "credit" -> startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/btahir/saylark")));
                case "source" -> startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/TVHACKS/fernsay")));
                case "report" -> startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/TVHACKS/fernsay/issues")));
                case "fix" -> {
                    switch (m.getString("what")) {
                        case "mic" -> requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, 1);
                        case "button" -> runOnUiThread(this::explain);
                        // A press while it waits for Wi-Fi means that mobile data is fine.
                        case "speech", "cleanup" -> Models.start(this, m.getString("what"), m.optString("button").equals("Use mobile data"));
                        default -> { }
                    }
                }
                case "need" -> {
                    answer(new JSONObject().put("need", need(store.settings())));
                    return;
                }
                case "set" -> { // the page already shows the new value
                    String name = m.getString("name");
                    Object value = Config.valid(name, m.get("value"));
                    if (value != null) store.set(name, value);
                    if (name.equals("theme")) runOnUiThread(this::dress);
                    return;
                }
                case "reset" -> {
                    store.reset(m.getJSONArray("names"));
                    runOnUiThread(this::dress);
                }
                case "home" -> {
                    getSharedPreferences("place", MODE_PRIVATE).edit().clear().apply();
                    store.changed.run();
                }
                case "test" -> {
                    new Thread(() -> test(m.optString("what"))).start();
                    return;
                }
                default -> { }
            }
            answer(everything());
        } catch (IOException | JSONException e) {
            Log.w("Fernsay", "page: " + e.getMessage());
        }
    }

    private void test(String what) {
        try {
            if (what.equals("device")) {
                Pipeline mine = Bubble.pipeline;
                answer(new JSONObject().put("tested", mine == null ? "Turn on the floating button first." : mine.testHere()));
                return;
            }
            JSONObject out = new JSONObject();
            try {
                List<String> all = Tidy.models(store.settings());
                out.put("models", new JSONArray(all));
                if (what.equals("server") && all.size() == 1 && !all.contains(store.settings().text("server_model"))) {
                    store.set("server_model", all.get(0)); // there is nothing to choose
                    answer(everything());
                }
            } catch (IOException e) {
                Log.i("Fernsay", "no list of models: " + e.getMessage()); // the test says why
            }
            if (what.equals("server")) out.put("tested", Tidy.test(store.settings(), new JSONObject(asset("prompt.json"))));
            answer(out);
        } catch (InterruptedException | JSONException e) {
            Log.w("Fernsay", "test: " + e.getMessage());
            answer(new JSONObject(java.util.Map.of("tested", "Something else answered at this address.")));
        }
    }

    /** Whether the user has agreed to what the accessibility service does. Until then the button stays away. The text of the
     * question changed when the text near the cursor went to the model: whoever agreed before that is asked again. */
    static boolean agreed(Context c) {
        return c.getSharedPreferences("consent", MODE_PRIVATE).getBoolean("agreed nearby", false);
    }

    private void explain() {
        if (agreed(this)) {
            startActivity(new Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS));
            return;
        }
        new AlertDialog.Builder(this).setTitle(R.string.consent_title).setMessage(R.string.consent).setCancelable(false).setNegativeButton("Not now", null)
                .setPositiveButton("Agree", (d, w) -> {
                    getSharedPreferences("consent", MODE_PRIVATE).edit().putBoolean("agreed nearby", true).apply();
                    store.changed.run();
                    if (!on()) startActivity(new Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS));
                    else page.evaluateJavascript("tell({do:'load'})", null);
                }).show();
    }

    private boolean on() {
        String all = android.provider.Settings.Secure.getString(getContentResolver(), android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES);
        return all != null && all.contains(getPackageName() + "/");
    }

    private JSONArray need(Config set) throws JSONException {
        JSONArray out = new JSONArray();
        if (store.speechModel(set) == null) out.put(Models.need(this, "speech", "Turns your voice into words on this phone. Fernsay needs it."));
        if (set.here() && Models.old(this).equals(store.cleanupModel(set)) && !Models.old(this).getPath().equals(set.text("backup"))) {
            out.put(Models.need(this, "cleanup", "A better one is out: it understands corrections, lists and names better. Fernsay uses the old one until it is here, then deletes that."));
        } else if (set.here() && store.cleanupModel(set) == null) {
            out.put(Models.need(this, "cleanup", "Fixes grammar and leaves out filler words on this phone, when no server does it. Without it you get the text as spoken."));
        }
        if (!mic()) out.put(new JSONObject().put("id", "mic").put("title", "Microphone").put("why", "Fernsay may not listen yet.").put("button", "Allow"));
        if (!on() || !agreed(this)) out.put(new JSONObject().put("id", "button").put("title", "Floating button").put("why", on() ? "Read what it does, and agree." : "Turn on Fernsay under Accessibility.").put("button", on() ? "Read" : "Turn on"));
        return out;
    }

    private void answer(JSONObject data) {
        String script = "take(" + data + ")";
        runOnUiThread(() -> {
            if (!isDestroyed()) page.evaluateJavascript(script, null);
        });
    }

    private boolean mic() {
        return checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }

    private static JSONArray names(List<File> files) {
        JSONArray out = new JSONArray();
        for (File f : files) out.put(new JSONArray().put(f.getPath()).put(f.getName()));
        return out;
    }

    private JSONObject everything() throws IOException, JSONException {
        Config set = store.settings();
        JSONArray words = new JSONArray(), history = store.takes(Pipeline.now());
        for (Tidy.Term t : set.terms) words.put(t.word());
        for (int i = 0; i < history.length(); i++) icon(history.getJSONObject(i).optString("exe"));
        return new JSONObject().put("history", history).put("terms", words).put("icons", icons).put("need", need(set)).put("licenses", asset("THIRD_PARTY.md")).put("privacy", asset("PRIVACY.md")).put("version", version())
                .put("set", set.all()).put("groups", new JSONArray(asset("settings.json"))).put("npu", Backup.hasNpu(this))
                .put("system", new JSONObject(asset("prompt.json")).getString("system"))
                .put("choices", new JSONObject().put("model", names(store.models(true))).put("backup", names(store.models(false))));
    }

    private String version() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException e) {
            return "";
        }
    }

    private void icon(String app) throws JSONException {
        if (app.isEmpty() || icons.has(app)) return;
        try {
            Drawable d = getPackageManager().getApplicationIcon(app);
            Bitmap b = Bitmap.createBitmap(ICON, ICON, Bitmap.Config.ARGB_8888);
            d.setBounds(0, 0, ICON, ICON);
            d.draw(new Canvas(b));
            ByteArrayOutputStream png = new ByteArrayOutputStream();
            b.compress(Bitmap.CompressFormat.PNG, 100, png);
            icons.put(app, "data:image/png;base64," + Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP));
        } catch (PackageManager.NameNotFoundException e) {
            // an app that is gone gets its first letter
        }
    }
}
