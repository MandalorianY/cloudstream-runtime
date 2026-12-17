package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.MainAPI;
import com.lagradost.cloudstream3.plugins.Plugin;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;
import kotlin.jvm.functions.Function2;
import kotlinx.coroutines.BuildersKt;
import kotlinx.coroutines.Deferred;

/** Eight independent status checks. The test broker withholds replies until all eight arrive. */
public final class ConcurrentLookupFixture extends Plugin {
    private static final int FANOUT_SOURCES = 50;
    private static final int FANOUT_REPLIES_PER_SOURCE = 2;
    private static final int BODY_BYTES = 768 * 1024;

    public void load(Context context) { registerMainAPI(new Provider()); }
    public static final class Provider extends MainAPI {
        private int homePageRequests;
        public Object load(String url, Continuation continuation) {
            lookup(continuation, "fixture", 0, null);
            return null;
        }
        public java.util.List<com.lagradost.cloudstream3.MainPageData> getMainPage() {
            ArrayList<com.lagradost.cloudstream3.MainPageData> pages = new ArrayList<>();
            for (int index = 0; index < 8; index++) {
                pages.add(new com.lagradost.cloudstream3.MainPageData(
                    "Section " + index, String.valueOf(index), false));
            }
            return pages;
        }
        public Object getMainPage(int page, com.lagradost.cloudstream3.MainPageRequest request,
                                  Continuation continuation) {
            if (page == 2) {
                int index = Integer.parseInt(request.getData());
                Object status = new Source(index, 0, null).invoke(null, continuation);
                if (((Integer)status).intValue() != 200 + index) {
                    throw new IllegalStateException("Incorrect section reply " + index);
                }
            } else {
                lookup(continuation, "fixture", homePageRequests++, null);
            }
            ArrayList<com.lagradost.cloudstream3.HomePageList> sections = new ArrayList<>();
            sections.add(new com.lagradost.cloudstream3.HomePageList(request.getName(),
                                                                     new ArrayList<>(), false));
            return new com.lagradost.cloudstream3.HomePageResponse(sections, false);
        }
        public Object loadLinks(String data, boolean casting, Function1 subtitles, Function1 links,
                                Continuation continuation) {
            if (data.equals("fanout") || data.equals("fanout-retained")) {
                fanout(continuation, data.equals("fanout-retained"));
                return Boolean.TRUE;
            }
            if (data.equals("retained") || data.equals("churn") || data.equals("keep-first")) {
                byte[][] retained = data.equals("churn") ? null : new byte[48][];
                boolean keepFirst = data.equals("keep-first");
                for (int wave = 0; wave < 6; wave++) {
                    lookup(continuation, data, wave, keepFirst && wave > 0 ? null : retained);
                    if (retained != null) {
                        verifyRetained(retained, keepFirst ? 8 : (wave + 1) * 8);
                    }
                }
            } else {
                lookup(continuation, data, 0, null);
                if (data.equals("allocation")) {
                    allocatePages();
                }
            }
            return Boolean.TRUE;
        }
        public Object search(String query, int page, Continuation continuation) {
            lookup(continuation, query, 0, null);
            return new ArrayList<>();
        }
        private void fanout(Continuation continuation, boolean keepReplies) {
            int replyCount = FANOUT_SOURCES * FANOUT_REPLIES_PER_SOURCE;
            byte[][] retained = keepReplies ? new byte[replyCount][] : null;
            ArrayList<Deferred> jobs = new ArrayList<>();
            for (int source = 0; source < FANOUT_SOURCES; source++) {
                jobs.add(BuildersKt.async(null, null, null, new FanoutSource(source, retained)));
            }
            for (int source = 0; source < FANOUT_SOURCES; source++) {
                Object result = jobs.get(source).await(continuation);
                if (!Boolean.TRUE.equals(result)) {
                    throw new IllegalStateException("Incomplete fan-out source " + source);
                }
            }
            if (retained != null)
                verifyRetained(retained, replyCount);
        }
        private void lookup(Continuation continuation, String mode, int wave, byte[][] retained) {
            ArrayList<Deferred> jobs = new ArrayList<>();
            for (int source = 0; source < 8; source++) {
                jobs.add(BuildersKt.async(null, null, null, new Source(source, wave, retained)));
            }
            for (int source = 0; source < jobs.size(); source++) {
                Object status = jobs.get(source).await(continuation);
                boolean rejected =
                    mode.equals("oversized") || (mode.equals("mixed") && source % 2 == 1);
                if (((Integer)status).intValue() != (rejected ? 599 : 200 + source)) {
                    throw new IllegalStateException("Incorrect reply for source " + source);
                }
            }
        }
        private void verifyRetained(byte[][] buffers, int count) {
            for (int index = 0; index < count; index++) {
                byte[] bytes = buffers[index];
                int expected = index + 1;
                if (bytes == null || bytes[0] != expected || bytes[bytes.length - 1] != expected) {
                    throw new IllegalStateException("Lost or corrupted retained buffer " + index);
                }
            }
        }
        private void allocatePages() {
            ArrayList<byte[]> buffers = new ArrayList<>();
            for (int index = 0; index < 8; index++) {
                byte[] bytes = new byte[8 * 1024 * 1024];
                for (int offset = 0; offset < bytes.length; offset += 1024) {
                    bytes[offset] = (byte)(index + 1);
                }
                buffers.add(bytes);
            }
            if (buffers.size() != 8)
                throw new IllegalStateException("Lost allocation");
        }
    }

