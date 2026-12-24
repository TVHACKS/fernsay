package app.fernsay;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** The settings of shared/settings.json, each one safe to use as it is, and the dictionary. Same rules as windows/src/knobs.rs. */
final class Config {
    private static Map<String, JSONObject> items = Map.of();
    private final JSONObject all = new JSONObject();
    final List<Tidy.Term> terms = new ArrayList<>();

    /** Takes the list. What it says under "phone" counts before the rest. */
    static void load(String list) throws JSONException {
        Map<String, JSONObject> out = new LinkedHashMap<>();
        JSONArray groups = new JSONArray(list);
        for (int g = 0; g < groups.length(); g++) {
            JSONArray some = groups.getJSONObject(g).getJSONArray("items");
            for (int i = 0; i < some.length(); i++) {
                JSONObject item = some.getJSONObject(i), mine = item.optJSONObject("phone");
                if (item.optString("on").equals("pc")) continue;
                for (var k = mine == null ? List.<String>of().iterator() : mine.keys(); k.hasNext(); ) {
                    String name = k.next();
                    item.put(name, mine.get(name));
                }
                out.put(item.getString("id"), item);
            }
        }
        items = out;
    }

    static boolean has(String id) {
        return items.containsKey(id);
    }

    /** The value as it may be used: numbers go to the nearest allowed one. Null when it makes no sense or the setting is unknown. */
    static Object valid(String id, Object v) {
        JSONObject item = items.get(id);
        if (item == null) return null;
        return switch (item.optString("type")) {
            case "number" -> v instanceof Number n ? (Object) Math.max(item.optInt("min"), Math.min(item.optInt("max"), (int) Math.round(n.doubleValue()))) : null;
            case "switch" -> v instanceof Boolean ? v : null;
            case "pick" -> {
                JSONArray options = item.optJSONArray("options");
                for (int i = 0; options != null && i < options.length(); i++) if (options.optJSONArray(i).opt(0).equals(v)) yield v;
                yield null;
            }
            case "color" -> v instanceof String s && s.matches("#[0-9a-fA-F]{6}") ? s.toLowerCase(java.util.Locale.ROOT) : null;
            default -> v instanceof String s && s.length() <= item.optInt("most", 500) ? s : null;
        };
    }

    /** Settings in `saved` that are missing or make no sense get their default. */
    Config(JSONObject saved) {
        try {
            for (var i : items.entrySet()) {
                Object v = valid(i.getKey(), saved.opt(i.getKey()));
                all.put(i.getKey(), v == null ? i.getValue().get("default") : v);
            }
        } catch (JSONException e) {
            throw new IllegalStateException(e); // the list itself is broken, which Checks would have found
        }
        JSONArray a = saved.optJSONArray("terms");
        for (int i = 0; a != null && i < a.length(); i++) {
            JSONObject t = a.optJSONObject(i);
            if (t != null && !t.optString("word").isEmpty()) terms.add(new Tidy.Term(t.optString("word"), t.optString("heard")));
        }
    }

    /** For the settings page. */
    JSONObject all() {
        return all;
    }

    String text(String id) {
        return all.optString(id);
    }

    int num(String id) {
        return all.optInt(id);
    }

    boolean on(String id) {
        return all.optBoolean(id);
    }

    int color(String id) {
        return 0xFF000000 | Integer.parseInt(text(id).substring(1), 16);
    }

    /** Whether this phone's own model may do the cleanup. */
    boolean here() {
        return text("source").equals("auto") || text("source").equals("device");
    }

    boolean server() {
        return (text("source").equals("auto") || text("source").equals("server")) && !text("gateway").isBlank();
    }
}
