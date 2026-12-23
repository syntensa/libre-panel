package librepanel.core;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.UnknownHostException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Finds the PC again after its address changed: each address of the home network this device is in
 * is asked once whether the PC that let this phone in is there ({@link Pc#here}). Nothing is
 * told to anybody else but that somebody asks.
 */
public final class Finder {
    /** So many at once; so long for one that is not there. */
    private static final int AT_ONCE = 32;

    private static final int WITHIN_MS = 500;

    private Finder() {}

    /** The PC's address now; null where it was found nowhere. May take some seconds. */
    public static InetSocketAddress find(Pc.Known phone, int port, List<InetAddress> among) {
        AtomicInteger next = new AtomicInteger();
        AtomicReference<InetSocketAddress> found = new AtomicReference<>();
        List<Thread> threads = new ArrayList<>();
        for (int i = 0; i < Math.min(AT_ONCE, among.size()); i++) {
            Thread thread =
                    new Thread(
                            () -> {
                                while (found.get() == null) {
                                    int mine = next.getAndIncrement();
                                    if (mine >= among.size()) return;
                                    InetSocketAddress to =
                                            new InetSocketAddress(among.get(mine), port);
                                    if (isThere(to, phone)) found.compareAndSet(null, to);
                                }
                            },
                            "finder");
            thread.setDaemon(true);
            thread.start();
            threads.add(thread);
        }
        try {
            for (Thread thread : threads) thread.join();
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
        return found.get();
    }

    private static boolean isThere(InetSocketAddress to, Pc.Known phone) {
        try {
            // (first whether anything listens there: most addresses are nobody's)
            Pc.connected(to, WITHIN_MS).close();
            return Pc.here(to, phone) == Pc.Here.YES;
        } catch (IOException error) {
            return false;
        }
    }

    /** The other addresses of the home networks this device is in, those nearest first. */
    public static List<InetAddress> around() {
        Set<InetAddress> around = new LinkedHashSet<>();
        try {
            for (NetworkInterface each : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                // (a phone's mobile network and a VPN are lines from one end to the other)
                if (!each.isUp() || each.isLoopback() || each.isPointToPoint()) continue;
                for (InterfaceAddress own : each.getInterfaceAddresses()) {
                    around.addAll(around(own.getAddress(), own.getNetworkPrefixLength()));
                }
            }
        } catch (IOException | RuntimeException error) {
            // (none known: there is nowhere to look)
        }
        return new ArrayList<>(around);
    }

    /**
     * The addresses of the network {@code own} is in, without itself: at most the 254 that differ
     * in their last number, as homes have them.
     */
    static List<InetAddress> around(InetAddress own, int prefix) {
        List<InetAddress> around = new ArrayList<>();
        byte[] bytes = own.getAddress();
        if (bytes.length != 4 || !Address.atHome(own) || own.isLoopbackAddress()) return around;
        int spread = 1 << (32 - Math.min(32, Math.max(24, prefix)));
        int last = bytes[3] & 0xFF;
        int first = last & -spread;
        for (int i = first + 1; i < first + spread - 1; i++) {
            if (i == last) continue;
            byte[] other = bytes.clone();
            other[3] = (byte) i;
            try {
                around.add(InetAddress.getByAddress(other));
            } catch (UnknownHostException error) {
                throw new IllegalStateException(error); // (four bytes are an address)
            }
        }
        return around;
    }
}
