import android.net.Uri;
import android.util.LruCache;

// Both runtimes execute this same DEX. Keep inputs local and deterministic.
public final class FrameworkProbe {
    private static void probeClass(String name) {
        try {
            System.out.println("class:" + name + "=" + Class.forName(name).getName());
        } catch (ClassNotFoundException missing) {
            System.out.println("class:" + name + "=missing");
        }
    }

    public static void main(String[] ignored) {
        probeClass("int");
        probeClass("java.lang.String[]");
        probeClass("[I");
        probeClass("[Ljava.lang.String;");
        probeClass("[Lmissing.Probe;");
        Uri uri = Uri.parse("https://example.invalid/?p=a+b%2Bc&p=two&empty=");
        System.out.println("query=" + uri.getQueryParameter("p"));
        System.out.println("repeated=" + uri.getQueryParameters("p").size());
        System.out.println("empty=" + uri.getQueryParameter("empty"));
        LruCache<String, String> cache = new LruCache<>(2);
        cache.put("a", "first");
        cache.put("b", "second");
        cache.get("a");
        java.util.Map<String, String> snapshot = cache.snapshot();
        cache.resize(1);
        System.out.println("retained=" + cache.get("a"));
        System.out.println("evicted=" + cache.get("b"));
        cache.trimToSize(0);
        System.out.println("trimmed=" + cache.size());
        System.out.println("capacity=" + cache.maxSize());
        System.out.println("snapshot=" + snapshot.size());
    }
}
