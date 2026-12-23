package librepanel.core;

import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.security.SecureRandom;
import java.util.Map;

/**
 * What the app itself asks Libre Panel on the PC (rust/app/src/phones.rs): to be let in with a
 * code, and whether it is the PC that let this phone in. Everything else is asked by the page,
 * through {@link Relay}.
 */
public final class Pc {
    /** How long a connection may take to come about, and an answer. */
    static final int CONNECT_MS = 4000;

    static final int ANSWER_MS = 15000;

    /** How long after a question that got lost it is asked once more. */
    private static final int AGAIN_MS = 700;

    private static final int MOST = 64 * 1024;
    private static final SecureRandom CHANCE = new SecureRandom();

    private Pc() {}

    /** This phone as the PC knows it. */
    public static final class Known {
        public final String id;

        /** what it shows to be let in, as the page sends it */
        public final String token;

        public Known(String id, String token) {
            this.id = id;
            this.token = token;
        }
    }

    /** The PC does not let this phone in: its words for the person, in the PC's language. */
    public static final class Refused extends Exception {
        private static final long serialVersionUID = 1;

        Refused(String why) {
            super(why);
        }
    }

    /**
     * Lets this phone in with the code the PC shows. {@code name}: what Settings on the PC calls
     * it until somebody gives it another name.
     *
     * <p>One question may get lost: a phone's wireless network wakes up with the first thing it
     * has to carry. So where it failed soon it is asked once more, before the person is told that
     * nobody answers.
     */
    public static Known pair(InetSocketAddress pc, String code, String name)
            throws IOException, Refused {
        String told = "{\"code\": " + Flat.quoted(code) + ", \"name\": " + Flat.quoted(name) + "}";
        long began = System.nanoTime();
        Answer answer;
        try {
            answer = ask(pc, "POST", "/pair", told, ANSWER_MS);
        } catch (IOException error) {
            if ((System.nanoTime() - began) / 1000000 > CONNECT_MS + 500) throw error;
            try {
                Thread.sleep(AGAIN_MS);
            } catch (InterruptedException ended) {
                Thread.currentThread().interrupt();
                throw error;
            }
            answer = ask(pc, "POST", "/pair", told, ANSWER_MS);
        }
        try {
            Map<String, String> said = Flat.read(answer.body);
            String id = said.get("id");
            String token = said.get("token");
            if (answer.status == 200 && id != null && token != null) {
                // (as the page takes it from its address: phone.js, readToken)
                if (token.matches("[\\w-]{20,200}")) return new Known(id, token);
            } else if (answer.status != 200 && said.get("error") != null) {
                throw new Refused(said.get("error"));
            }
        } catch (IllegalArgumentException error) {
            // (something else answers there)
        }
        throw new IOException("no Libre Panel");
    }

    /** Who answers at an address. */
    public enum Here {
        /** the PC that let this phone in */
        YES,
        /** a Libre Panel that does not know this phone: removed there, or another PC's */
        REMOVED,
        /** something else */
        NO
    }

    /**
     * Whether the PC that let this phone in answers there. It proves it without this phone
     * telling anything that would let another in: the PC keeps the token's SHA-256, and says what
     * comes out of it with a number drawn for this one question.
     */
    public static Here here(InetSocketAddress address, Known phone) throws IOException {
        String ask = random();
        String path = "/here?phone=" + phone.id + "&ask=" + ask;
        Answer answer = ask(address, "GET", path, null, CONNECT_MS);
        try {
            Map<String, String> said = Flat.read(answer.body);
            if (answer.status == 403 && "token".equals(said.get("reason"))) return Here.REMOVED;
            String here = said.get("here");
            String right = sha256(sha256(phone.token) + ":" + ask);
            return answer.status == 200 && here != null && same(here, right) ? Here.YES : Here.NO;
        } catch (IllegalArgumentException error) {
            return Here.NO;
        }
    }

    private static final class Answer {
        int status;
        String body;
    }

    /** One question and its answer, whole. */
    private static Answer ask(
            InetSocketAddress to, String method, String path, String told, int answerMs)
            throws IOException {
        try (Socket socket = connected(to)) {
            byte[] body = told == null ? new byte[0] : told.getBytes(StandardCharsets.UTF_8);
            String head = method + " " + path + " HTTP/1.1\r\nHost: " + Address.said(to) + "\r\n";
            if (told != null) head += "Content-Type: application/json\r\n";
            head += "Content-Length: " + body.length + "\r\nConnection: close\r\n\r\n";
            ByteArrayOutputStream all = new ByteArrayOutputStream();
            all.write(Head.bytes(head));
            all.write(body);
            socket.setSoTimeout(answerMs);
            socket.getOutputStream().write(all.toByteArray());
            InputStream in = new BufferedInputStream(socket.getInputStream());
            Head said = Head.read(in);
            Answer answer = new Answer();
            answer.status = said.status();
            long length = said.length();
            if (length > MOST) throw new IOException("an answer too long");
            ByteArrayOutputStream read = new ByteArrayOutputStream();
            byte[] some = new byte[4096];
            while (length < 0 || read.size() < length) {
                int most = length < 0 ? some.length : (int) Math.min(some.length, length - read.size());
                int count = in.read(some, 0, most);
                if (count < 0) break;
                read.write(some, 0, count);
                if (read.size() > MOST) throw new IOException("an answer too long");
            }
            answer.body = read.toString("UTF-8");
            return answer;
        }
    }

    /**
     * A connection to an address of a home network, and to no other: whoever asks. No proxy is
     * asked, whatever the phone's settings say.
     */
    static Socket connected(InetSocketAddress to) throws IOException {
        return connected(to, CONNECT_MS);
    }

    static Socket connected(InetSocketAddress to, int within) throws IOException {
        if (to.isUnresolved() || !Address.atHome(to.getAddress())) {
            throw new IOException("no address of a home network");
        }
        Socket socket = new Socket(java.net.Proxy.NO_PROXY);
        try {
            socket.setTcpNoDelay(true);
            socket.connect(to, within);
            return socket;
        } catch (IOException | RuntimeException error) {
            socket.close();
            throw error;
        }
    }

    /** 128 bits nobody can guess, as 32 letters and digits. */
    static String random() {
        byte[] drawn = new byte[16];
        CHANCE.nextBytes(drawn);
        return hex(drawn);
    }

    static String sha256(String text) {
        try {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            return hex(digest.digest(text.getBytes(StandardCharsets.UTF_8)));
        } catch (NoSuchAlgorithmException error) {
            throw new IllegalStateException(error); // (every Android and every Java has it)
        }
    }

    /** Whether two texts are the same, in a time that tells nothing about where they differ. */
    static boolean same(String one, String other) {
        return MessageDigest.isEqual(
                one.getBytes(StandardCharsets.UTF_8), other.getBytes(StandardCharsets.UTF_8));
    }

    private static String hex(byte[] bytes) {
        StringBuilder out = new StringBuilder();
        for (byte each : bytes) out.append(String.format("%02x", each));
        return out.toString();
    }
}
