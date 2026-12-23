package librepanel.core;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** The first lines of an HTTP request or answer: its line and its headers. */
final class Head {
    private static final int MOST = 16 * 1024;
    private static final String END = "\r\n\r\n";

    /** "GET /path HTTP/1.1" or "HTTP/1.1 200 OK" */
    final String line;

    private final List<String[]> headers = new ArrayList<>();

    private Head(String line) {
        this.line = line;
    }

    /** Read up to the empty line and no byte further: what follows is the body's. (Byte by byte:
     * from a buffered stream.) */
    static Head read(InputStream in) throws IOException {
        StringBuilder text = new StringBuilder();
        for (int ended = 0; ended < END.length(); ) {
            int c = in.read();
            if (c < 0) throw new EOFException();
            if (text.length() >= MOST) throw new IOException("a head too long");
            text.append((char) c); // (each byte a letter, whatever it means)
            ended = c == END.charAt(ended) ? ended + 1 : c == '\r' ? 1 : 0;
        }
        text.setLength(text.length() - END.length());
        String[] lines = text.toString().split("\r\n", -1);
        Head head = new Head(lines[0]);
        for (int i = 1; i < lines.length; i++) {
            int colon = lines[i].indexOf(':');
            String name = colon < 0 ? "" : lines[i].substring(0, colon);
            if (!name.matches("[A-Za-z0-9_-]+")) throw new IOException("a header without a name");
            head.headers.add(new String[] {name, lines[i].substring(colon + 1).trim()});
        }
        return head;
    }

    /** A header by its name; null where it is not there, or there twice. */
    String header(String name) {
        String found = null;
        for (String[] each : headers) {
            if (!each[0].equalsIgnoreCase(name)) continue;
            if (found != null) return null;
            found = each[1];
        }
        return found;
    }

    boolean has(String name) {
        for (String[] each : headers) if (each[0].equalsIgnoreCase(name)) return true;
        return false;
    }

    /** All its headers but these, each as a line. */
    String without(String... names) {
        StringBuilder out = new StringBuilder();
        for (String[] each : headers) {
            boolean left = false;
            for (String name : names) left |= each[0].equalsIgnoreCase(name);
            if (!left) out.append(each[0]).append(": ").append(each[1]).append("\r\n");
        }
        return out.toString();
    }

    /** How long the body is; -1 where the head does not say. */
    long length() throws IOException {
        if (!has("Content-Length")) return -1;
        String told = header("Content-Length");
        if (told == null || !told.matches("\\d{1,18}")) throw new IOException("a strange length");
        return Long.parseLong(told);
    }

    /** An answer's status. */
    int status() throws IOException {
        if (!line.matches("HTTP/1\\.[01] [1-5]\\d\\d( .*)?")) throw new IOException("no answer");
        return Integer.parseInt(line.substring(9, 12));
    }

    static byte[] bytes(String text) {
        return text.getBytes(StandardCharsets.ISO_8859_1);
    }
}
