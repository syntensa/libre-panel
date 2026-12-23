package librepanel.core;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.BufferedInputStream;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.SynchronousQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;

public class RelayTest {
    private static final String WORD = "0123456789abcdef0123456789abcdef";

    private volatile InetSocketAddress to;
    private final AtomicInteger answered = new AtomicInteger();
    private final AtomicInteger missed = new AtomicInteger();
    private final List<String> names = Collections.synchronizedList(new ArrayList<>());
    private Relay relay;

    private final Relay.App app =
            new Relay.App() {
                @Override
                public InetSocketAddress pc() {
                    return to;
                }

                @Override
                public void answered() {
                    answered.incrementAndGet();
                }

                @Override
                public void missed() {
                    missed.incrementAndGet();
                }

                @Override
                public InputStream own(String name) {
                    names.add(name);
                    if (!name.equals("demo/index.html")) return null;
                    return new ByteArrayInputStream("<p>own</p>".getBytes(StandardCharsets.UTF_8));
                }
            };

    @Before
    public void open() throws IOException {
        relay = new Relay(app, WORD, 0);
    }

    @After
    public void close() {
        relay.close();
    }

    private Socket asks(String line, String... headers) throws IOException {
        Socket socket = new Socket("127.0.0.1", relay.port());
        socket.setSoTimeout(5000);
        StringBuilder text = new StringBuilder(line + "\r\n");
        boolean host = false;
        for (String each : headers) {
            host |= each.startsWith("Host:");
            text.append(each).append("\r\n");
        }
        if (!host) text.append("Host: 127.0.0.1:" + relay.port() + "\r\n");
        socket.getOutputStream().write(Head.bytes(text + "\r\n"));
        return socket;
    }

    /** All that comes back, a letter a byte. */
    private String ask(String line, String... headers) throws IOException {
        try (Socket socket = asks(line, headers)) {
            return all(socket.getInputStream());
        }
    }

    private static String all(InputStream in) throws IOException {
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        for (int c; (c = in.read()) >= 0; ) all.write(c);
        return all.toString("ISO-8859-1");
    }

    private String pc(String path) {
        return "GET /" + WORD + "/pc" + path + " HTTP/1.1";
    }

    private static String line(InputStream in) throws IOException {
        StringBuilder line = new StringBuilder();
        for (int c; (c = in.read()) != '\n'; ) {
            if (c < 0) return null;
            line.append((char) c);
        }
        return line.toString();
    }

    @Test
    public void whoDoesNotKnowTheWordGetsNothing() throws Exception {
        try (FakePc pc = new FakePc((asked, out) -> FakePc.json(out, 200, "{}"))) {
            to = pc.address();
            String port = ":" + relay.port();
            assertEquals("", ask("GET / HTTP/1.1"));
            assertEquals("", ask("GET /pc/live HTTP/1.1"));
            assertEquals("", ask("GET /" + WORD + " HTTP/1.1"));
            assertEquals("", ask("GET /" + WORD.replace('0', '1') + "/pc/ HTTP/1.1"));
            assertEquals("", ask("GET /" + WORD + "0/pc/ HTTP/1.1"));
            assertEquals("", ask("nonsense"));
            // the word, but not from the page: a name that leads here, a page from elsewhere
            assertEquals("", ask(pc("/live"), "Host: evil.example" + port));
            assertEquals("", ask(pc("/live"), "Host: localhost" + port));
            assertEquals("", ask(pc("/live"), "Origin: http://evil.example"));
            assertEquals("", ask(pc("/live"), "Origin: null"));
            assertEquals(0, pc.asked.size());
            assertTrue(ask(pc("/live"), "Origin: http://127.0.0.1" + port).contains("\r\n\r\n{}"));
            assertEquals(1, pc.asked.size());
        }
    }

