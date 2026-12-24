package app.fernsay;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.InputMethod;
import android.annotation.SuppressLint;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.SharedPreferences;
import android.text.TextUtils;
import android.graphics.PixelFormat;
import android.graphics.drawable.GradientDrawable;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.text.InputType;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.SurroundingText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import org.json.JSONException;

/** The floating button. It shows while the keyboard is open: tap to dictate hands-free, hold to talk, drag to move. */
public final class Bubble extends AccessibilityService {
    private static final int LOOK_EVERY = 200, CHECK_EVERY = 1000, CHECK_FOR = 60_000;
    private record Wrote(String text, long at) { }
    private enum State { IDLE, HELD, HANDS_FREE, WRITING }

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final ExecutorService scout = Executors.newSingleThreadExecutor();
    static volatile Pipeline pipeline; // the settings page tests this phone's model with it
    private Store store;
    private Config set; // the settings the button follows
    private WindowManager windows;
    private WindowManager.LayoutParams place;
    private LinearLayout bar;
    private Dot dot;
    private TextView cancel, done, offer;
    private boolean keyboard, small;
    private int homeX, homeY; // the corner of the full-size button
    private long began;
    private final List<Wrote> wrote = new ArrayList<>(); // the dictations of the last minute, to notice corrections
    private final Set<String> offered = new HashSet<>();
    private String seen = "", word;
    private State state = State.IDLE;
    private Recorder recorder;
    private Future<Boolean> pcReady;
    private String field; // the active text field, or null
    private String target;
    private String open = ""; // the last chat message, when the rules left out its period

    @Override
    protected void onServiceConnected() {
        store = Store.of(this);
        set = store.settings();
        store.changed = () -> ui.post(this::changed);
        pipeline = new Pipeline(this);
        worker.execute(pipeline::loadSpeech);
        addBar();
    }

    /** A setting is different now. */
    private void changed() {
        set = store.settings();
        findPlace();
        wake();
        refresh();
        worker.execute(pipeline::loadSpeech);
    }

    // ---- the active text field

    @Override
    public InputMethod onCreateInputMethod() {
        return new InputMethod(this) {
            @Override
            public void onStartInput(EditorInfo e, boolean restarting) {
                field = typable(e.inputType) ? e.packageName + "/" + e.fieldId : null;
                watchKeyboard();
            }

            @Override
            public void onFinishInput() {
                field = null;
                watchKeyboard();
            }
        };
    }

    private final Runnable watch = this::watchKeyboard;

    /**
     * A field stays active after its keyboard closes, and some apps have one active that was never tapped. So while there is
     * one, this asks whether the keyboard is showing. Being told instead takes the right to read the screen.
     */
    private void watchKeyboard() {
        ui.removeCallbacks(watch);
        boolean before = keyboard;
        keyboard = field != null && windows != null && windows.getCurrentWindowMetrics().getWindowInsets().isVisible(WindowInsets.Type.ime());
        if (keyboard && !before) wake();
        refresh();
        if (field != null) ui.postDelayed(watch, LOOK_EVERY);
    }

    /** False for password fields and for views that take no text. */
    static boolean typable(int type) {
        int variation = type & InputType.TYPE_MASK_VARIATION;
        return switch (type & InputType.TYPE_MASK_CLASS) {
            case InputType.TYPE_CLASS_TEXT -> variation != InputType.TYPE_TEXT_VARIATION_PASSWORD
                    && variation != InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD && variation != InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD;
            case InputType.TYPE_CLASS_NUMBER -> variation != InputType.TYPE_NUMBER_VARIATION_PASSWORD;
            default -> (type & InputType.TYPE_MASK_CLASS) != 0;
        };
    }

    // ---- the button

    private final Runnable shrink = () -> {
        small = true;
        refresh();
    };

    /** Full size again, and some more seconds until it shrinks to a dot. */
    private void wake() {
        small = false;
        ui.removeCallbacks(shrink);
        if (set.num("shrink") > 0) ui.postDelayed(shrink, 1000L * set.num("shrink"));
    }

    /** The small dot sits where the middle of the button was. */
    private void moveBar() {
        int in = px(Dot.SIZE * set.num("size") / 100f - dot.box()) / 2;
        place.x = homeX + in;
        place.y = homeY + in;
        windows.updateViewLayout(bar, place);
    }

