package app.fernsay;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.os.SystemClock;
import android.view.View;
import java.util.function.DoubleSupplier;

/** The button: a disc at rest that shrinks to a dot, a pill of bars that follow the voice, and three jumping dots while writing. */
final class Dot extends View {
    enum Show { REST, BARS, WAIT }
    static final int SIZE = 56, PILL = 48; // dp at 100%
    private static final int WIDE = 92, SMALL = 36; // The small dot takes touches in a square of at least SMALL.

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float density;
    private float dp, zoom = 1, dot = 7; // dot: the small dot's radius in dp, whatever the zoom
    private Show show = Show.REST;
    private int color = Look.BLACK, ink = Look.WHITE;
    private boolean small;
    private float voice, full = 1; // full: 1 for the whole button, 0 for the small dot
    private long last;
    DoubleSupplier level = () -> 0;
    Runnable resized = () -> { };

    Dot(Context c) {
        super(c);
        dp = density = c.getResources().getDisplayMetrics().density;
    }

    void show(Show s) {
        if (s == show) return;
        show = s;
        voice = 0;
        requestLayout();
        invalidate();
    }

    void color(int c, int marks) {
        color = c;
        ink = marks;
        invalidate();
    }

    void small(boolean s) {
        if (s == small) return;
        boolean was = tiny();
        small = s;
        if (was) resize();
        invalidate();
    }

    /** The size of the button in percent, and of the small dot in dp. */
    void sizes(int percent, int across) {
        if (zoom == percent / 100f && dot == across / 2f) return;
        zoom = percent / 100f;
        dp = density * zoom;
        dot = across / 2f;
        resize();
        invalidate();
    }

    private boolean tiny() {
        return small && full == 0;
    }

    /** The height now, in dp. The square only gets smaller once the button has finished shrinking. */
    float box() {
        return tiny() ? Math.max(SMALL, 2 * dot + 2) : SIZE * zoom;
    }

    private void resize() {
        requestLayout();
        resized.run();
    }

    @Override
    protected void onMeasure(int w, int h) {
        setMeasuredDimension(Math.round(show == Show.BARS ? WIDE * dp : box() * density), Math.round(box() * density));
    }

    @Override
    protected void onDraw(Canvas c) {
        long now = SystemClock.uptimeMillis();
        long step = Math.min(now - last, 50);
        last = now;
        int aim = small ? 0 : 1;
        if (full != aim) {
            full += (aim - full) * (1 - (float) Math.exp(-step / 70f));
            if (Math.abs(aim - full) < .01f) {
                full = aim;
                if (small) post(this::resize);
            }
            postInvalidateOnAnimation();
        }
        float w = getWidth(), h = getHeight(), mid = h / 2;
        paint.setColor(color);
        if (show == Show.BARS) {
            float r = PILL * dp / 2;
            c.drawRoundRect(0, mid - r, w, mid + r, r, r, paint);
            float in = edge();
            c.drawRoundRect(in, mid - r + in, w - in, mid + r - in, r - in, r - in, paint);
            fill();
            bars(c, w, h, now, step);
            return;
        }
        float little = dot * density;
        float r = little + (SIZE * .46f * dp - little) * full;
        c.drawCircle(w / 2, mid, r, paint);
        c.drawCircle(w / 2, mid, r - edge(), paint);
        fill();
        if (show == Show.WAIT) wait(c, w / 2, mid, now);
        else c.drawCircle(w / 2, mid, SIZE * .16f * dp * full, paint);
    }

    /** Gets the paint ready for the edge and gives half its width. */
    private float edge() {
        paint.setColor(Look.edge(ink));
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(density);
        return density / 2;
    }

    private void fill() {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(ink);
    }

    /** The bars jump up with the voice and sink back slowly. In silence they are a row of dots. */
    private void bars(Canvas c, float w, float h, long now, long passed) {
        float want = Look.loud((float) level.getAsDouble());
        voice += (want - voice) * (1 - (float) Math.exp(-passed / (want > voice ? 40f : 180f)));
        float thick = 2.6f * dp, step = 5.4f * dp, x = (w - step * (Look.BARS.length - 1)) / 2;
        for (int i = 0; i < Look.BARS.length; i++, x += step) {
            float sway = .7f + .3f * (float) Math.sin(now * (.009 + .0017 * (i * 7 % 5)) + i * 2.1);
            float tall = Math.max(thick, PILL * dp * .62f * Look.BARS[i] * voice * sway);
            c.drawRoundRect(x - thick / 2, (h - tall) / 2, x + thick / 2, (h + tall) / 2, thick / 2, thick / 2, paint);
        }
        postInvalidateOnAnimation();
    }

    /** Three dots that jump one after the other. */
    private void wait(Canvas c, float x, float y, long now) {
        for (int i = -1; i <= 1; i++) {
            float up = Math.max(0, (float) Math.sin(now * .0085 - i * .9));
            c.drawCircle(x + i * 10.5f * dp, y + (2.5f - 7 * up) * dp, 3.4f * dp, paint);
        }
        postInvalidateOnAnimation();
    }
}