    @Test
    public void aRequestGoesToThePcAsItsOwnPagesWould() throws Exception {
        try (FakePc pc = new FakePc((asked, out) -> FakePc.json(out, 200, "{\"a\": 1}"))) {
            to = pc.address();
            String own = "http://127.0.0.1:" + relay.port();
            try (Socket page =
                    asks(
                            "POST /" + WORD + "/pc/told?x=1 HTTP/1.1",
                            "Origin: " + own,
                            "Content-Type: application/json",
                            "X-Libre-Panel-Phone: token",
                            "User-Agent: Mozilla/5.0 (Linux; Android 16; SM-X)",
                            "Cookie: a=b",
                            "Referer: " + relay.address() + "pc/",
                            "Sec-Fetch-Mode: cors",
                            "Content-Length: 3")) {
                page.getOutputStream().write(Head.bytes("{ü}"));
                String back = all(page.getInputStream());
                assertTrue(back, back.startsWith("HTTP/1.1 200 X\r\n"));
                assertTrue(back, back.endsWith("\r\n\r\n{\"a\": 1}"));
                assertTrue(back, back.contains("\r\nContent-Security-Policy: default-src 'self'"));
            }
            FakePc.Asked asked = pc.asked.get(0);
            assertEquals("POST /told?x=1 HTTP/1.1", asked.head.line);
            assertEquals(
                    "Host: " + Address.said(to)
                            + "\r\nContent-Type: application/json\r\n"
                            + "X-Libre-Panel-Phone: token\r\nContent-Length: 3\r\n",
                    asked.head.without());
            assertEquals("{ü}", asked.body);
        }
    }

    private String word(String body) throws IOException {
        try (Socket page =
                asks("POST /" + WORD + "/pc/video HTTP/1.1", "Content-Length: " + body.length())) {
            page.getOutputStream().write(Head.bytes(body));
            return all(page.getInputStream());
        }
    }

    /**
     * What the page says of each picture of a video goes over one connection: another for every
     * word would take the way to the PC and back once more. One the PC closed, or that leads to
     * where the PC was before, loses no word.
     */
    @Test
    public void wordsGoOverTheConnectionOfTheLastOne() throws Exception {
        FakePc.Answers answers = (asked, out) -> FakePc.kept(out, "{" + asked.body + "}");
        try (FakePc pc = new FakePc(answers);
                FakePc moved = new FakePc(answers)) {
            pc.stays = true;
            to = pc.address();
            for (int i = 0; i < 20; i++) {
                String back = word("\"seen\": " + i);
                assertTrue(back, back.endsWith("\r\n\r\n{\"seen\": " + i + "}"));
                assertTrue(back, back.contains("\r\nConnection: close\r\n"));
                assertFalse(back, back.contains("keep-alive"));
            }
            assertEquals(1, pc.came.size());
            // (everything else has its own: an answer may go on for long)
            assertTrue(ask(pc("/file/x")).endsWith("{}"));
            assertEquals(2, pc.came.size());
            pc.came.get(0).close();
            assertTrue(word("a").endsWith("{a}"));
            assertEquals(3, pc.came.size());
            assertEquals(22, pc.asked.size()); // (and none is said twice)
            to = moved.address();
            assertTrue(word("b").endsWith("{b}"));
            assertEquals("b", moved.asked.get(0).body);
            assertEquals(0, missed.get());
        }
    }

    /** The network goes while the connection stays: the page hears so, and its next word gets by. */
    @Test
    public void aWordNobodyAnswersIsGivenUp() throws Exception {
        FakePc.Answers answers =
                (asked, out) -> {
                    if (!asked.body.equals("lost")) FakePc.kept(out, "{}");
                };
        try (FakePc pc = new FakePc(answers)) {
            pc.stays = true;
            to = pc.address();
            assertTrue(word("a").endsWith("{}"));
            long began = System.nanoTime();
            assertTrue(word("lost").startsWith("HTTP/1.1 502 "));
            assertTrue((System.nanoTime() - began) / 1e9 < 4.8);
            assertEquals(1, missed.get());
            assertTrue(word("b").endsWith("{}"));
            assertEquals(2, pc.came.size());
        }
    }

