package librepanel.core;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;
import org.junit.Test;

public class PcTest {
    private static final Pc.Known PHONE = new Pc.Known("0123456789abcdef", "token-of-this-phone-1");

    /** What the PC answers a phone it let in (phones.rs, Shared::proof). */
    private static FakePc.Answers knows(Pc.Known phone) {
        return (asked, out) -> {
            String[] query = asked.path().split("[?&=]");
            String proof = Pc.sha256(Pc.sha256(phone.token) + ":" + query[4]);
            boolean known = query[2].equals(phone.id);
            if (known) FakePc.json(out, 200, "{\"here\": \"" + proof + "\"}");
            else FakePc.json(out, 403, "{\"error\": \"no\", \"reason\": \"token\"}");
        };
    }

    @Test
    public void aCodeLetsThisPhoneIn() throws Exception {
        String told = "{\"id\": \"a1\", \"token\": \"abcdefghij_-0123456789\", \"name\": \"SM\"}";
        try (FakePc pc = new FakePc((asked, out) -> FakePc.json(out, 200, told))) {
            Pc.Known phone = Pc.pair(pc.address(), "ABCD-EFGH", "Tablet \"old\" ü");
            assertEquals("a1", phone.id);
            assertEquals("abcdefghij_-0123456789", phone.token);
            FakePc.Asked asked = pc.asked.get(0);
            assertEquals("POST /pair HTTP/1.1", asked.head.line);
            assertEquals("127.0.0.1:" + pc.address().getPort(), asked.head.header("Host"));
            assertEquals("application/json", asked.head.header("Content-Type"));
            assertNull(asked.head.header("Origin"));
            assertEquals(
                    "{\"code\": \"ABCD-EFGH\", \"name\": \"Tablet \\\"old\\\" \\u00fc\"}",
                    asked.body);
        }
    }

    /** A wireless network that wakes up loses the first question: the person hears nothing of it. */
    @Test
    public void aQuestionThatGotLostIsAskedOnceMore() throws Exception {
        String told = "{\"id\": \"a1\", \"token\": \"abcdefghij_-0123456789\", \"name\": \"SM\"}";
        AtomicInteger lost = new AtomicInteger(1);
        FakePc.Answers answers =
                (asked, out) -> {
                    if (lost.getAndDecrement() > 0) throw new IOException("lost");
                    FakePc.json(out, 200, told);
                };
        try (FakePc pc = new FakePc(answers)) {
            assertEquals("a1", Pc.pair(pc.address(), "ABCD-EFGH", "Y").id);
            assertEquals(2, pc.asked.size());
            assertEquals(pc.asked.get(0).body, pc.asked.get(1).body);
            lost.set(9); // (and no more often than that)
            assertThrows(IOException.class, () -> Pc.pair(pc.address(), "ABCD-EFGH", "Y"));
            assertEquals(4, pc.asked.size());
        }
    }

    @Test
    public void whyNotIsSaidInThePcsWords() throws Exception {
        String told = "{\"error\": \"Das ist nicht der Code. \\u201eX\\u201c\", \"reason\": \"code\"}";
        try (FakePc pc = new FakePc((asked, out) -> FakePc.json(out, 403, told))) {
            Pc.Refused refused =
                    assertThrows(Pc.Refused.class, () -> Pc.pair(pc.address(), "X", "Y"));
            assertEquals("Das ist nicht der Code. „X“", refused.getMessage());
        }
    }

    @Test
    public void whateverElseAnswersIsNoLibrePanel() throws Exception {
        String[] answers = {
            "<html>a router</html>", "{}", "{\"id\": \"a\"}", "[1, 2]", "",
            "{\"id\": \"a\", \"token\": \"with a space in its midst\"}", "{\"id\": 7, \"token\": \"x\"}",
        };
        for (String each : answers) {
            try (FakePc pc = new FakePc((asked, out) -> FakePc.json(out, 200, each))) {
                assertThrows(each, IOException.class, () -> Pc.pair(pc.address(), "X", "Y"));
                assertEquals(each, Pc.Here.NO, Pc.here(pc.address(), PHONE));
            }
        }
        try (FakePc pc = new FakePc((asked, out) -> out.write("SSH-2.0-x\r\n\r\n".getBytes()))) {
            assertThrows(IOException.class, () -> Pc.pair(pc.address(), "X", "Y"));
        }
    }

    @Test
    public void thePcProvesItselfAndNobodyElseCan() throws Exception {
        try (FakePc right = new FakePc(knows(PHONE));
                FakePc another = new FakePc(knows(new Pc.Known("ffffffffffffffff", "x")));
                FakePc liar = new FakePc(knows(new Pc.Known(PHONE.id, "guessed")))) {
            assertEquals(Pc.Here.YES, Pc.here(right.address(), PHONE));
            assertEquals(Pc.Here.YES, Pc.here(right.address(), PHONE));
            assertEquals(Pc.Here.REMOVED, Pc.here(another.address(), PHONE));
            assertEquals(Pc.Here.NO, Pc.here(liar.address(), PHONE));
            // (a number of its own each time: an answer heard once is worth nothing later)
            assertTrue(!right.asked.get(0).path().equals(right.asked.get(1).path()));
            for (FakePc each : new FakePc[] {right, another, liar}) {
                for (FakePc.Asked asked : each.asked) {
                    String all = asked.head.line + asked.head.without() + asked.body;
                    assertTrue(all, !all.contains(PHONE.token) && !all.contains(Pc.sha256(PHONE.token)));
                }
            }
        }
    }

    @Test
    public void noAddressOutsideIsEverConnectedTo() throws Exception {
        for (String each : new String[] {"8.8.8.8", "2606:4700::1111", "0.0.0.0"}) {
            InetSocketAddress to = new InetSocketAddress(InetAddress.getByName(each), 80);
            long began = System.nanoTime();
            IOException error = assertThrows(IOException.class, () -> Pc.connected(to));
            assertEquals("no address of a home network", error.getMessage());
            assertTrue(System.nanoTime() - began < 1e9);
        }
        InetSocketAddress name = InetSocketAddress.createUnresolved("localhost", 80);
        assertThrows(IOException.class, () -> Pc.connected(name));
    }

    /** (Every address of 127/8 is this computer: a home network of its own.) */
    @Test
    public void thePcIsFoundUnderItsNewAddress() throws Exception {
        try (FakePc other = new FakePc("127.0.0.3", knows(new Pc.Known("ffffffffffffffff", "x")))) {
            int port = other.address().getPort();
            List<InetAddress> among = new ArrayList<>();
            for (int i = 2; i < 255; i++) among.add(InetAddress.getByName("127.0.0." + i));
            assertNull(Finder.find(PHONE, port, among));
            assertEquals(1, other.asked.size());
            Pc.Known known = new Pc.Known("ffffffffffffffff", "x");
            assertEquals(other.address(), Finder.find(known, port, among));
            assertNull(Finder.find(known, port, new ArrayList<>()));
        }
    }

    @Test
    public void shortAnswersAreRead() {
        Map<String, String> read = Flat.read(" { \"a\" : \"1\\n\\\"\\\\\\/\" , \"\\u00e4\":\"\" } ");
        assertEquals("{a=1\n\"\\/, ä=}", read.toString());
        assertEquals("{}", Flat.read("{}").toString());
        for (String each : new String[] {"", "{", "{\"a\"", "{\"a\": 1}", "{\"a\": \"b\\", "[]"}) {
            assertThrows(each, IllegalArgumentException.class, () -> Flat.read(each));
        }
    }
}
