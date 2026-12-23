package librepanel.core;

import java.io.IOException;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Where the PC is, as a person types it or a link says it: "192.168.178.20", with its port, with
 * the "http://" before it, or the whole address of the QR code with the code behind the "#". The
 * PC's name does as well.
 *
 * <p>The app speaks http, unencrypted, and so only to an address of a home network ({@link
 * #atHome}, the same ones the PC answers: rust/app/src/addresses.rs). A name is looked up first
 * and what it leads to is held to the same rule ({@link #find}).
 */
public final class Address {
    /** The port Libre Panel answers phones on unless config.toml says another. */
    public static final int PORT = 8766;

    private static final Pattern TYPED =
            Pattern.compile(
                    "(?:http://)?(\\[[0-9A-Fa-f:.]+\\]|[0-9A-Za-z.-]+)(?::(\\d{1,5}))?/?(?:#(.*))?",
                    Pattern.CASE_INSENSITIVE);

    /** What was typed is no address of a home network. */
    public static final class Wrong extends Exception {
        private static final long serialVersionUID = 1;
    }

    /** the PC's name or number (an IPv6 one in its brackets) */
    public final String host;

    public final int port;

    /** the code that came with it ("": none) */
    public final String code;

    private Address(String host, int port, String code) {
        this.host = host;
        this.port = port;
        this.code = code;
    }

    /** What a person typed or pasted, or a link brought. */
    public static Address read(String typed) throws Wrong {
        Matcher parts = TYPED.matcher(typed.trim());
        if (!parts.matches()) throw new Wrong();
        String host = parts.group(1);
        int port = parts.group(2) == null ? PORT : Integer.parseInt(parts.group(2));
        if (port < 1 || port > 65535) throw new Wrong();
        String code = parts.group(3) == null ? "" : parts.group(3).trim();
        Address read = new Address(host, port, code.matches("[A-Za-z0-9 -]{1,20}") ? code : "");
        if (read.isNumber()) {
            try {
                if (!atHome(InetAddress.getByName(host))) throw new Wrong();
            } catch (IOException error) {
                throw new Wrong(); // ("192.168.1": no name either)
            }
        } else if (!host.matches("(?:[0-9A-Za-z](?:[0-9A-Za-z-]*[0-9A-Za-z])?\\.?)+")) {
            throw new Wrong();
        }
        return read;
    }

    /** Whether it is a number and no name: nothing is looked up for it. */
    private boolean isNumber() {
        return host.startsWith("[") || host.matches("[0-9.]+");
    }

    /**
     * The address to connect to: the first of a home network that the name leads to, one of the
     * old kind before one of the new (the PC listens on that). May ask the network.
     */
    public InetSocketAddress find() throws IOException, Wrong {
        return atHome(InetAddress.getAllByName(host), port);
    }

    static InetSocketAddress atHome(InetAddress[] among, int port) throws Wrong {
        InetAddress found = null;
        for (InetAddress each : among) {
            if (!atHome(each)) continue;
            if (found == null || (each instanceof Inet4Address && !(found instanceof Inet4Address))) {
                found = each;
            }
        }
        if (found == null) throw new Wrong();
        return new InetSocketAddress(found, port);
    }

    /** As it is shown and kept: "192.168.178.20:8766". */
    @Override
    public String toString() {
        return host + ":" + port;
    }

    /** An address to connect to as a request's Host names it, and as it is kept. */
    public static String said(InetSocketAddress address) {
        String host = address.getAddress().getHostAddress();
        int zone = host.indexOf('%');
        if (zone >= 0) host = host.substring(0, zone);
        return (host.indexOf(':') < 0 ? host : "[" + host + "]") + ":" + address.getPort();
    }

    /**
     * Whether an address is of the kind a home network has: private, link-local or this device
     * itself, and the shared range (100.64/10) Tailscale and the like give their devices.
     */
    public static boolean atHome(InetAddress address) {
        byte[] bytes = address.getAddress();
        int a = bytes[0] & 0xFF;
        int b = bytes[1] & 0xFF;
        if (bytes.length == 4) {
            return a == 10
                    || a == 127
                    || (a == 172 && b >= 16 && b < 32)
                    || (a == 192 && b == 168)
                    || (a == 169 && b == 254)
                    || (a == 100 && b >= 64 && b < 128);
        }
        return address.isLoopbackAddress() || (a == 0xFE && (b & 0xC0) == 0x80) || (a & 0xFE) == 0xFC;
    }
}
