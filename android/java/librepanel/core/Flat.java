package librepanel.core;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * The PC's short answers: a JSON object whose values are texts. (Android has a reader for JSON of
 * its own, but these classes run without Android, in their tests.)
 */
final class Flat {
    private final String text;
    private int at = 0;

    private Flat(String text) {
        this.text = text;
    }

    /** Its texts by their names; whatever else stands in it is no answer to us. */
    static Map<String, String> read(String text) throws IllegalArgumentException {
        Flat flat = new Flat(text);
        Map<String, String> read = new LinkedHashMap<>();
        flat.takes('{');
        if (flat.next() != '}') {
            do {
                String name = flat.string();
                flat.takes(':');
                read.put(name, flat.string());
            } while (flat.next() == ',' && flat.takes(','));
        }
        flat.takes('}');
        return read;
    }

    /** A text as JSON writes it. */
    static String quoted(String text) {
        StringBuilder out = new StringBuilder("\"");
        for (char c : text.toCharArray()) {
            if (c == '"' || c == '\\') out.append('\\').append(c);
            else if (c < ' ' || c > '~') out.append(String.format("\\u%04x", (int) c));
            else out.append(c);
        }
        return out.append('"').toString();
    }

    private char next() {
        while (at < text.length() && Character.isWhitespace(text.charAt(at))) at++;
        if (at >= text.length()) throw new IllegalArgumentException("it ends too early");
        return text.charAt(at);
    }

    private boolean takes(char wanted) {
        if (next() != wanted) throw new IllegalArgumentException("no " + wanted + " at " + at);
        at++;
        return true;
    }

    private String string() {
        takes('"');
        StringBuilder out = new StringBuilder();
        while (at < text.length()) {
            char c = text.charAt(at++);
            if (c == '"') return out.toString();
            if (c != '\\') {
                out.append(c);
                continue;
            }
            if (at >= text.length()) break;
            char escaped = text.charAt(at++);
            int short_ = "nrtbf".indexOf(escaped);
            if (escaped == 'u' && at + 4 <= text.length()) {
                out.append((char) Integer.parseInt(text.substring(at, at + 4), 16));
                at += 4;
            } else {
                out.append(short_ < 0 ? escaped : "\n\r\t\b\f".charAt(short_));
            }
        }
        throw new IllegalArgumentException("a text without its end");
    }
}