    /** Where the button was dragged to, or where it is at first. */
    private void findPlace() {
        SharedPreferences saved = getSharedPreferences("place", MODE_PRIVATE);
        homeX = saved.getInt("x", px(8));
        homeY = saved.getInt("y", getResources().getDisplayMetrics().heightPixels / 2);
        if (dot != null) moveBar();
    }

    @SuppressLint({"ClickableViewAccessibility", "RtlHardcoded"})
    private void addBar() {
        windows = getSystemService(WindowManager.class);
        place = new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE, PixelFormat.TRANSLUCENT);
        place.gravity = Gravity.TOP | Gravity.RIGHT;
        place.setCanPlayMoveAnimation(false); // else the button slides sideways each time its width changes
        findPlace();
        place.x = homeX;
        place.y = homeY;
        bar = new LinearLayout(this);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        cancel = side("✕", "Cancel dictation", false);
        done = side("✓", "Finish dictation", true);
        dot = new Dot(this);
        dot.level = () -> recorder == null ? 0 : recorder.level;
        dot.setOnTouchListener(new Touch());
        // Screen readers click instead of touching.
        dot.setOnClickListener(v -> {
            if (state == State.IDLE) {
                if (!start()) return;
                state = State.HANDS_FREE;
                refresh();
            } else if (state == State.HANDS_FREE) {
                stop(true);
            }
        });
        offer = new TextView(this);
        offer.setTextSize(16);
        offer.setSingleLine();
        offer.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        offer.setMaxWidth(px(230));
        offer.setGravity(Gravity.CENTER);
        offer.setMinHeight(px(48));
        offer.setPadding(px(18), 0, px(18), 0);
        offer.setBackground(getDrawable(R.drawable.round));
        offer.setOnClickListener(v -> learned());
        bar.addView(offer);
        bar.addView(cancel);
        bar.addView(dot);
        bar.addView(done);
        windows.addView(bar, place);
        dot.resized = this::moveBar;
        refresh();
    }

    private TextView side(String mark, String says, boolean keep) {
        TextView v = new TextView(this);
        v.setText(mark);
        v.setTextSize(18);
        v.setGravity(Gravity.CENTER);
        v.setBackground(getDrawable(R.drawable.round));
        v.setContentDescription(says);
        v.setOnClickListener(x -> stop(keep));
        return v;
    }

    private void fit(TextView v, boolean left) {
        int size = px(Dot.PILL * set.num("size") / 100f);
        LinearLayout.LayoutParams now = (LinearLayout.LayoutParams) v.getLayoutParams();
        if (now.width == size) return;
        LinearLayout.LayoutParams next = new LinearLayout.LayoutParams(size, size);
        if (left) next.leftMargin = px(5);
        else next.rightMargin = px(5);
        v.setLayoutParams(next);
    }

    private void coat(TextView v, int color, int ink) {
        GradientDrawable back = (GradientDrawable) v.getBackground().mutate();
        back.setColor(color);
        back.setStroke(px(1), Look.edge(ink));
        v.setTextColor(ink);
    }

    private int px(float dp) {
        return Math.round(dp * getResources().getDisplayMetrics().density);
    }

    private void refresh() {
        if (bar == null) return;
        boolean free = state == State.HANDS_FREE;
        // A short press may still turn into a drag, so the bars wait until it counts as talking.
        boolean listening = free || state == State.HELD && SystemClock.uptimeMillis() - began >= set.num("hold");
        int color = set.color("color"), ink = Look.ink(color, set.color("accent"));
        bar.setVisibility(Settings.agreed(this) && keyboard || state != State.IDLE ? View.VISIBLE : View.GONE);
        bar.setAlpha(state == State.IDLE ? set.num("opacity") / 100f : 1);
        fit(cancel, false);
        fit(done, true);
        offer.setVisibility(word != null && state == State.IDLE ? View.VISIBLE : View.GONE);
        coat(offer, color, ink);
        cancel.setVisibility(free ? View.VISIBLE : View.GONE);
        coat(cancel, color, ink);
        done.setVisibility(free ? View.VISIBLE : View.GONE);
        coat(done, ink, color);
        dot.color(color, ink);
        dot.sizes(set.num("size"), set.num("dot"));
        dot.show(listening ? Dot.Show.BARS : state == State.WRITING ? Dot.Show.WAIT : Dot.Show.REST);
        dot.small(small && state == State.IDLE);
        dot.setContentDescription(free ? "Finish dictation" : state == State.WRITING ? "Writing" : "Dictate");
    }

    private final class Touch implements View.OnTouchListener {
        private final int slop = ViewConfiguration.get(Bubble.this).getScaledTouchSlop();
        private float downX, downY;
        private int startX, startY;
        private long at;
        private boolean dragging, started;

        @SuppressLint("ClickableViewAccessibility")
        @Override
        public boolean onTouch(View v, MotionEvent e) {
            float dx = e.getRawX() - downX, dy = e.getRawY() - downY;
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN -> {
                    downX = e.getRawX();
                    downY = e.getRawY();
                    startX = homeX;
                    startY = homeY;
                    at = SystemClock.uptimeMillis();
                    dragging = false;
                    wake();
                    refresh();
                    started = state == State.IDLE && start(); // from the first moment, so no word is lost
                }
                case MotionEvent.ACTION_MOVE -> {
                    // A finger that has rested on the button is talking, not dragging.
                    if (!dragging && Math.hypot(dx, dy) > slop && SystemClock.uptimeMillis() - at < set.num("hold")) {
                        dragging = true;
                        if (started) stop(false);
                    }
                    if (dragging) {
                        homeX = Math.max(0, startX - (int) dx);
                        homeY = Math.max(0, startY + (int) dy);
                        moveBar();
                    }
                }
                case MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    wake();
                    if (dragging) {
                        getSharedPreferences("place", MODE_PRIVATE).edit().putInt("x", homeX).putInt("y", homeY).apply();
                    } else if (started && state == State.HELD) {
                        if (SystemClock.uptimeMillis() - at < set.num("hold")) {
                            state = State.HANDS_FREE;
                            refresh();
                        } else {
                            stop(true);
                        }
                    } else if (!started && state == State.HANDS_FREE) {
                        stop(true);
                    }
                }
                default -> { }
            }
            return true;
        }
    }

    // ---- dictation

    /** False when the microphone is not allowed. */
    private boolean start() {
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            say("Allow the microphone in the Fernsay app first");
            return false;
        }
        if (set.on("buzz")) dot.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY);
        word = null;
        recorder = new Recorder(set.num("longest"), () -> ui.post(() -> stop(true)));
        recorder.start();
        state = State.HELD;
        began = SystemClock.uptimeMillis();
        ui.postDelayed(this::refresh, set.num("hold"));
        String app = field == null || !set.on("nearby") ? null : field.substring(0, field.lastIndexOf('/')), before = app == null ? "" : before();
        pcReady = scout.submit(() -> {
            pipeline.nearby(app, before);
            return pipeline.findCleaner(false);
        });
        Recorder rec = recorder;
        Future<Boolean> ready = pcReady;
        worker.execute(() -> {
            try {
                pipeline.follow(rec, ready);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        });
        refresh();
        return true;
    }

    private void stop(boolean keep) {
        Recorder rec = recorder;
        recorder = null;
        if (rec == null) return;
        rec.halt();
        state = keep ? State.WRITING : State.IDLE;
        target = field;
        wake();
        String app = target == null ? null : target.substring(0, target.lastIndexOf('/'));
        if (keep) {
            Future<Boolean> ready = pcReady;
            worker.execute(() -> {
                String text = null, problem = null;
                try {
                    text = pipeline.write(rec.finish(), ready, app);
                    if (text == null) problem = "Nothing heard";
                    else if (text.isEmpty()) {
                        text = null; // the words stay in the history
                        problem = "Taken back. Nothing to write";
                    }
                } catch (IllegalStateException e) {
                    problem = e.getMessage();
                } catch (InterruptedException e) {
                    return;
                }
                String done = text, wrong = problem;
                ui.post(() -> {
                    state = State.IDLE;
                    wake();
                    if (done != null) insert(done);
                    else say(wrong);
                    refresh();
                });
            });
        }
        refresh();
    }

    /** The text in front of the cursor. `field` is null for password fields, so none of theirs is ever read. */
    private String before() {
        InputMethod.AccessibilityInputConnection from = getInputMethod() == null ? null : getInputMethod().getCurrentInputConnection();
        SurroundingText near = from == null ? null : from.getSurroundingText(Rules.MOST, 0, 0);
        String before = near == null ? "" : near.getText().subSequence(0, Math.max(0, near.getSelectionStart())).toString(), left = before.stripTrailing();
        before = !open.isEmpty() && left.endsWith(open) ? left + ". " : before;
        return before.substring(Math.max(0, before.length() - Rules.MOST));
    }

    /** Types at the cursor, or copies when the field you spoke into is no longer active. */
    // shortcut: a field that ignores typed text goes unnoticed, the text is still in the history
    private void insert(String text) {
        InputMethod.AccessibilityInputConnection to = getInputMethod() == null ? null : getInputMethod().getCurrentInputConnection();
        if (to == null || field == null || !field.equals(target)) {
            getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Fernsay", text));
            say("Copied. Paste it where you want it");
            return;
        }
        SurroundingText near = to.getSurroundingText(Math.max(1, open.length()), 0, 0);
        int at = near == null ? 0 : near.getSelectionStart();
        boolean joined = at > 0 && !Character.isWhitespace(near.getText().charAt(at - 1));
        // A chat message that goes on after all gets the period that was left out.
        boolean more = joined && !open.isEmpty() && near.getText().subSequence(0, at).toString().endsWith(open);
        to.commitText((more ? ". " : joined ? " " : "") + text, 1, null);
        open = Character.isLetterOrDigit(text.charAt(text.length() - 1)) ? text : "";
        if (set.on("buzz")) dot.performHapticFeedback(HapticFeedbackConstants.CONFIRM);
        if (set.on("learn")) {
            wrote.add(new Wrote(text, SystemClock.uptimeMillis()));
            ui.removeCallbacks(check);
            ui.postDelayed(check, CHECK_EVERY);
        }
    }

    // ---- corrections

    private final Runnable check = this::checkField;

    /** For a minute after a dictation, looks in its text field for a word you corrected. Nothing it reads is kept. */
    private void checkField() {
        wrote.removeIf(w -> SystemClock.uptimeMillis() - w.at > CHECK_FOR);
        if (wrote.isEmpty()) {
            seen = "";
            return;
        }
        ui.postDelayed(check, CHECK_EVERY);
        InputMethod.AccessibilityInputConnection from = getInputMethod() == null ? null : getInputMethod().getCurrentInputConnection();
        SurroundingText near = from == null || field == null || !field.equals(target) || state != State.IDLE ? null : from.getSurroundingText(2000, 2000, 0);
        String now = near == null ? "" : near.getText().toString();
        boolean same = now.equals(seen); // you have stopped typing for a moment
        seen = now;
        if (!same || now.isEmpty()) return;
        List<String> texts = wrote.stream().map(Wrote::text).toList(), listed = set.terms.stream().map(Tidy.Term::word).toList();
        scout.execute(() -> {
            for (String t : texts) {
                String found = Learn.learn(t, now, listed);
                if (found != null) ui.post(() -> offer(found));
            }
        });
    }

    private void offer(String found) {
        if (state != State.IDLE || !offered.add(found.toLowerCase(Locale.ROOT))) return;
        word = found;
        offer.setText("Add “" + found + "”");
        offer.setContentDescription("Add " + found + " to the dictionary");
        wake();
        refresh();
        ui.postDelayed(() -> {
            if (!found.equals(word)) return;
            word = null;
            refresh();
        }, 1000L * set.num("card"));
    }

    private void learned() {
        String add = word;
        word = null;
        try {
            if (add != null) store.setTerm("", add);
            say("Added to the dictionary");
        } catch (IOException | JSONException e) {
            say("Fernsay couldn't save that");
        }
        refresh();
    }

    private void say(String text) {
        Toast.makeText(this, text, Toast.LENGTH_SHORT).show();
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent event) { }

    @Override
    public void onInterrupt() { }

    @Override
    public void onDestroy() {
        if (recorder != null) recorder.halt();
        if (bar != null) windows.removeView(bar);
        ui.removeCallbacksAndMessages(null);
        if (store != null) store.changed = () -> { };
        if (pipeline != null) pipeline.stop();
        pipeline = null;
        worker.shutdownNow();
        scout.shutdownNow();
        super.onDestroy();
    }
}