    @Test
    public void anAnswerPassesByteByByte() throws Exception {
        StringBuilder body = new StringBuilder();
        for (int i = 0; i < 300000; i++) body.append((char) (i * 31 % 256));
        String head = "HTTP/1.1 206 Partial\r\nContent-Encoding: gzip\r\nETag: \"x\"\r\n";
        String length = "Content-Length: " + body.length() + "\r\n";
        FakePc.Answers answers =
                (asked, out) ->
                        out.write(
                                Head.bytes(head + length + "Connection: keep-alive\r\n\r\n" + body));
        try (FakePc pc = new FakePc(answers)) {
            to = pc.address();
            String back = ask(pc("/phone/panel.wasm.gz"));
            assertTrue(back.startsWith(head + length + "Content-Security-Policy: "));
            assertEquals(body.toString(), back.substring(back.indexOf("\r\n\r\n") + 4));
            assertFalse(back.contains("keep-alive"));
            assertEquals(1, back.split("Connection:", -1).length - 1);
            assertEquals(1, answered.get());
        }
    }

    /** The PC writes each line only once the page has read the one before: none is held back. */
    @Test
    public void eachLineOfAnAnswerWithoutAnEndComesAtOnce() throws Exception {
        SynchronousQueue<String> lines = new SynchronousQueue<>();
        FakePc.Answers answers =
                (asked, out) -> {
                    out.write(Head.bytes("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"));
                    while (true) out.write(Head.bytes(lines.take() + "\n"));
                };
        try (FakePc pc = new FakePc(answers)) {
            to = pc.address();
            try (Socket page = asks(pc("/live"))) {
                InputStream in = new BufferedInputStream(page.getInputStream());
                Head.read(in);
                long longest = 0;
                for (int i = 0; i < 200; i++) {
                    long began = System.nanoTime();
                    lines.put("{\"t\": " + i + "}");
                    assertEquals("{\"t\": " + i + "}", line(in));
                    longest = Math.max(longest, System.nanoTime() - began);
                }
                assertTrue(longest / 1e6 + " ms", longest < 1e9);
            }
        }
    }

    /** Two answers that do not end, and the page still gets its files. */
    @Test
    public void aStreamKeepsNobodyWaiting() throws Exception {
        CountDownLatch end = new CountDownLatch(1);
        FakePc.Answers answers =
                (asked, out) -> {
                    if (asked.path().startsWith("/file/")) {
                        FakePc.json(out, 200, "{}");
                        return;
                    }
                    out.write(Head.bytes("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"));
                    end.await();
                };
        try (FakePc pc = new FakePc(answers)) {
            to = pc.address();
            try (Socket live = asks(pc("/live"));
                    Socket video = asks(pc("/video"))) {
                assertEquals("HTTP/1.1 200 OK", Head.read(live.getInputStream()).line);
                assertEquals("HTTP/1.1 200 OK", Head.read(video.getInputStream()).line);
                for (int i = 0; i < 50; i++) assertTrue(ask(pc("/file/" + i)).endsWith("{}"));
            } finally {
                end.countDown();
            }
        }
    }

    @Test
    public void aPageThatLeavesIsMissedAtOnce() throws Exception {
        CountDownLatch left = new CountDownLatch(1);
        FakePc.Answers answers =
                (asked, out) -> {
                    out.write(Head.bytes("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"));
                    if (asked.in.read() < 0) left.countDown(); // (nothing is said meanwhile)
                };
        try (FakePc pc = new FakePc(answers)) {
            to = pc.address();
            try (Socket page = asks(pc("/live"))) {
                Head.read(page.getInputStream());
                assertFalse(left.await(100, TimeUnit.MILLISECONDS));
            }
            assertTrue(left.await(2, TimeUnit.SECONDS));
        }
    }

