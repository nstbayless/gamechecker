package org.gamechecker;

import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Identify game ROMs and disc images.
 *
 * <pre>
 * try (GameChecker gc = new GameChecker()) {
 *     Map&lt;String, Object&gt; game = gc.identify("Super Mario Land (World).gb");
 *     System.out.println(game.get("certainty") + " " + game.get("name"));
 * }
 * </pre>
 *
 * Needs the native library: System.loadLibrary("gamechecker"), so on java.library.path, or the
 * path in the system property gamechecker.lib. Results are Maps, Lists, Strings, Doubles (whole
 * numbers as Longs), Booleans and nulls; see include/gamechecker.h for the fields.
 */
public final class GameChecker implements AutoCloseable {
    static {
        String path = System.getProperty("gamechecker.lib");
        if (path != null) System.load(path);
        else System.loadLibrary("gamechecker");
    }

    private long handle;

    /** The databases at their default places. */
    public GameChecker() throws IOException {
        this(null, null);
    }

    /** db: libretro's index; ra: RetroAchievements' list; null for the default place. */
    public GameChecker(String db, String ra) throws IOException {
        handle = open(db, ra);
    }

    @Override
    public synchronized void close() {
        if (handle != 0) close(handle);
        handle = 0;
    }

    private synchronized long handle() throws IOException {
        if (handle == 0) throw new IOException("the GameChecker is closed");
        return handle;
    }

    /** What a file is. */
    @SuppressWarnings("unchecked")
    public Map<String, Object> identify(String path) throws IOException {
        return (Map<String, Object>) Json.parse(identifyJson(handle(), path));
    }

    /** Likely picture addresses: {"boxart": [{url, release}, ...], ...}, without using the network. */
    @SuppressWarnings("unchecked")
    public Map<String, Object> artwork(Map<String, Object> game) throws IOException {
        return (Map<String, Object>) Json.parse(artworkJson(handle(), Json.write(game)));
    }

    /** The pictures that exist: {"boxart": {url, release} or null, ...}, checked with the server. */
    @SuppressWarnings("unchecked")
    public Map<String, Object> findArtwork(Map<String, Object> game) throws IOException {
        return (Map<String, Object>) Json.parse(findArtworkJson(handle(), Json.write(game)));
    }

    @SuppressWarnings("unchecked")
    public static Map<String, Object> systemIcons(String systemId, String theme) throws IOException {
        return (Map<String, Object>) Json.parse(systemIconsJson(systemId, theme));
    }

    @SuppressWarnings("unchecked")
    public static List<Object> sources(String db, String ra) throws IOException {
        return (List<Object>) Json.parse(sourcesJson(db, ra));
    }

    /**
     * Download and convert "libretro", "retroachievements", "retroachievements-hubs" (series and
     * genres; needs {@link #setRetroAchievementsKey}), or all (null; the hubs only if a key is set).
     */
    public static void updateDatabases(String sourceId, String db, String ra) throws IOException {
        update(sourceId, db, ra);
    }

    /**
     * The RetroAchievements web API key (from your RetroAchievements settings page), needed only to
     * download "retroachievements-hubs". Kept for this process, never saved; null or "" forgets it,
     * falling back to $GAMECHECKER_RA_KEY.
     */
    public static native void setRetroAchievementsKey(String key);

    /** Whether a key is set, here or in $GAMECHECKER_RA_KEY. */
    public static native boolean hasRetroAchievementsKey();

    @SuppressWarnings("unchecked")
    public static List<Object> listRoms(String folder) throws IOException {
        return (List<Object>) Json.parse(listRomsJson(folder));
    }

    public static String libraryVersion() {
        return version();
    }

    private static native long open(String db, String ra) throws IOException;
    private static native void close(long handle);
    private static native String identifyJson(long handle, String path) throws IOException;
    private static native String artworkJson(long handle, String game) throws IOException;
    private static native String findArtworkJson(long handle, String game) throws IOException;
    private static native String systemIconsJson(String systemId, String theme) throws IOException;
    private static native String sourcesJson(String db, String ra) throws IOException;
    private static native void update(String sourceId, String db, String ra) throws IOException;
    private static native String listRomsJson(String folder) throws IOException;
    private static native String version();

