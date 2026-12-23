package librepanel.core;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.net.InetAddress;
import java.net.InetSocketAddress;
import org.junit.Test;

public class AddressTest {
    @Test
    public void isReadAsAPersonTypesIt() throws Exception {
        String[][] typed = {
            {"192.168.178.20", "192.168.178.20:8766", ""},
            {" 192.168.178.20:9000 ", "192.168.178.20:9000", ""},
            {"http://10.0.0.7:8766/", "10.0.0.7:8766", ""},
            {"HTTP://10.0.0.7", "10.0.0.7:8766", ""},
            {"http://192.168.178.20:8766/#ABCD-EFGH", "192.168.178.20:8766", "ABCD-EFGH"},
            {"192.168.178.20:8766#ABCDEFGH", "192.168.178.20:8766", "ABCDEFGH"},
            {"my-pc", "my-pc:8766", ""},
            {"my-pc.fritz.box:8766", "my-pc.fritz.box:8766", ""},
            {"[fd00::12]:8766", "[fd00::12]:8766", ""},
        };
        for (String[] each : typed) {
            Address read = Address.read(each[0]);
            assertEquals(each[1], read.toString());
            assertEquals(each[2], read.code);
        }
    }

    @Test
    public void nothingElseIsOne() {
        String[] typed = {
            "", "   ", "https://192.168.178.20:8766", "ftp://10.0.0.7", "file:///sdcard/x",
            "8.8.8.8", "http://93.184.216.34:8766/", "[2606:4700::1111]:8766", "172.32.0.1",
            "192.168.178.20:0", "192.168.178.20:99999", "192.168.178.20/other", "192.168.1.5?x=1",
            "me@192.168.178.20", "192.168.178.20 8766", "a b", "-pc", "pc..home", "192.168.178.999",
            "192.168.178.20\r\nHost: x", "javascript:alert(1)", "//192.168.1.5",
        };
        for (String each : typed) {
            assertThrows(each, Address.Wrong.class, () -> Address.read(each));
        }
    }

    /** The same addresses, one by one, as the PC answers (rust/app/src/addresses.rs, at_home). */
    @Test
    public void aHomeNetworkHasTheseAddresses() throws Exception {
        String[] home = {
            "10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.254", "192.168.0.1",
            "169.254.3.4", "127.0.0.1", "100.64.0.1", "100.127.255.254", "::1", "fe80::1", "febf::1",
            "fc00::1", "fdff::1", "::ffff:192.168.1.5",
        };
        String[] out = {
            "9.255.255.255", "11.0.0.1", "172.15.255.255", "172.32.0.0", "192.167.255.255",
            "192.169.0.0", "169.253.0.1", "126.0.0.1", "128.0.0.1", "100.63.255.255", "100.128.0.0",
            "0.0.0.0", "255.255.255.255", "224.0.0.251", "::", "2001:db8::1", "fec0::1", "fbff::1",
            "::ffff:8.8.8.8",
        };
        for (String each : home) assertTrue(each, Address.atHome(InetAddress.getByName(each)));
        for (String each : out) assertFalse(each, Address.atHome(InetAddress.getByName(each)));
    }

    @Test
    public void aNameIsHeldToTheSameRule() throws Exception {
        // (what a name leads to: out into the internet, or to several at once)
        InetAddress[] out = {InetAddress.getByName("93.184.216.34"), InetAddress.getByName("::")};
        assertThrows(Address.Wrong.class, () -> Address.atHome(out, 80));
        InetAddress[] both = {
            InetAddress.getByName("93.184.216.34"), InetAddress.getByName("fd00::5"),
            InetAddress.getByName("192.168.1.9"), InetAddress.getByName("192.168.1.10"),
        };
        assertEquals("192.168.1.9:80", Address.said(Address.atHome(both, 80)));
        InetSocketAddress found = Address.read("localhost:9000").find();
        assertEquals("127.0.0.1:9000", Address.said(found)); // (the PC listens on the old kind)
        assertEquals(
                "[fe80:0:0:0:0:0:0:1]:8766",
                Address.said(new InetSocketAddress(InetAddress.getByName("fe80::1%1"), 8766)));
    }
}