    @Test
    public void aPcThatIsGoneIsSaidAndCounted() throws Exception {
        FakePc pc = new FakePc((asked, out) -> {});
        to = pc.address();
        assertTrue(ask(pc("/live")).startsWith("HTTP/1.1 502 ")); // (it hangs up)
        pc.close();
        assertTrue(ask(pc("/live")).startsWith("HTTP/1.1 502 "));
        to = null;
        String back = ask(pc("/live"));
        assertTrue(back, back.endsWith("\r\n\r\n{\"reason\": \"away\"}"));
        assertEquals(3, missed.get());
        assertEquals(0, answered.get());
    }

    @Test
    public void theAppsOwnFilesAreTheFewThereAre() throws Exception {
        String back = ask("GET /" + WORD + "/own/demo/index.html?language=de HTTP/1.1");
        assertTrue(back, back.startsWith("HTTP/1.1 200 OK\r\nContent-Type: text/html"));
        assertTrue(back, back.endsWith("\r\n\r\n<p>own</p>"));
        assertEquals("[demo/index.html]", names.toString());
        String[] none = {
            "/own/demo/other.html", "/own/../demo/index.html", "/own/demo/%2e%2e/index.html",
            "/own//demo/index.html", "/own/", "/own/demo", "/other", "/",
        };
        for (String each : none) {
            assertTrue(each, ask("GET /" + WORD + each + " HTTP/1.1").startsWith("HTTP/1.1 404 "));
        }
        // (what is no plain name never reaches the device's files)
        assertEquals("[demo/index.html, demo/other.html]", names.toString());
        assertEquals(0, missed.get());
    }

    @Test
    public void onlyWhatThePageSendsIsTaken() throws Exception {
        assertTrue(ask("PUT /" + WORD + "/pc/pair HTTP/1.1").startsWith("HTTP/1.1 501 "));
        String post = "POST /" + WORD + "/pc/told HTTP/1.1";
        assertTrue(ask(post, "Transfer-Encoding: chunked").startsWith("HTTP/1.1 501 "));
        assertEquals("", ask(post, "Content-Length: 9999999"));
        assertEquals("", ask(post, "Content-Length: -1"));
        StringBuilder long_ = new StringBuilder("X: ");
        for (int i = 0; i < 2000; i++) long_.append("0123456789");
        try {
            assertEquals("", ask(pc("/"), long_.toString()));
        } catch (IOException error) {
            // (hung up on while it still sent)
        }
    }

    @Test
    public void closedItLeavesNothingOpenAndComesBackAtItsPort() throws Exception {
        CountDownLatch left = new CountDownLatch(1);
        FakePc.Answers answers =
                (asked, out) -> {
                    out.write(Head.bytes("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"));
                    if (asked.in.read() < 0) left.countDown();
                };
        try (FakePc pc = new FakePc(answers)) {
            to = pc.address();
            int port = relay.port();
            try (Socket page = asks(pc("/live"))) {
                Head.read(page.getInputStream());
                relay.close();
                assertTrue(left.await(2, TimeUnit.SECONDS));
                assertEquals(-1, page.getInputStream().read());
            }
            for (int i = 0; i < 30; i++) { // (free at once, each time)
                relay = new Relay(app, WORD, port);
                assertEquals(port, relay.port());
                assertEquals("", ask("nonsense")); // (it waits for the next one by now)
                if (i < 29) relay.close();
            }
            try (Relay second = new Relay(app, WORD, port)) { // (taken: another)
                assertNotEquals(port, second.port());
            }
        }
    }

    @Test
    public void aHeadIsReadToItsEndAndNoFurther() throws Exception {
        InputStream in =
                new ByteArrayInputStream(
                        Head.bytes("GET / HTTP/1.1\r\nA: 1\r\n\r\r\n\r\nb\r\n\r\nrest"));
        try {
            Head.read(in);
        } catch (IOException error) {
            assertEquals("a header without a name", error.getMessage());
        }
        assertEquals("b\r\n\r\nrest", all(in));
        Head head = Head.read(new ByteArrayInputStream(Head.bytes("X\r\nA: 1\r\na: 2\r\nB:3\r\n\r\n")));
        assertNull(head.header("a")); // (said twice: which of them?)
        assertTrue(head.has("A"));
        assertEquals("3", head.header("b"));
    }
}
