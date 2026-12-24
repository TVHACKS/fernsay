package app.fernsay;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** What a rule does more reliably than a small model: leaving out "um", taking the spelling of a name from the text in front of
 * the cursor, and fitting the text in there. Same rules as windows/src/rules.rs, and shared/rule-cases.json checks both. */
final class Rules {
    /** Where the text goes. All of it is empty when the switch "Use the text nearby" is off or the app does not tell.
     * `kind` is "chat", "email", "document", "code" or empty. `before` is the last characters in front of the cursor. */
    record Near(String app, String kind, String before) {
        static final Near NONE = new Near("", "", "");
    }

    /** How much of the text in front of the cursor is used. */
    static final int MOST = 300;

    private static final String TWICE = " a an and as at be but for if in is it of on or our the then they to we with you ";
    private static final Pattern FILLER = Pattern.compile("uhh?|uhm|umm|erm|äh|ähm|öhm|euh"), WORD = Pattern.compile("[\\p{L}'’]+"),
            NAME = Pattern.compile("[\\p{L}\\p{N}](?:[\\p{L}\\p{N}\\-_'’]*[\\p{L}\\p{N}])?"), FIRST = Pattern.compile("[\\p{L}\\p{N}'’]+");

    private Rules() { }

    /** The kind of an app, from shared/apps.json. */
    static String kind(JSONObject apps, String app) throws JSONException {
        for (var kinds = apps.keys(); kinds.hasNext(); ) {
            String kind = kinds.next();
            JSONArray names = apps.getJSONArray(kind);
            for (int i = 0; i < names.length(); i++) if (names.getString(i).equalsIgnoreCase(app)) return kind;
        }
        return "";
    }

    private static boolean ordinary(String word) {
        return Sounds.everyday(word.split("['’]", 2)[0]);
    }

    /** Whether most of these words are English, which some of the rules are only made for. */
    private static boolean english(String text) {
        int all = 0, known = 0;
        for (Matcher m = WORD.matcher(text); m.find(); all++) if (ordinary(m.group()) || m.group().equals("I") || m.group().equals("a")) known++;
        return all > 0 && known * 10 >= all * 6;
    }

    private static String first(String text, boolean upper) {
        String c = text.substring(0, 1);
        return (upper ? c.toUpperCase(Locale.ROOT) : c.toLowerCase(Locale.ROOT)) + text.substring(1);
    }

    private static String core(String w) {
        return w.replaceAll("^[^\\p{L}\\p{N}]+|[^\\p{L}\\p{N}]+$", "").toLowerCase(Locale.ROOT);
    }

    /** Leaves out "um", "uh", "you know" between commas and a small word that is said twice ("if, if we"). */
    static String unfill(String text) {
        boolean english = english(text), found = false, capital = false;
        String[] all = text.trim().split("\\s+");
        List<String> out = new ArrayList<>();
        for (int i = 0; i < all.length; i++) {
            String w = all[i], me = core(w), next = i + 1 < all.length ? core(all[i + 1]) : null, last = out.isEmpty() ? "" : out.get(out.size() - 1);
            boolean after = !last.matches("(?s).*[\\p{L}\\p{N}]"), end = w.matches(".*[.?!]");
            boolean filler = (FILLER.matcher(me).matches() || english && (me.equals("um") || me.equals("er") && w.endsWith("r,"))) && (after || next != null);
            // "without, you know, wrecking": both commas belong to it.
            if (english && w.equalsIgnoreCase("you") && "know".equals(next) && all[i + 1].endsWith("know,") && last.endsWith(",")) {
                out.set(out.size() - 1, last.substring(0, last.length() - 1));
                found = true;
                i++;
                continue;
            }
            boolean twice = english && me.equals(next) && TWICE.contains(" " + me + " ") && !end;
            if (filler || twice) {
                found = true;
                capital |= !w.isEmpty() && Character.isUpperCase(w.charAt(0));
                if (end && !last.isEmpty() && !last.matches("(?s).*[.?!]")) out.set(out.size() - 1, last.replaceAll(",+$", "") + w.charAt(w.length() - 1));
                continue;
            }
            out.add(capital ? first(w, true) : w);
            capital = false;
        }
        return found ? String.join(" ", out) : text;
    }

    /** The names in the text in front of the cursor: words with a capital that are no ordinary English words, and names from code. */
    private static List<String> names(String before) {
        List<String> out = new ArrayList<>();
        for (Matcher m = NAME.matcher(before); m.find(); ) {
            String w = m.group().replaceAll("['’]s$", "");
            long big = w.chars().filter(Character::isUpperCase).count();
            if (w.length() >= 3 && w.length() <= 40 && !w.matches(".*\\p{N}.*") && (big > 0 || w.contains("_")) && (big < w.length() || w.length() <= 5) && !Sounds.everyday(w) && !out.contains(w)) out.add(w);
        }
        return out;
    }

    /** Spells a name the way the text in front of the cursor does, when it sounds the same. */
    static String spell(String text, Near near) {
        return !near.before.isEmpty() && english(text) ? Sounds.fixNear(text, names(near.before)) : text;
    }

    /** Fits the finished text in at the cursor: a capital after a sentence but not inside one, and no period after a short chat message. */
    static String fit(String text, Near near) {
        if (near.kind.equals("code") || text.isEmpty()) return text;
        Matcher m = FIRST.matcher(text);
        String first = m.lookingAt() ? m.group() : "", line = near.before.substring(near.before.lastIndexOf('\n') + 1);
        boolean small = first.isEmpty() || first.substring(1).equals(first.substring(1).toLowerCase(Locale.ROOT));
        boolean inside = line.stripTrailing().matches(".*[\\p{L}\\p{N},;(]");
        if (inside && small && !first.matches("I(['’].*)?") && !first.isEmpty() && Character.isUpperCase(first.charAt(0)) && ordinary(first)) text = first(text, false);
        else if (!inside && small && !first.isEmpty() && Character.isLowerCase(first.charAt(0))) text = first(text, true);
        String last = text.substring(text.stripTrailing().replaceAll("\\s", " ").lastIndexOf(' ') + 1);
        boolean one = Pattern.compile("[.?!](?=\\s|$)").matcher(text).results().count() == 1;
        return near.kind.equals("chat") && text.endsWith(".") && one && !text.contains("\n") && last.indexOf('.') == last.length() - 1 ? text.substring(0, text.length() - 1) : text;
    }
}
