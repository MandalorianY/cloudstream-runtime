package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.MainAPI;
import com.lagradost.cloudstream3.plugins.Plugin;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;

/** Original fixture: three locally generated MPEG-TS resources, no external traffic. */
public final class GuestPlaybackFixture extends Plugin {
    public void load(Context context) { registerMainAPI(new Provider()); }

    public static final class Link {
        public final String name = "Fixture";
        public final String type = "M3U8";
        public final String url;
        Link(String address) { url = address; }
    }

    public static final class Provider extends MainAPI implements Runnable {
        private ServerSocket listener;
        public Object loadLinks(String data, boolean casting, Function1 subtitles, Function1 links,
                                Continuation continuation) throws Exception {
            listener = new ServerSocket(0, 4, InetAddress.getByName("127.0.0.1"));
            new Thread(this).start();
            links.invoke(new Link("http://127.0.0.1:" + listener.getLocalPort() + "/master.m3u8"));
            return Boolean.TRUE;
        }

        public void run() {
            try {
                while (!listener.isClosed()) {
                    Socket socket = listener.accept();
                    try {
                        respond(socket);
                    } finally {
                        socket.close();
                    }
                }
            } catch (Exception ignored) {
                // A failed request must not provide a usable media response.
            }
        }

        private void respond(Socket socket) throws Exception {
            InputStream input = socket.getInputStream();
            StringBuilder first = new StringBuilder();
            int b;
            while ((b = input.read()) > 0 && b != 13 && first.length() < 256)
                first.append((char)b);
            String path = first.toString().split(" ")[1];
            byte[] body;
            String mime = "application/vnd.apple.mpegurl";
            if (path.equals("/master.m3u8")) {
                body =
                    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=600000\nmedia.m3u8\n".getBytes("UTF-8");
            } else if (path.equals("/media.m3u8")) {
                body = ("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n"
                        + "#EXTINF:4,\n0.ts\n#EXTINF:4,\n1.ts\n#EXTINF:2,\n2.ts\n#EXT-X-ENDLIST\n")
                           .getBytes("UTF-8");
            } else {
                if (!path.equals("/0.ts") && !path.equals("/1.ts") && !path.equals("/2.ts"))
                    return;
                mime = "video/mp2t";
                InputStream asset = GuestPlaybackFixture.class.getResourceAsStream(path);
                body = new byte[asset.available()];
                if (asset.read(body) != body.length)
                    return;
                asset.close();
            }
            String head = "HTTP/1.1 200 OK\r\nContent-Type: " + mime +
                          "\r\nContent-Length: " + body.length + "\r\nContent-Range: bytes 0-" +
                          (body.length - 1) + "/" + body.length + "\r\n\r\n";
            OutputStream out = socket.getOutputStream();
            out.write(head.getBytes("UTF-8"));
            out.write(body);
        }
    }
}
