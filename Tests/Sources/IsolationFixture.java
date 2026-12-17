package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.plugins.Plugin;
import com.lagradost.cloudstream3.MainAPI;
import java.net.HttpURLConnection;
import java.net.URL;

/** Original test-only plugins verify the helper-to-host network boundary. */
public final class IsolationFixture {
    public static final class HTTPPlugin extends Plugin {
        public void load(Context context) {
            request(context, "https://fixture.example/isolated");
            registerMainAPI(new MainAPI());
        }
    }
    private static void request(Context context, String address) {
        int status = 599;
        try {
            HttpURLConnection connection = (HttpURLConnection) new URL(address).openConnection();
            status = connection.getResponseCode();
        } catch (java.io.IOException exception) { /* Denied by the host broker. */
        }
        context.getSharedPreferences("isolation", 0).edit().putInt("status", status).apply();
    }
}
