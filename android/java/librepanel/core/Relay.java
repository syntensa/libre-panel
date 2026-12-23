package librepanel.core;

import java.io.BufferedInputStream;
import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * What stands between the app's page and the PC: a small server on this device alone (127.0.0.1)
 * that passes the page's requests on to the PC, and the PC's answers back as they come.
 *
 * <p>Why the page is not opened at the PC's own address: browsers keep their quickest way to show
 * a video (WebCodecs) for pages that came over https or from the device itself. An address at home
 * is neither, 127.0.0.1 is the second. And the page's address stays the same when the PC's changes.
 *
 * <p>Any app on the device can reach 127.0.0.1. So every path begins with a word nobody else knows
 * ({@code word}); without it nothing is answered, and nothing is asked of the PC. The page can ask
 * for the PC ({@code pc/...}) and for the app's own files ({@code own/...}: the demonstration), and
 * for nothing else in the world.
 */
public final class Relay implements Closeable {
    /** The app's side of it. */
    public interface App {
        /** Where the PC is now; null where that is not known. */
        InetSocketAddress pc();

        /** The PC answered. */
        void answered();

        /** The PC did not answer. */
        void missed();

        /** One of the app's own files; null where there is none of that name. */
        InputStream own(String name) throws IOException;
    }

    /** Connections at once: a page opens six, and leaves some while it opens new ones. */
    private static final int MOST = 24;

    private static final int REQUEST_MS = 10000;
    private static final int MOST_BODY = 64 * 1024;

    /** A connection nothing went over for so long is not used again: the PC closes it after 30 s. */
    private static final long SPARE_MS = 20000;

    /** What the page may say to the PC. Everything else a browser tells is left out. */
    private static final String[] PASSED = {
        "Accept", "Content-Type", "If-None-Match", "Range", "X-Libre-Panel-Phone"
    };

    /**
     * On every answer, beside what the PC says itself (a page keeps to both): what came over a
     * network that is not encrypted cannot make the page talk to anybody else.
     */
    private static final String POLICY =
            "Content-Security-Policy: default-src 'self' blob: data: 'unsafe-inline' 'unsafe-eval'"
                    + " 'wasm-unsafe-eval'; connect-src 'self' blob: data:; frame-src 'none';"
                    + " object-src 'none'; form-action 'none'; base-uri 'none'\r\n";

    private static final String[][] KINDS = {
        {".html", "text/html; charset=utf-8"},
        {".js", "text/javascript; charset=utf-8"},
        {".css", "text/css; charset=utf-8"},
        {".json", "application/json"},
        {".png", "image/png"},
        {".ttf", "font/ttf"},
    };

    private final App app;
    private final String word;
    private final ServerSocket door;
    private final Thread answers;
    private final Set<Closeable> open = new HashSet<>();
    private boolean closed = false;

    /** see {@link #spare()} */
    private Wire spare;

    /**
     * Opens it. {@code port}: the one it had the last time, so that what the browser part keeps
     * for the page is still the page's; another where that is taken (0: any).
     */
    public Relay(App app, String word, int port) throws IOException {
        this.app = app;
        this.word = word;
        ServerSocket door = new ServerSocket();
        door.setReuseAddress(true);
        InetAddress here = InetAddress.getByAddress(new byte[] {127, 0, 0, 1});
        try {
            door.bind(new InetSocketAddress(here, port), MOST);
        } catch (IOException error) {
            door.close();
            door = new ServerSocket(0, MOST, here);
        }
        this.door = door;
        answers = start("relay", this::answer);
    }

    /** A word for the addresses that nobody can guess. */
    public static String word() {
        return Pc.random();
    }

    public int port() {
        return door.getLocalPort();
    }

    /** Where the page begins: all its other addresses go on from there. */
    public String address() {
        return "http://" + host() + "/" + word + "/";
    }

    private String host() {
        return "127.0.0.1:" + port();
    }