    /** Just enough JSON for the library's results. */
    static final class Json {
        private final String s;
        private int i;

        private Json(String s) {
            this.s = s;
        }

        static Object parse(String text) throws IOException {
            if (text == null) return null;
            Json j = new Json(text);
            Object v = j.value();
            j.space();
            if (j.i != text.length()) throw new IOException("bad JSON from gamechecker");
            return v;
        }

        private void space() {
            while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++;
        }

        private Object value() throws IOException {
            space();
            if (i >= s.length()) throw new IOException("bad JSON from gamechecker");
            char c = s.charAt(i);
            if (c == '{') {
                Map<String, Object> m = new LinkedHashMap<>();
                i++;
                space();
                if (s.charAt(i) == '}') { i++; return m; }
                while (true) {
                    space();
                    String k = string();
                    space();
                    i++; // ':'
                    m.put(k, value());
                    space();
                    if (s.charAt(i++) == '}') return m;
                }
            }
            if (c == '[') {
                List<Object> l = new ArrayList<>();
                i++;
                space();
                if (s.charAt(i) == ']') { i++; return l; }
                while (true) {
                    l.add(value());
                    space();
                    if (s.charAt(i++) == ']') return l;
                }
            }
            if (c == '"') return string();
            if (s.startsWith("null", i)) { i += 4; return null; }
            if (s.startsWith("true", i)) { i += 4; return Boolean.TRUE; }
            if (s.startsWith("false", i)) { i += 5; return Boolean.FALSE; }
            int start = i;
            while (i < s.length() && "+-0123456789.eE".indexOf(s.charAt(i)) >= 0) i++;
            String n = s.substring(start, i);
            if (n.isEmpty()) throw new IOException("bad JSON from gamechecker");
            if (n.matches("-?\\d+")) {
                try { return Long.parseLong(n); } catch (NumberFormatException e) { /* too big */ }
            }
            return Double.parseDouble(n);
        }

        private String string() throws IOException {
            if (s.charAt(i) != '"') throw new IOException("bad JSON from gamechecker");
            StringBuilder b = new StringBuilder();
            i++;
            while (true) {
                char c = s.charAt(i++);
                if (c == '"') return b.toString();
                if (c != '\\') { b.append(c); continue; }
                char e = s.charAt(i++);
                switch (e) {
                    case 'n': b.append('\n'); break;
                    case 't': b.append('\t'); break;
                    case 'r': b.append('\r'); break;
                    case 'b': b.append('\b'); break;
                    case 'f': b.append('\f'); break;
                    case 'u': b.append((char) Integer.parseInt(s.substring(i, i + 4), 16)); i += 4; break;
                    default: b.append(e);
                }
            }
        }

        static String write(Object v) {
            StringBuilder b = new StringBuilder();
            write(b, v);
            return b.toString();
        }

        private static void write(StringBuilder b, Object v) {
            if (v == null) b.append("null");
            else if (v instanceof String) {
                b.append('"');
                for (char c : ((String) v).toCharArray()) {
                    if (c == '"' || c == '\\') b.append('\\').append(c);
                    else if (c < 0x20) b.append(String.format("\\u%04x", (int) c));
                    else b.append(c);
                }
                b.append('"');
            } else if (v instanceof Map) {
                b.append('{');
                boolean first = true;
                for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) {
                    if (!first) b.append(',');
                    first = false;
                    write(b, String.valueOf(e.getKey()));
                    b.append(':');
                    write(b, e.getValue());
                }
                b.append('}');
            } else if (v instanceof List) {
                b.append('[');
                boolean first = true;
                for (Object o : (List<?>) v) {
                    if (!first) b.append(',');
                    first = false;
                    write(b, o);
                }
                b.append(']');
            } else b.append(v);
        }
    }
}
