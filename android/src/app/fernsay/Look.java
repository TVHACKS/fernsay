package app.fernsay;

/** The button's colours and how high its bars rise. No Android classes, so Checks can run it. */
final class Look {
    static final int TEAL = 0xFF123A3F, AMBER = 0xFFF2A638;
    /** Each bar's share of the full height. */
    static final float[] BARS = {.12f, .45f, .32f, .78f, 1, .55f, .8f, .42f, .52f, .16f};

    private Look() { }

    private static double light(int color) {
        double sum = 0;
        double[] share = {.0722, .7152, .2126};
        for (int i = 0; i < 3; i++) {
            double c = (color >> 8 * i & 0xFF) / 255.0;
            sum += share[i] * (c <= .04045 ? c / 12.92 : Math.pow((c + .055) / 1.055, 2.4));
        }
        return sum;
    }

    static double contrast(int a, int b) {
        double x = light(a) + .05, y = light(b) + .05;
        return Math.max(x, y) / Math.min(x, y);
    }

    /** The colour of the marks on a button of this colour: amber where it can be read, else white or near-black. */
    static int ink(int color) {
        if (contrast(color, AMBER) >= 4.5) return AMBER;
        return contrast(color, 0xFFFFFFFF) >= contrast(color, 0xFF101414) ? 0xFFFFFFFF : 0xFF101414;
    }

    /** 0 for a quiet room, 1 for a raised voice, from the recorder's peak level. */
    static float loud(float level) {
        return Math.max(0, Math.min(1, (float) Math.sqrt(level) * 2 - .15f));
    }
}
