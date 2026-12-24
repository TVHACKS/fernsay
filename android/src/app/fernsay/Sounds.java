package app.fernsay;

import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.text.Normalizer;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/**
 * Finds dictionary words in a transcript by how they sound, so only the wanted spelling has to be listed.
 * Same rules as windows/src/sounds.rs, where they are explained. shared/dictionary-cases.json checks both.
 * The sound code and the idea of sparing ordinary words come from btahir/saylark (MIT, see THIRD_PARTY.md).
 */
final class Sounds {
    private static final String JOINING = " a all am an and are as at be by do for from go had has he her his i if in is it its me my no not of on or our she so that the then they this to up us was we were with you your ";
    private static final String DATES = " monday tuesday wednesday thursday friday saturday sunday january february march april june july august september october november december ";
    private static volatile Set<String> ordinary = Set.of();

    private Sounds() {}

    /** Takes the list of ordinary English words, one per line. */
    static void load(InputStream words) throws IOException {
        ordinary = new HashSet<>(List.of(new String(words.readAllBytes(), StandardCharsets.US_ASCII).split("\n")));
    }

    /** Whether every part of this name is an ordinary word, so sound alone cannot tell it was meant. */
    static boolean everyday(String name) {
        for (String w : name.split("[ -]")) if (!ordinary.contains(spelling(w))) return false;
        return true;
    }

    private static String spelling(String s) {
        return Normalizer.normalize(s.toLowerCase(Locale.ROOT), Normalizer.Form.NFD).replaceAll("[^a-z0-9]", "");
    }