    /** Every connection ends, the port is free. */
    @Override
    public void close() {
        List<Closeable> left;
        synchronized (open) {
            closed = true;
            left = new ArrayList<>(open);
            open.clear();
        }
        shut(door);
        for (Closeable each : left) shut(each);
        try {
            answers.join(1000); // (it holds the port until it has noticed)
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
    }

    private static void shut(Closeable what) {
        try {
            what.close();
        } catch (IOException error) {
            // (it is over all the same)
        }
    }

    private static Thread start(String name, Runnable work) {
        Thread thread = new Thread(work, name);
        thread.setDaemon(true);
        thread.start();
        return thread;
    }

    /** Kept, to be closed with all others; false where there are too many, or it is over. */
    private boolean keep(Closeable what) {
        synchronized (open) {
            if (closed || open.size() >= 2 * MOST) return false;
            return open.add(what);
        }
    }

    private void leave(Closeable what) {
        synchronized (open) {
            open.remove(what);
        }
        shut(what);
    }

    private void answer() {
        while (true) {
            Socket page;
            try {
                page = door.accept();
            } catch (IOException error) {
                synchronized (open) {
                    if (closed) return;
                }
                try {
                    Thread.sleep(200); // (too many files open: not at once again)
                } catch (InterruptedException interrupted) {
                    return;
                }
                continue;
            }
            if (!keep(page)) {
                shut(page);
                continue;
            }
            start(
                    "relay page",
                    () -> {
                        try {
                            talk(page);
                        } catch (IOException | RuntimeException error) {
                            // (the page left, or it was none)
                        } finally {
                            leave(page);
                        }
                    });
        }
    }

    /** One request and its answer: the connection ends with it. */
    private void talk(Socket page) throws IOException {
        page.setTcpNoDelay(true);
        page.setSoTimeout(REQUEST_MS);
        InputStream in = new BufferedInputStream(page.getInputStream());
        OutputStream out = page.getOutputStream();
        Head asked = Head.read(in);
        String[] line = asked.line.split(" ", -1);
        String own = "http://" + host();
        if (line.length != 3
                || !line[2].equals("HTTP/1.1")
                || !host().equals(asked.header("Host"))
                || (asked.has("Origin") && !own.equals(asked.header("Origin")))
                || !line[1].startsWith("/")
                || line[1].indexOf('/', 1) < 0
                || !Pc.same(line[1].substring(1, line[1].indexOf('/', 1)), word)) {
            return; // (nobody of ours: not a word)
        }
        String path = line[1].substring(word.length() + 1);
        boolean posts = line[0].equals("POST");
        if ((!posts && !line[0].equals("GET")) || asked.has("Transfer-Encoding")) {
            say(out, "501 Not Implemented", "text/plain", new byte[0]);
        } else if (path.startsWith("/pc/")) {
            pass(line[0], path.substring(3), asked, body(asked, in), page, in, out);
        } else if (path.startsWith("/own/") && !posts) {
            own(path.substring(5).replaceFirst("\\?.*", ""), out);
        } else {
            say(out, "404 Not Found", "text/plain", new byte[0]);
        }
    }

    private static byte[] body(Head asked, InputStream in) throws IOException {
        long length = Math.max(0, asked.length());
        if (length > MOST_BODY) throw new IOException("too long");
        byte[] body = new byte[(int) length];
        for (int read = 0; read < body.length; ) {
            int count = in.read(body, read, body.length - read);
            if (count < 0) throw new IOException("cut off");
            read += count;
        }
        return body;
    }

    private static void say(OutputStream out, String status, String kind, byte[] body)
            throws IOException {
        String head = "HTTP/1.1 " + status + "\r\nContent-Type: " + kind;
        head += "\r\nContent-Length: " + body.length + "\r\nCache-Control: no-cache\r\n";
        head += "X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";
        out.write(Head.bytes(head + POLICY + "Connection: close\r\n\r\n"));
        out.write(body);
    }

    private void own(String name, OutputStream out) throws IOException {
        InputStream found = name.matches("[\\w-]+(/[\\w-]+)*(\\.[\\w-]+)+") ? app.own(name) : null;
        if (found == null) {
            say(out, "404 Not Found", "text/plain", new byte[0]);
            return;
        }
        try (InputStream file = found) {
            java.io.ByteArrayOutputStream all = new java.io.ByteArrayOutputStream();
            copy(file, all);
            String kind = "application/octet-stream";
            for (String[] each : KINDS) if (name.endsWith(each[0])) kind = each[1];
            say(out, "200 OK", kind, all.toByteArray());
        }
    }

    /** A connection to the PC, and since when nothing was asked over it. */
    private static final class Wire implements Closeable {
        final InetSocketAddress to;
        final Socket socket;
        final InputStream in;
        long since;

        /** the first lines of its last answer */
        Head answer;

        Wire(InetSocketAddress to) throws IOException {
            this.to = to;
            socket = Pc.connected(to);
            in = new BufferedInputStream(socket.getInputStream(), 32 * 1024);
        }

        void ask(byte[] request, int within) throws IOException {
            socket.setSoTimeout(within);
            socket.getOutputStream().write(request);
            answer = Head.read(in);
            answer.status();
        }

        @Override
        public void close() throws IOException {
            socket.close();
        }
    }

    /**
     * The connection the page's last word went over, for the next one; null where there is none.
     * Beside a video the page says of nearly every picture that it was shown, and by that the PC
     * knows when the next may go: a connection of its own for each word would take the way there
     * and back once more, and the wireless network from the pictures.
     */
    private Wire spare() {
        synchronized (open) {
            Wire found = spare;
            spare = null;
            return found;
        }
    }

    private void spare(Wire wire) {
        wire.since = System.nanoTime();
        Wire other;
        synchronized (open) {
            other = spare;
            spare = wire;
        }
        if (other != null) leave(other);
    }

    /** Asks the PC over the spare connection; null where there is none that is still good. */
    private Wire again(InetSocketAddress to, byte[] request) throws IOException {
        Wire wire = spare();
        if (wire == null) return null;
        long idle = (System.nanoTime() - wire.since) / 1000000;
        try {
            if (wire.to.equals(to) && idle < SPARE_MS) {
                // (words are answered at once: a network that is gone is not waited for longer
                // than it is for a new connection)
                wire.ask(request, Pc.CONNECT_MS);
                return wire;
            }
        } catch (SocketTimeoutException error) {
            leave(wire);
            throw error; // (nobody is there: a new connection would only wait again)
        } catch (IOException error) {
            // (the PC closed it meanwhile)
        }
        leave(wire);
        return null;
    }

    /** A request to the PC, and its answer as it comes, however long that goes on. */
    private void pass(
            String method, String path, Head asked, byte[] body, Socket page, InputStream in,
            OutputStream out)
            throws IOException {
        boolean word = method.equals("POST");
        Wire pc = null;
        try {
            InetSocketAddress to = app.pc();
            if (to == null) throw new IOException("no PC");
            StringBuilder head = new StringBuilder(method + " " + path + " HTTP/1.1\r\nHost: ");
            head.append(Address.said(to)).append("\r\n");
            if (!word) head.append("Connection: close\r\n");
            for (String name : PASSED) {
                if (asked.header(name) == null) continue;
                head.append(name).append(": ").append(asked.header(name)).append("\r\n");
            }
            if (word) head.append("Content-Length: ").append(body.length).append("\r\n");
            byte[] request = joined(Head.bytes(head + "\r\n"), body);
            if (word) pc = again(to, request);
            if (pc == null) {
                pc = new Wire(to);
                if (!keep(pc)) throw new IOException("too many");
                pc.ask(request, Pc.ANSWER_MS);
            }
        } catch (IOException error) {
            if (pc != null) leave(pc);
            app.missed();
            say(out, "502 Bad Gateway", "application/json", Head.bytes("{\"reason\": \"away\"}"));
            return;
        }
        app.answered();
        Head said = pc.answer;
        byte[] head =
                Head.bytes(
                        said.line + "\r\n" + said.without("Connection", "Keep-Alive")
                                + POLICY + "Connection: close\r\n\r\n");
        Wire both = pc;
        try {
            if (word && said.length() >= 0 && said.length() <= MOST_BODY) {
                byte[] whole = body(said, pc.in);
                if (!"close".equalsIgnoreCase(said.header("Connection"))) {
                    pc = null;
                    spare(both);
                }
                out.write(joined(head, whole));
                return;
            }
            out.write(head);
            // The page may leave an answer that does not end: the PC hears so at once, and not
            // only with the next thing it has to say.
            page.setSoTimeout(0);
            pc.socket.setSoTimeout(0);
            start(
                    "relay leaves",
                    () -> {
                        try {
                            in.read();
                        } catch (IOException error) {
                            // (gone as well)
                        }
                        leave(both);
                    });
            copy(pc.in, out);
        } finally {
            if (pc != null) leave(pc);
        }
    }

    private static byte[] joined(byte[] one, byte[] other) {
        byte[] both = java.util.Arrays.copyOf(one, one.length + other.length);
        System.arraycopy(other, 0, both, one.length, other.length);
        return both;
    }

    /** Whatever is there is passed on at once: nothing is held back until there is more. */
    private static void copy(InputStream from, OutputStream to) throws IOException {
        byte[] some = new byte[32 * 1024];
        for (int count; (count = from.read(some)) >= 0; ) to.write(some, 0, count);
    }
}
