package librepanel.app;

import android.content.Context;
import android.content.SharedPreferences;

import librepanel.core.Address;
import librepanel.core.Pc;
import librepanel.core.Relay;

/**
 * What the app keeps, for itself alone (its private folder; no backup takes it along, see the
 * manifest): where the PC is, what this device shows it to be let in, and the relay's address.
 */
final class Keep {
    private final SharedPreferences kept;

    Keep(Context context) {
        kept = context.getSharedPreferences("panel", Context.MODE_PRIVATE);
    }

    /** This device as the PC knows it; null where it is connected with none. */
    Pc.Known phone() {
        String id = kept.getString("id", null);
        String token = kept.getString("token", null);
        return id == null || token == null ? null : new Pc.Known(id, token);
    }

    /** The PC as it was typed: its name, where the person gave that. */
    String typed() {
        return kept.getString("typed", "");
    }

    /** The PC's address when it last answered ("": it never did). */
    String last() {
        return kept.getString("last", "");
    }

    void connected(Address typed, String last, Pc.Known phone) {
        kept.edit()
                .putString("typed", typed.toString())
                .putString("last", last)
                .putString("id", phone.id)
                .putString("token", phone.token)
                .apply();
    }

    void moved(String last) {
        kept.edit().putString("last", last).apply();
    }

    /** The PC no longer knows this device: only its address stays, for the next time. */
    void forget() {
        kept.edit().remove("id").remove("token").remove("word").remove("port").apply();
    }

    /** The relay's word and port: the same each time, as the browser part keeps files by them. */
    String word() {
        String word = kept.getString("word", null);
        if (word == null) {
            word = Relay.word();
            kept.edit().putString("word", word).apply();
        }
        return word;
    }

    int port() {
        return kept.getInt("port", 0);
    }

    void port(int port) {
        kept.edit().putInt("port", port).apply();
    }
}
