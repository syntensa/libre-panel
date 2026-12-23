package librepanel.core;

/**
 * A PC that does not answer: when it is asked again, and when it is looked for at another address.
 * The router may have given it one while it was off. All times are milliseconds of one clock.
 */
public final class Course {
    /** The pauses before each new try, as the page has them (data/phone/phone.js), then the last. */
    private static final long[] PAUSES = {1000, 2000, 4000, 8000, 15000};

    private static final long SELDOM = 30000;
    private static final long LONG = 600000;

    /**
     * Looking for it means asking every address of the home network once, some seconds' work. The
     * first time soon, then ever more seldom: a PC that is off stays off for the night.
     */
    private static final long[] SEARCHES = {20000, 120000, 600000, 1800000};

    private long since = -1;
    private int tries = 0;
    private int searches = 0;
    private long searched = 0;

    /** It did not answer: how long to wait before the next try. */
    public synchronized long missed(long now) {
        if (since < 0) {
            since = searched = now;
            tries = searches = 0;
        }
        if (now - since > LONG) return SELDOM;
        return PAUSES[Math.min(tries++, PAUSES.length - 1)];
    }

    public synchronized void answered() {
        since = -1;
    }

    /** Whether it is time to look for it elsewhere: said once each time. */
    public synchronized boolean searches(long now) {
        if (since < 0) return false;
        if (now - searched < SEARCHES[Math.min(searches, SEARCHES.length - 1)]) return false;
        searches++;
        searched = now;
        return true;
    }

    /** How long it has not answered; 0 while it does. */
    public synchronized long gone(long now) {
        return since < 0 ? 0 : now - since;
    }
}