    private static String sound(String key) {
        StringBuilder m = new StringBuilder();
        for (int i = 0; i < key.length(); i++) {
            char c = key.charAt(i), next = i + 1 < key.length() ? key.charAt(i + 1) : ' ';
            boolean soft = "eiy".indexOf(next) >= 0;
            if (key.startsWith("sch", i)) {
                m.append("SK");
                i += 2;
                continue;
            }
            String two = switch ("" + c + next) {
                case "ph" -> "F";
                case "sh", "ch" -> "X";
                case "ck", "gh" -> "K";
                case "dg" -> "J";
                case "th" -> "0";
                default -> "";
            };
            if (!two.isEmpty()) {
                m.append(two);
                i++;
                continue;
            }
            m.append(switch (c) {
                case 'a', 'e', 'i', 'o', 'u', 'y', 'w', 'h' -> "a";
                case 'p', 'b' -> "P";
                case 's', 'z' -> "S";
                case 'c' -> soft ? "S" : "K";
                case 'g' -> soft ? "J" : "K";
                case 'j' -> "J";
                case 'k', 'q' -> "K";
                case 't', 'd' -> "T";
                case 'v', 'f' -> "F";
                case 'x' -> "KS";
                default -> String.valueOf(Character.toUpperCase(c));
            });
        }
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < m.length(); i++) {
            char c = m.charAt(i);
            boolean silent = c == 'R' && i > 0 && m.charAt(i - 1) == 'a' && (i + 1 == m.length() || m.charAt(i + 1) != 'a');
            if (c == 'a' && i == 0) out.append('A');
            else if (c != 'a' && !silent && (out.length() == 0 || out.charAt(out.length() - 1) != c)) out.append(c);
        }
        return out.toString();
    }

    private static double alike(String a, String b) {
        int[] row = new int[b.length() + 1];
        for (int j = 0; j <= b.length(); j++) row[j] = j;
        for (int i = 0; i < a.length(); i++) {
            int corner = row[0];
            row[0] = i + 1;
            for (int j = 0; j < b.length(); j++) {
                int cost = corner + (a.charAt(i) == b.charAt(j) ? 0 : 1);
                corner = row[j + 1];
                row[j + 1] = Math.min(cost, Math.min(corner, row[j]) + 1);
            }
        }
        int length = Math.max(a.length(), b.length());
        return length == 0 ? 1 : 1 - (double) row[b.length()] / length;
    }

    private record Word(String word, String key, String sound, boolean ordinary, boolean near) {
        static Word of(String word, boolean near) {
            String key = spelling(word);
            return new Word(word, key, Sounds.sound(key), everyday(word), near);
        }
    }

    private record Piece(int start, int end, String key, boolean joined) {}

    private record Match(double score, String end) {}

    private static boolean space(char c) {
        return Character.isWhitespace(c) || c == ' ' || c == '–' || c == '—';
    }

    private static List<Piece> pieces(String text) {
        List<Piece> out = new ArrayList<>();
        for (int at = 0; at < text.length(); ) {
            int from = at;
            boolean gap = space(text.charAt(at));
            while (at < text.length() && space(text.charAt(at)) == gap) at++;
            int to = at;
            while (from < to && !Character.isLetterOrDigit(text.charAt(from))) from++;
            while (to > from && !Character.isLetterOrDigit(text.charAt(to - 1))) to--;
            if (from == to) continue;
            if (to - from > 2 && "sS".indexOf(text.charAt(to - 1)) >= 0 && "'’".indexOf(text.charAt(to - 2)) >= 0) to -= 2;
            boolean joined = !out.isEmpty() && text.substring(out.get(out.size() - 1).end, from).chars().allMatch(c -> c == ' ');
            out.add(new Piece(from, to, spelling(text.substring(from, to)), joined));
        }
        return out;
    }

    /** The vowel sound a word ends with. An e alone is silent. */
    private static char close(String key) {
        char c = key.endsWith("ie") ? 'i' : key.charAt(key.length() - 1);
        return c == 'y' ? 'i' : "aiou".indexOf(c) >= 0 ? c : ' ';
    }

    /** 0 when these words are not the term. */
    private static double score(List<Piece> words, String key, Word term) {
        if (key.equals(term.key)) return term.ordinary ? 0 : 3;
        if (term.ordinary || key.length() < 4 || term.key.length() < 4) return 0;
        int shorter = Math.min(key.length(), term.key.length()), longer = Math.max(key.length(), term.key.length());
        double p = shorter * 20 < longer * 9 ? 0 : alike(key, term.key);
        if (p < .45) return 0;
        boolean many = words.size() > 1, usual = words.stream().allMatch(w -> ordinary.contains(w.key));
        if (usual && !many) return 0;
        if (many && words.stream().anyMatch(w -> JOINING.contains(" " + w.key + " "))) return 0;
        String heard = sound(key);
        double s = alike(heard, term.sound);
        boolean same = s == 1;
        if (term.near) return same && p >= (usual ? .65 : .55) && close(key) == close(term.key) && !DATES.contains(" " + key + " ") ? s + p : 0;
        return (usual ? same && p >= .65 : (s >= .8 && p >= .7) || (same && heard.length() >= 4)) ? s + p : 0;
    }

    private static Match rate(List<Piece> span, Word t) {
        StringBuilder all = new StringBuilder();
        for (Piece p : span) all.append(p.key);
        String key = all.toString();
        double single = score(span, key, t);
        double plural = key.endsWith("s") && !t.key.endsWith("s") ? score(span, key.substring(0, key.length() - 1), t) : 0;
        return plural > single ? new Match(plural, "s") : new Match(single, "");
    }

    /** Writes the listed words where the transcript has something that sounds like them. */
    static String fix(String text, List<String> words) {
        return write(text, words, false);
    }

    /** The same with names from the text nearby, which need more proof than the user's own words. */
    static String fixNear(String text, List<String> names) {
        return write(text, names, true);
    }

    private static String write(String text, List<String> words, boolean near) {
        List<Word> terms = new ArrayList<>();
        for (String w : words) if (w.matches("(?s)[\\p{L}\\p{N}](.*[\\p{L}\\p{N}])?") && !spelling(w).isEmpty()) terms.add(Word.of(w, near));
        List<Piece> all = pieces(text);
        StringBuilder out = new StringBuilder();
        int done = 0;
        for (int i = 0; i < all.size(); ) {
            int length = 0;
            double best = 0;
            String write = "";
            for (int n = 1; n <= 3 && i + n <= all.size() && (n == 1 || all.get(i + n - 1).joined); n++) {
                List<Piece> span = all.subList(i, i + n);
                for (Word t : terms) {
                    Match m = rate(span, t);
                    if (m.score == 0 || (length == n && m.score <= best)) continue;
                    if (n > 1 && (rate(span.subList(1, n), t).score >= m.score || rate(span.subList(0, n - 1), t).score >= m.score)) continue;
                    length = n;
                    best = m.score;
                    write = t.word + m.end;
                }
            }
            if (length > 0) {
                out.append(text, done, all.get(i).start).append(write);
                done = all.get(i + length - 1).end;
            }
            i += Math.max(1, length);
        }
        return out.append(text.substring(done)).toString();
    }
}
