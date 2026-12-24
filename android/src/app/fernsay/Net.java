package app.fernsay;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONException;
import org.json.JSONObject;

/** Where a model server is, and one request to it. Plain HTTP stays inside your own network; everything else uses HTTPS.
 * Same rules as windows/src/net.rs. */
final class Net {
    private static final int LARGEST = 8 << 20; // some services list hundreds of models
    private static final Pattern NAME = Pattern.compile("(\\[[0-9a-fA-F:.]+]|[^:\\[\\]]+|[0-9a-fA-F:]*:[0-9a-fA-F:]*:[0-9a-fA-F:.]*?)(?::(\\d{1,5}))?");

    /** `url` is what comes before "/models" and "/chat/completions". `home` is your own network, a VPN, or this phone. */
    record Place(String url, boolean home) { }

    /** An answer other than status 200, with what the server said about it. */
    static final class Refused extends IOException {
        final int status;

        Refused(int status, String said) {
            super(said);
            this.status = status;
        }
    }

    /** Something about the address or key that the user can put right. */
    static final class Wrong extends IOException {
        Wrong(String what) {
            super(what);
        }
    }

    /** Addresses that the internet does not route, and those that VPNs like Tailscale use. */
    private static boolean isPrivate(InetAddress a) {
        byte[] b = a.getAddress();
        if (a.isLoopbackAddress() || a.isLinkLocalAddress()) return true;
        return b.length == 4 ? a.isSiteLocalAddress() || (b[0] == 100 && (b[1] & 0xC0) == 64) : (b[0] & 0xFE) == 0xFC;
    }

    /** Reads an address the way people type it. `own` is Fernsay's server program, which listens on port 8770.
     * Without "http://" or "https://" it is HTTP at home and HTTPS anywhere else. */
    static Place place(String typed, boolean own) throws IOException {
        String t = typed.trim(), low = t.toLowerCase(Locale.ROOT);
        Boolean secure = low.startsWith("https://") ? Boolean.TRUE : low.startsWith("http://") ? Boolean.FALSE : null;
        String rest = (secure == null ? t : t.substring(secure ? 8 : 7)).split("[?#]", 2)[0];
        int cut = rest.indexOf('/');
        String name = cut < 0 ? rest : rest.substring(0, cut), path = cut < 0 ? "" : rest.substring(cut);
        Matcher m = NAME.matcher(name);
        if (!rest.matches("[!-~]+") || rest.contains("@") || rest.contains("\\") || !m.matches()) throw new Wrong("address");
        path = path.replaceFirst("/+$", "").replaceFirst("/chat/completions$|/models$", "").replaceFirst("/+$", "");
        path = own ? "" : path.isEmpty() ? "/v1" : path;
        String host = m.group(1);
        int port = m.group(2) == null ? 0 : Integer.parseInt(m.group(2));
        if (m.group(2) != null && (port < 1 || port > 65535)) throw new Wrong("address");
        boolean home = true;
        try {
            for (InetAddress a : InetAddress.getAllByName(host)) home &= isPrivate(a);
        } catch (IOException | SecurityException e) {
            throw new Wrong("address");
        }
        if (secure == null) secure = !home;
        if (!secure && !home) throw new Wrong("not safe");
        if (port == 0) port = secure ? 443 : own ? 8770 : 80;
        if (host.contains(":") && !host.startsWith("[")) host = "[" + host + "]";
        return new Place((secure ? "https://" : "http://") + host + ":" + port + path, home);
    }

    /** Sends `body` as JSON, or only asks when it is null. Gives up after `limit` milliseconds without an answer. */
    static JSONObject ask(Place to, String path, String key, JSONObject body, long limit) throws IOException, JSONException {
        if (!key.matches("[ -~]*")) throw new Wrong("key");
        HttpURLConnection c = (HttpURLConnection) new URL(to.url + path).openConnection();
        boolean done = false;
        try {
            c.setInstanceFollowRedirects(false); // the key must not go to another address
            c.setConnectTimeout(to.home ? 300 : 3000);
            c.setReadTimeout((int) Math.max(1, limit));
            c.setRequestProperty("Accept", "application/json");
            if (!key.isEmpty()) c.setRequestProperty("Authorization", "Bearer " + key);
            if (body != null) {
                c.setDoOutput(true);
                c.setRequestProperty("Content-Type", "application/json");
                try (OutputStream o = c.getOutputStream()) {
                    o.write(body.toString().getBytes(StandardCharsets.UTF_8));
                }
            }
            int status = c.getResponseCode();
            try (InputStream in = status < 400 ? c.getInputStream() : c.getErrorStream()) {
                byte[] all = in == null ? new byte[0] : in.readNBytes(LARGEST);
                if (all.length == LARGEST) throw new IOException("reply too large");
                String text = new String(all, StandardCharsets.UTF_8);
                if (status != 200) throw new Refused(status, why(text));
                done = true; // the connection stays open for the next request, which then skips the handshake
                return new JSONObject(text);
            }
        } finally {
            if (!done) c.disconnect();
        }
    }

    /** Most servers say what is wrong in "error", as text or with a "message". */
    private static String why(String reply) {
        try {
            JSONObject o = new JSONObject(reply), e = o.optJSONObject("error");
            String said = e != null ? e.optString("message") : o.optString("error", o.optString("message"));
            return said.substring(0, Math.min(200, said.length()));
        } catch (JSONException e) {
            return "";
        }
    }
}
