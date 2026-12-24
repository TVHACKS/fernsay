package app.fernsay;

import java.util.Locale;

/** Long dictations are cleaned a few sentences at a time while you still talk. Same rules as windows/src/ahead.rs. */
final class Ahead {
    private static final int BLOCK = Recorder.RATE / 50, LEAST = 8 * Recorder.RATE, PAUSE = 30, WORDS = 20;

    private Ahead() { }

    /** The middle of the last pause between `from` and `to`, when there is enough speech before it to clean on its own. Else -1. */
    static int pause(float[] audio, int from, int to) {
        if (to - from < LEAST + PAUSE * BLOCK) return -1;
        float[] peaks = new float[(to - from) / BLOCK];
        float quiet = 0;
        for (int i = 0; i < peaks.length; i++) {
            for (int j = 0; j < BLOCK; j++) peaks[i] = Math.max(peaks[i], Math.abs(audio[from + i * BLOCK + j]));
            quiet = Math.max(quiet, peaks[i] * .08f);
        }
        int run = 0;
        for (int i = peaks.length - 1; i >= LEAST / BLOCK; i--) {
            run = peaks[i] <= quiet ? run + 1 : 0;
            if (run == PAUSE) return from + (i + PAUSE / 2) * BLOCK;
        }
        return -1;
    }

    /** Whether these words are whole sentences and enough of them. */
    static boolean whole(String text) {
        return text.matches("(?s).*[.?!]") && text.trim().split("\\s+").length >= WORDS;
    }

    /** Whether the words take back something said just before, so the two belong together. */
    static boolean corrects(String text) {
        String start = text.toLowerCase(Locale.ROOT).replaceAll("[^\\p{L}\\p{N}]+", " ").trim() + " ";
        return start.matches("(no|wait|sorry|actually|scratch|rather|nevermind|never mind|i mean|let me|or rather|(make|delete|forget|strike|take) that) .*");
    }

    private static boolean item(String line) {
        return line.matches("(- |[0-9]+\\. ).*");
    }

    /** Puts two cleaned parts together. A list keeps its own lines. */
    static String join(String a, String b) {
        if (a.isEmpty() || b.isEmpty()) return a + b;
        return a + (item(a.substring(a.lastIndexOf('\n') + 1)) || item(b.split("\n", 2)[0]) ? "\n" : " ") + b;
    }
}
