package app.cloudstream;

import android.content.Context;
import com.lagradost.cloudstream3.MainAPI;
import com.lagradost.cloudstream3.TvType;
import com.lagradost.cloudstream3.plugins.Plugin;
import com.lagradost.cloudstream3.plugins.BasePlugin;
import java.util.*;

/** Original fixtures verify capability discovery without any extension-specific class names. */
public final class GenericSettingsFixture {
    public static final class CrossPlatformPlugin extends BasePlugin {
        @Override
        public void load() {
            registerMainAPI(new Provider("Portable Source", "https://portable.example"));
        }
    }
    public static final class AndroidPortablePlugin extends Plugin {
        @Override
        public void load() {
            registerMainAPI(
                new Provider("Android Portable Source", "https://android-portable.example"));
        }
    }
    public static final class PreferencesPlugin extends Plugin {
        @Override
        public void load(Context context) {
            android.content.SharedPreferences preferences =
                context.getSharedPreferences("custom.preferences", 0);
            registerMainAPI(new Provider(preferences.getString("label", "Preference Source"),
                                         "https://preferences.example"));
            setOpenSettings(new SettingsCallback());
        }
    }
    public static final class SettingsCallback implements kotlin.jvm.functions.Function1 {
        @Override
        public Object invoke(Object input) {
            Context context = (Context)input;
            androidx.preference.SwitchPreferenceCompat toggle =
                new androidx.preference.SwitchPreferenceCompat(context);
            toggle.setKey("enabled");
            toggle.setTitle("Enable subtitles");
            toggle.setDefaultValue(Boolean.TRUE);
            androidx.preference.EditTextPreference label =
                new androidx.preference.EditTextPreference(context);
            label.setKey("label");
            label.setTitle("Display name");
            label.setDefaultValue("Preference Source");
            androidx.preference.ListPreference mode =
                new androidx.preference.ListPreference(context);
            mode.setKey("mode");
            mode.setTitle("Quality");
            mode.setDefaultValue("auto");
            mode.setEntries(new CharSequence[] {"Automatic", "High"});
            mode.setEntryValues(new CharSequence[] {"auto", "high"});
            return null;
        }
    }
    public static final class RegisteredPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new Provider("Plain Source", "https://plain.example"));
            registerMainAPI(new Provider("Second Source", "https://second.example"));
        }
    }
    public static final class ReorderedPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new Provider("Second Source", "https://second.example"));
            registerMainAPI(new Provider("Plain Source", "https://plain.example"));
        }
    }
    public static final class UnconfiguredPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new Provider("Plain Source", "https://plain.example"));
            registerMainAPI(new UnconfiguredProvider());
        }
    }
    public static final class UnconfiguredProvider extends MainAPI {
        @Override public String getName() { return "Unconfigured Source"; }
        @Override public String getMainUrl() { return null; }
    }
    public static final class NamedPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new Provider("Named Collection", "https://collection.example"));
            NamedState.INSTANCE.sourceNames();
        }
    }
    public static final class NamedState {
        public static final NamedState INSTANCE = new NamedState();
        private boolean enabled = true;
        private String url;
        public List<String> sourceNames() { return Collections.singletonList("Named Source"); }
        public boolean isSourceEnabled(String name) { return enabled; }
        public String getSourceMainUrl(String name) { return url; }
        public void setEnabled(String name, boolean value) { enabled = value; }
        public void setSourceUrl(String name, String value) { url = value; }
    }
    public static final class IdentityPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new IdentityProvider("Écho / \"Q\""));
            registerMainAPI(new Provider("Écho / \"Q\"", "https://other.example"));
            registerMainAPI(new IdentityProvider("Écho / \"Q\""));
            registerMainAPI(new IdentityProvider("Another name"));
        }
    }
    public static final class IdentityProvider extends MainAPI {
        private final String label;
        private int nameReads;
        public IdentityProvider(String label) { this.label = label; }
        @Override
        public String getName() {
            if (++nameReads != 1) throw new IllegalStateException("read provider name twice");
            return label;
        }
    }
    public static final class SearchPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new SearchProvider());
        }
    }
    public static final class SearchProvider extends MainAPI {
        public SearchProvider() {
            setName("Search Source");
            setMainUrl("https://search.example");
        }
        @Override
        public Object search(String query, int page, kotlin.coroutines.Continuation continuation) {
            return null;
        }
    }
    public static final class LivePlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new LiveProvider());
        }
    }
    public static final class LiveProvider extends MainAPI {
        public LiveProvider() {
            setName("Live Source");
            setMainUrl("https://live.example");
            setLang("en");
        }
        @Override
        public Set<TvType> getSupportedTypes() {
            return Collections.singleton(TvType.Live);
        }
    }
    public static final class SnapshotPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new Provider("Snapshot Collection", "https://collection.example"));
            SnapshotState.INSTANCE.snapshot();
        }
    }
    /** Two independently configurable sources. These callbacks perform no I/O. */
    public static final class StreamSourcesPlugin extends Plugin {
        @Override
        public void load(Context context) {
            registerMainAPI(new StreamSourcesProvider());
            SnapshotState.INSTANCE.snapshot();
        }
    }
    public static final class StreamSourcesProvider extends MainAPI {
        @Override
        public Object loadLinks(String data, boolean casting, kotlin.jvm.functions.Function1 subtitles,
                                kotlin.jvm.functions.Function1 links,
                                kotlin.coroutines.Continuation continuation) {
            for (Map.Entry<String, SnapshotPreference> source : SnapshotState.INSTANCE.snapshot().entrySet()) {
                if (!source.getValue().enabled) continue;
                String id = source.getKey();
                subtitles.invoke(new FixtureSubtitle(id));
                links.invoke(new FixtureLink(id));
            }
            return Boolean.TRUE;
        }
    }
    public static final class FixtureLink {
        public final String name;
        public final String type = "M3U8";
        public final String url;
        FixtureLink(String id) { name = id; url = "https://stream.example/" + id + ".m3u8"; }
    }
    public static final class FixtureSubtitle {
        public final String lang;
        public final String url;
        FixtureSubtitle(String id) { lang = id; url = "https://stream.example/" + id + ".vtt"; }
    }
    public static final class SnapshotRegistry {
        public static final SnapshotRegistry INSTANCE = new SnapshotRegistry();
        public List<SnapshotSource> getSources() {
            return Arrays.asList(new SnapshotSource("one", "First Source"),
                                 new SnapshotSource("two", "Second Source"));
        }
    }
    public static final class SnapshotSource {
        private final String id;
        private final String name;
        SnapshotSource(String id, String name) {
            this.id = id;
            this.name = name;
        }
        public String getId() { return id; }
        public String getName() { return name; }
        public List<String> getDefaultBackupUrls() {
            return Collections.singletonList("https://mirror.example");
        }
    }
    public static final class SnapshotState {
        public static final SnapshotState INSTANCE = new SnapshotState();
        private final Map<String, SnapshotPreference> settings = new LinkedHashMap<>();
        SnapshotState() {
            for (SnapshotSource source : SnapshotRegistry.INSTANCE.getSources()) {
                settings.put(source.getId(), new SnapshotPreference());
            }
        }
        public Map<String, SnapshotPreference> snapshot() { return new LinkedHashMap<>(settings); }
        public void setEnabled(Map<String, Boolean> edits) {
            for (Map.Entry<String, Boolean> edit : edits.entrySet()) {
                settings.get(edit.getKey()).enabled = edit.getValue();
            }
        }
        public boolean setPrimaryUrl(String id, String url) {
            if (!url.startsWith("https://") || "https://rejected.example".equals(url))
                return false;
            // Deliberately acknowledge an edit without applying it.
            if ("https://ignored.example".equals(url))
                return true;
            settings.get(id).url = new SnapshotUrl(url, null);
            return true;
        }
        public boolean setBackupUrls(String id, List<String> urls) {
            if (urls.size() > 4)
                return false;
            settings.get(id).backupOverride = urls;
            return true;
        }
    }
    public static final class SnapshotPreference {
        private boolean enabled = true;
        private SnapshotUrl url = new SnapshotUrl("https://old.example", "https://current.example");
        private List<String> backupOverride;
    }
    public static final class SnapshotUrl {
        private final String configured;
        private final String resolved;
        SnapshotUrl(String configured, String resolved) {
            this.configured = configured;
            this.resolved = resolved;
        }
    }
    public static final class Provider extends MainAPI {
        public Provider(String name, String url) {
            setName(name);
            setMainUrl(url);
            setLang("en");
        }
    }
}
