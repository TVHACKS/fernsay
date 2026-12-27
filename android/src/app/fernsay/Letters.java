package app.fernsay;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/** The speech model knows 25 languages and guesses anew for each piece of speech, so English can come out in Russian. It takes
 * no language, but letters that nobody here uses can be made less likely. Speech that still comes out in them is another
 * language, and is left out. Same rules as windows/src/letters.rs. */
final class Letters {
    static final int CYRILLIC = 1, GREEK = 2;
    /** Every language may be written, so the app looks for a change of language at each pause. */
    static final int ALL = CYRILLIC | GREEK;
    /** How a tensor's name and the start of its numbers look in the file. The last layer adds one number to each word piece's score. */
    private static final byte[] LAST = "\u0042\u0010joint_net.2.bias\u004a".getBytes(StandardCharsets.ISO_8859_1);
    /** How much lower other letters score. Enough for a short English word, too little to hide real Russian. With every language
     * allowed it is needed too: short English phrases came out in Cyrillic without it. */
    static final float LESS = 4;

    private Letters() { }

    /** Which of the two the model may write. `device` is for its languages and the keyboard in use. */
    static int allowed(boolean mixed, int device) {
        return mixed ? ALL : device;
    }

    /** What a language like "ru-RU" or "uk_UA" is written in. */
    static int ofLanguage(String tag) {
        return switch (tag.toLowerCase(Locale.ROOT).split("[-_]")[0]) {
            case "bg", "ru", "uk", "be", "kk" -> CYRILLIC;
            case "el" -> GREEK;
            default -> 0;
        };
    }

    private static int ofText(String piece) {
        return piece.chars().map(c -> c >= 0x370 && c <= 0x3FF || c >= 0x1F00 && c <= 0x1FFF ? GREEK : c >= 0x400 && c <= 0x52F ? CYRILLIC : 0).reduce(0, (a, b) -> a | b);
    }

    /** Whether the text has letters that are not allowed. */
    static boolean other(String text, int allowed) {
        return (ofText(text) & ~allowed) != 0;
    }

    /** The letters most of the text is in: CYRILLIC, GREEK or 0 for others. -1 without any letters. */
    static int main(String text) {
        int[] count = new int[3];
        text.codePoints().filter(Character::isLetter).forEach(c -> count[ofText(Character.toString(c))]++);
        int most = count[1] > count[0] ? 1 : 0;
        if (count[2] > count[most]) most = 2;
        return count[most] == 0 ? -1 : most;
    }

    /** The text without the words in other letters. Numbers and dashes left alone by that are not worth keeping. */
    static String without(String text, int allowed) {
        if (!other(text, allowed)) return text;
        StringBuilder left = new StringBuilder();
        for (String word : text.trim().split("\\s+")) if (!other(word, allowed)) left.append(left.length() == 0 ? "" : " ").append(word);
        return left.chars().anyMatch(Character::isLetter) ? left.toString() : "";
    }

    /** Makes the word pieces with other letters less likely. `tokens` has a piece and its number on each line. False when this is
     * not the kind of model it knows; then `joiner` is as it was. */
    static boolean close(byte[] joiner, List<String> tokens, int allowed) {
        int at = -1;
        for (int i = 0; i + LAST.length <= joiner.length; i++) {
            int same = 0;
            while (same < LAST.length && joiner[i + same] == LAST[same]) same++;
            if (same < LAST.length) continue;
            if (at >= 0) return false;
            at = i + LAST.length;
        }
        if (at < 0) return false;
        int size = 0;
        for (int shift = 0; shift < 28; shift += 7) {
            if (at >= joiner.length) return false;
            byte b = joiner[at++];
            size |= (b & 0x7F) << shift;
            if (b >= 0) break;
        }
        if (size > joiner.length - at) return false;
        List<Integer> shut = new ArrayList<>();
        for (String line : tokens) {
            int gap = line.lastIndexOf(' ');
            if (gap < 0 || !other(line.substring(0, gap), allowed)) continue;
            int n;
            try {
                n = Integer.parseInt(line.substring(gap + 1).trim());
            } catch (NumberFormatException e) {
                return false;
            }
            if (n < 0 || n >= size / 4) return false;
            shut.add(n);
        }
        ByteBuffer scores = ByteBuffer.wrap(joiner, at, size).slice().order(ByteOrder.LITTLE_ENDIAN);
        for (int n : shut) scores.putFloat(n * 4, scores.getFloat(n * 4) - LESS);
        return true;
    }

    /** The file of this model's last part to use: its own, or a copy beside it that prefers the allowed letters, or Latin ones when all are. */
    static File joiner(File dir, int allowed) {
        File own = new File(dir, "joiner.int8.onnx"), copy = new File(dir, "joiner.letters.onnx");
        try {
            byte[] all = Files.readAllBytes(own.toPath());
            if (!close(all, Files.readAllLines(new File(dir, "tokens.txt").toPath()), allowed == ALL ? 0 : allowed)) return own;
            Files.write(copy.toPath(), all);
            return copy;
        } catch (IOException e) {
            return own;
        }
    }
}
