package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.*;
import com.lagradost.cloudstream3.plugins.Plugin;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import kotlin.coroutines.Continuation;

/** Original offline workload. The benchmark host supplies all HTTP replies. */
public final class CatalogFixture extends Plugin {
    public void load(Context context) { registerMainAPI(new Provider()); }

    public static final class Utilities {
        public static int adjacent(int a, int b) { return b - a == 1 ? 1 : 0; }
        public static String compact(String text) { return text.replace(" ", ""); }
    }

    public static final class Card {
        public final String name;
        public final String url;
        Card(String key) {
            name = "Title " + key;
            url = "https://catalog.example/" + key;
        }
    }

    public static final class SearchPage {
        public final ArrayList<Card> items;
        public final boolean hasNext = false;
        SearchPage(ArrayList<Card> items) { this.items = items; }
    }

    public static final class Provider extends MainAPI {
        public Object search(String query, int page, Continuation continuation) {
            ArrayList<Card> cards = new ArrayList<>();
            cards.add(new Card("search?id=one%2Btwo"));
            return query.equals("list") ? cards : new SearchPage(cards);
        }

        public String getCatalogDiscoveryMetadata() {
            return "{\"version\":1,\"items\":{" +
                "\"https://catalog.example/search?id=one%2Btwo\":{" +
                "\"tags\":[\"Adventure\"],\"posterUrl\":\"/art/search.jpg\",\"name\":\"Ignored\"}," +
                "\"https://catalog.example/0/0\":{\"posterUrl\":\"/art/home.jpg\"}}," +
                "\"shelves\":{\"0\":\"editorial\"}}";
        }

        public java.util.List<MainPageData> getMainPage() {
            ArrayList<MainPageData> pages = new ArrayList<>();
            for (int i = 0; i < 20; i++)
                pages.add(new MainPageData("Shelf " + i, "" + i, false));
            return pages;
        }

        public Object getMainPage(int page, MainPageRequest request, Continuation continuation)
            throws Exception {
            String key = request.getData();
            HttpURLConnection connection =
                (HttpURLConnection) new URL("https://catalog.example/" + key).openConnection();
            if (connection.getResponseCode() != 200)
                throw new IllegalStateException(key);
            ArrayList<Card> cards = new ArrayList<>();
            for (int i = 0; i < 20; i++)
                cards.add(new Card(key + "/" + i));
            ArrayList<HomePageList> sections = new ArrayList<>();
            sections.add(new HomePageList(request.getName(), cards, false));
            return new HomePageResponse(sections, false);
        }
    }
}
