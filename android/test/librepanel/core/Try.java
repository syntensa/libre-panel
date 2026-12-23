package librepanel.core;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * The app's plain classes from the outside, for tests/test_android_app.py: what the app does, line
 * by line, without Android round it.
 *
 * <pre>
 * pair ADDRESS CODE NAME   ->  phone ID TOKEN | refused WHY | away
 * here ADDRESS ID TOKEN    ->  YES | REMOVED | NO | away
 * relay ADDRESS FOLDER     ->  its address; own files come from FOLDER
 * pc ADDRESS               ->  ok (the relay's PC is there from now on)
 * counts                   ->  ANSWERED MISSED
 * </pre>
 */
public final class Try {
    private static volatile InetSocketAddress pc;
    private static final AtomicInteger ANSWERED = new AtomicInteger();
    private static final AtomicInteger MISSED = new AtomicInteger();

    private Try() {}

    public static void main(String[] args) throws Exception {
        BufferedReader in =
                new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = in.readLine()) != null; ) {
            String said;
            try {
                said = answer(line.split(" ", 4));
            } catch (Pc.Refused error) {
                said = "refused " + error.getMessage();
            } catch (IOException error) {
                said = "away";
            } catch (Address.Wrong error) {
                said = "wrong";
            }
            System.out.write((said + "\n").getBytes(StandardCharsets.UTF_8));
            System.out.flush();
        }
    }

    private static String answer(String[] asked) throws Exception {
        switch (asked[0]) {
            case "pair":
                Pc.Known phone = Pc.pair(at(asked[1]), asked[2], asked[3]);
                return "phone " + phone.id + " " + phone.token;
            case "here":
                return Pc.here(at(asked[1]), new Pc.Known(asked[2], asked[3])).toString();
            case "relay":
                pc = at(asked[1]);
                return new Relay(new Side(Paths.get(asked[2])), Relay.word(), 0).address();
            case "pc":
                pc = at(asked[1]);
                return "ok";
            case "counts":
                return ANSWERED + " " + MISSED;
            default:
                return "what?";
        }
    }

    private static InetSocketAddress at(String address) throws Exception {
        return Address.read(address).find();
    }

    private static final class Side implements Relay.App {
        private final Path folder;

        Side(Path folder) {
            this.folder = folder;
        }

        @Override
        public InetSocketAddress pc() {
            return pc;
        }

        @Override
        public void answered() {
            ANSWERED.incrementAndGet();
        }

        @Override
        public void missed() {
            MISSED.incrementAndGet();
        }

        @Override
        public InputStream own(String name) throws IOException {
            Path file = folder.resolve(name);
            return Files.isRegularFile(file) ? Files.newInputStream(file) : null;
        }
    }
}
