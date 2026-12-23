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
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Something that answers on a port of this computer as a test wants it to. */
final class FakePc implements Closeable {
    interface Answers {
        void to(Asked asked, OutputStream out) throws Exception;
    }

    static final class Asked {
        final Head head;
        final String body;
        /** the connection, to see it end */
        final InputStream in;

        Asked(Head head, String body, InputStream in) {
            this.head = head;
            this.body = body;
            this.in = in;
        }

        String path() {
            return head.line.split(" ")[1];
        }
    }

    final List<Asked> asked = Collections.synchronizedList(new ArrayList<>());
    /** every connection there was */
    final List<Socket> came = Collections.synchronizedList(new ArrayList<>());
    private final List<Thread> talks = Collections.synchronizedList(new ArrayList<>());
    /** whether a connection is good for more than one request, where the other side wants that */
    volatile boolean stays = false;
    private final ServerSocket door;

    FakePc(String address, Answers answers) throws IOException {
        door = new ServerSocket(0, 50, InetAddress.getByName(address));
        Thread thread = new Thread(() -> serve(answers), "fake");
        thread.setDaemon(true);
        thread.start();
    }

    FakePc(Answers answers) throws IOException {
        this("127.0.0.1", answers);
    }

    private void serve(Answers answers) {
        while (true) {
            Socket come;
            try {
                come = door.accept();
            } catch (IOException error) {
                return;
            }
            came.add(come);
            Thread thread = new Thread(() -> talk(come, answers), "fake");
            thread.setDaemon(true);
            talks.add(thread);
            thread.start();
        }
    }

    /** Closes a connection, and is done when nobody reads from it any more. */
    void hangsUp(int number) throws Exception {
        came.get(number).close();
        talks.get(number).join(5000);
    }

    private void talk(Socket come, Answers answers) {
        try (Socket socket = come) {
            InputStream in = new BufferedInputStream(socket.getInputStream());
            Asked one;
            do {
                Head head = Head.read(in);
                StringBuilder body = new StringBuilder();
                for (long left = Math.max(0, head.length()); left > 0; left--) {
                    body.append((char) in.read());
                }
                one = new Asked(head, body.toString(), in);
                asked.add(one);
                answers.to(one, socket.getOutputStream());
            } while (stays && !"close".equals(one.head.header("Connection")));
        } catch (Exception error) {
            // (the other side left)
        }
    }

    InetSocketAddress address() {
        return (InetSocketAddress) door.getLocalSocketAddress();
    }

    /** An answer after which the connection stays, as Libre Panel's. */
    static void kept(OutputStream out, String body) throws IOException {
        String head = "HTTP/1.1 200 OK\r\nContent-Length: " + body.length();
        out.write(Head.bytes(head + "\r\nConnection: keep-alive\r\n\r\n" + body));
    }

    static void json(OutputStream out, int status, String body) throws IOException {
        String head = "HTTP/1.1 " + status + " X\r\nContent-Type: application/json\r\n";
        head += "Content-Length: " + body.length() + "\r\nConnection: close\r\n\r\n";
        out.write((head + body).getBytes(StandardCharsets.ISO_8859_1));
    }

    @Override
    public void close() throws IOException {
        door.close();
    }
}
