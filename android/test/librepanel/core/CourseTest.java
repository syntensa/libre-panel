package librepanel.core;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.net.InetAddress;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;

public class CourseTest {
    @Test
    public void thePausesGrowAndBeginAnew() {
        Course course = new Course();
        long[] pauses = {1000, 2000, 4000, 8000, 15000, 15000};
        long now = 5000;
        for (long pause : pauses) {
            assertEquals(pause, course.missed(now));
            now += pause;
        }
        assertEquals(30000, course.missed(5000 + 600001)); // (gone for long: seldom)
        course.answered();
        assertEquals(0, course.gone(now));
        assertEquals(1000, course.missed(now));
        assertEquals(700, course.gone(now + 700));
    }

    /** A night without the PC: it is looked for a few times at first, then twice an hour. */
    @Test
    public void aPcThatIsOffIsLookedForEverMoreSeldom() {
        Course course = new Course();
        assertFalse(course.searches(1000000));
        List<Long> searches = new ArrayList<>();
        for (long now = 0; now < 8 * 3600000L; ) {
            long pause = course.missed(now);
            if (course.searches(now)) searches.add(now / 1000);
            now += pause;
        }
        assertEquals("[30, 150, 765, 2565]", searches.subList(0, 4).toString());
        assertEquals(18, searches.size());
        course.answered();
        assertFalse(course.searches(9 * 3600000L));
    }

    @Test
    public void theLightIsTheDevicesOwnOrLess() {
        assertEquals(Light.OWN, Light.window(100, 40), 0);
        assertEquals(40 / 255f / 2, Light.window(50, 40), 1e-6);
        assertEquals(1f * 0.5f, Light.window(50, 4095), 1e-6); // (a scale of the maker's own)
        assertTrue(Light.window(0, 255) > 0 && Light.window(0, 255) < 0.01);
        for (int own = 0; own <= 255; own += 15) {
            float before = 0;
            for (int level = 0; level < 100; level++) {
                float light = Light.window(level, own);
                assertTrue(light >= before && light <= Math.max(0.004f, Math.max(1, own) / 255f));
                before = light;
            }
        }
    }

    @Test
    public void onlyTheNeighboursOfAHomeNetworkAreAsked() throws Exception {
        List<InetAddress> around = Finder.around(InetAddress.getByName("192.168.178.20"), 24);
        assertEquals(253, around.size());
        assertEquals("192.168.178.1", around.get(0).getHostAddress());
        assertEquals("192.168.178.254", around.get(252).getHostAddress());
        assertFalse(around.contains(InetAddress.getByName("192.168.178.20")));
        assertEquals(253, Finder.around(InetAddress.getByName("10.1.2.3"), 8).size());
        List<InetAddress> few = Finder.around(InetAddress.getByName("192.168.1.130"), 29);
        assertEquals("[/192.168.1.129, /192.168.1.131, /192.168.1.132, /192.168.1.133, "
                + "/192.168.1.134]", few.toString());
        for (String own : new String[] {"8.8.8.8", "127.0.0.1", "fe80::1"}) {
            assertTrue(own, Finder.around(InetAddress.getByName(own), 24).isEmpty());
        }
        assertTrue(Finder.around(InetAddress.getByName("10.0.0.1"), 32).isEmpty());
    }
}