    public static final class FanoutSource implements Function2 {
        private final int index;
        private final byte[][] retained;

        FanoutSource(int index, byte[][] retained) {
            this.index = index;
            this.retained = retained;
        }

        public Object invoke(Object scope, Object continuation) {
            try {
                // Force one retry and two full replies from every source.
                HttpURLConnection first = connect(0);
                try {
                    if (first.getResponseCode() != 503)
                        return Boolean.FALSE;
                } finally {
                    first.disconnect();
                }
                for (int stage = 1; stage <= FANOUT_REPLIES_PER_SOURCE; stage++) {
                    if (!readReply(stage))
                        return Boolean.FALSE;
                }
                return Boolean.TRUE;
            } catch (java.io.IOException error) {
                return Boolean.FALSE;
            }
        }

        private HttpURLConnection connect(int stage) throws java.io.IOException {
            return (HttpURLConnection) new URL("https://fixture.example/fanout/" + index + "/" +
                                               stage)
                .openConnection();
        }

        private boolean readReply(int stage) throws java.io.IOException {
            HttpURLConnection connection = connect(stage);
            int replyIndex = index * FANOUT_REPLIES_PER_SOURCE + stage - 1;
            try (java.io.InputStream body = connection.getInputStream()) {
                if (connection.getResponseCode() != 200)
                    return false;
                byte[] bytes = new byte[BODY_BYTES];
                int count = body.read(bytes);
                if (count != bytes.length || bytes[0] != replyIndex + 1 ||
                    bytes[count - 1] != replyIndex + 1) {
                    return false;
                }
                if (retained != null)
                    retained[replyIndex] = bytes;
                return true;
            } finally {
                connection.disconnect();
            }
        }
    }

    public static final class Source implements Function2 {
        private final int index;
        private final int wave;
        private final byte[][] retained;
        Source(int index, int wave, byte[][] retained) {
            this.index = index;
            this.wave = wave;
            this.retained = retained;
        }
        public Object invoke(Object scope, Object continuation) {
            try {
                HttpURLConnection c = (HttpURLConnection) new URL(
                                          "https://fixture.example/source/" + wave + "/" + index)
                                          .openConnection();
                int status = c.getResponseCode();
                try (java.io.InputStream body = c.getInputStream()) {
                    int expected = wave * 8 + index + 1;
                    if (body.read() != expected)
                        throw new IllegalStateException("Incorrect response body");
                    if (retained != null) {
                        byte[] bytes = new byte[BODY_BYTES - 1];
                        int read = body.read(bytes);
                        if (read != bytes.length || bytes[read - 1] != expected) {
                            throw new IllegalStateException("Incorrect retained response");
                        }
                        retained[wave * 8 + index] = bytes;
                    }
                }
                return Integer.valueOf(status);
            } catch (java.io.IOException e) {
                return Integer.valueOf(599);
            }
        }
    }
}
