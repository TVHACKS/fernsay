package app.fernsay;

import java.util.ArrayList;
import java.util.List;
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

    /** Where a long recording is cut into pieces of 8 to 25 s: in the quietest 0.2 s. The speech model loses words in longer ones. */
    static List<Integer> cuts(float[] audio) {
        List<Integer> all = new ArrayList<>();
        for (int from = 0; audio.length - from > 25 * Recorder.RATE; from = all.get(all.size() - 1)) {
            float[] peaks = new float[20 * Recorder.RATE / BLOCK];
            for (int i = 0; i < peaks.length; i++) for (int j = 0; j < BLOCK; j++) peaks[i] = Math.max(peaks[i], Math.abs(audio[from + i * BLOCK + j]));
            int at = 0;
            float least = Float.MAX_VALUE;
            for (int i = peaks.length - 6; i >= LEAST / BLOCK; i--) {
                float near = 0;
                for (int j = i - 5; j < i + 5; j++) near = Math.max(near, peaks[j]);
                if (near < least) {
                    least = near;
                    at = i;
                }
            }
            all.add(from + at * BLOCK);
        }
        return all;
    }

    /** How loud each 0.02 s is. */
    private static float[] peaks(float[] audio) {
        float[] peaks = new float[audio.length / BLOCK];
        for (int i = 0; i < peaks.length; i++) for (int j = 0; j < BLOCK; j++) peaks[i] = Math.max(peaks[i], Math.abs(audio[i * BLOCK + j]));
        return peaks;
    }

    private static float quiet(float[] peaks) {
        float most = 0;
        for (float p : peaks) most = Math.max(most, p);
        return most * .08f;
    }

    /** Whether there are fewer than 1.5 words for each second of sound. Normal speech has 2 to 5. */
    static boolean sparse(float[] audio, String text) {
        float[] peaks = peaks(audio);
        float quiet = quiet(peaks);
        int sound = 0;
        for (float p : peaks) if (p > quiet) sound++;
        return words(text) * 100 < sound * 3;
    }

    static int words(String text) {
        return text.isBlank() ? 0 : text.trim().split("\\s+").length;
    }

    /** The middle of the longest pause of at least 0.1 s with a second or more on both sides, or -1. That is where a piece with
     * another language in it is cut: heard as a whole, the model picks one language and loses what was said in the other. */
    static int split(float[] audio) {
        float[] peaks = peaks(audio);
        float quiet = quiet(peaks);
        int longest = 4, at = -1;
        for (int i = 0, from = 0; i < peaks.length; i++) {
            if (peaks[i] > quiet) from = i + 1;
            else if (i + 1 - from > longest && from >= 50 && peaks.length - i > 50 && (i + 1 == peaks.length || peaks[i + 1] > quiet)) {
                longest = i + 1 - from;
                at = (from + i + 1) / 2 * BLOCK;
            }
        }
        return at;
    }

    /** Where the phrases of a recording end: at pauses of 0.3 s or more, a second at least each. The last one is the end. */
    static List<Integer> phrases(float[] audio) {
        float[] peaks = peaks(audio);
        float quiet = quiet(peaks);
        List<Integer> all = new ArrayList<>();
        for (int i = 0, from = 0, start = 0; i < peaks.length; i++) {
            if (peaks[i] <= quiet && i + 1 < peaks.length && peaks[i + 1] <= quiet) continue;
            int to = peaks[i] <= quiet ? i + 1 : i, mid = (from + to) / 2;
            if (to - from >= 15 && mid - start >= 50 && peaks.length - mid >= 50) {
                all.add(mid * BLOCK);
                start = mid;
            }
            from = i + 1;
        }
        all.add(audio.length);
        return all;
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
