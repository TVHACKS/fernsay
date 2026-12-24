package app.fernsay;

import java.util.ArrayList;
import java.util.List;

/** Notices when you correct a word that Fernsay wrote. Same rules as windows/src/learn.rs. shared/learn-cases.json checks both. */
final class Learn {
    private static final int NEAR = 3, MOST = 3;

    private Learn() { }

    private record Word(String text, int start, int end) { }

    private static List<Word> words(String t) {
        List<Word> out = new ArrayList<>();
        for (int at = 0; at < t.length(); ) {
            int from = at;
            while (at < t.length() && !Character.isWhitespace(t.charAt(at))) at++;
            int to = at++;
            while (from < to && !Character.isLetterOrDigit(t.charAt(from))) from++;
            while (to > from && !Character.isLetterOrDigit(t.charAt(to - 1))) to--;
            if (from < to) out.add(new Word(t.substring(from, to), from, to));
        }
        return out;
    }

    private static boolean same(List<Word> a, int i, List<Word> b, int j, int n) {
        for (int k = 0; k < n; k++) if (!a.get(i + k).text.equals(b.get(j + k).text)) return false;
        return true;
    }

    /** The spelling you put in place of a word that sounds like it, when it is worth adding to the dictionary. Else null. */
    static String learn(String wrote, String now, List<String> listed) {
        List<Word> a = words(wrote), b = words(now);
        String best = null;
        int size = Integer.MAX_VALUE;
        for (int k = 0; k < a.size(); k++) {
            int before = Math.min(NEAR, k);
            for (int n = 1; n <= Math.min(MOST, a.size() - k); n++) {
                int after = Math.min(NEAR, a.size() - k - n);
                if (before + after == 0) continue;
                for (int i = before; i < b.size(); i++) {
                    if (!same(a, k - before, b, i - before, before)) continue;
                    for (int m = 1; m <= Math.min(MOST, b.size() - i); m++) {
                        int end = i + m + after;
                        // A change of the last word counts only at the end of the field.
                        if (end > b.size() || after == 0 && end != b.size() || size <= n + m || !same(a, k + n, b, i + m, after)) continue;
                        String old = wrote.substring(a.get(k).start, a.get(k + n - 1).end), next = now.substring(b.get(i).start, b.get(i + m - 1).end);
                        // The same word at either end means the real change is smaller.
                        if (a.get(k).text.equals(b.get(i).text) || a.get(k + n - 1).text.equals(b.get(i + m - 1).text)
                                || next.length() < 3 || next.length() > 30 || listed.stream().anyMatch(next::equalsIgnoreCase)) continue;
                        // With the word in the dictionary, the old text would have come out right.
                        if (!Sounds.everyday(next) && Sounds.fix(old, List.of(next)).equals(next)) {
                            best = next;
                            size = n + m;
                        }
                    }
                }
            }
        }
        return best;
    }
}
