#!/bin/bash
# Compiler-only signatures are excluded from the fixture: runtime execution uses the real bundled SDK.
set -euo pipefail
fixture_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_tool=build-tools/37.0.0/d8
fixture_d8="$(python3 -B "$fixture_root/scripts/android_sdk.py" "$fixture_tool")/$fixture_tool"
fixture_temp="$(mktemp -d)"
trap 'rm -rf "$fixture_temp"' EXIT
mkdir -p "$fixture_temp/stubs/kotlin/coroutines" "$fixture_temp/stubs/kotlin/jvm/functions" "$fixture_temp/stubs/androidx/preference" "$fixture_temp/stubs/android/content" "$fixture_temp/stubs/com/lagradost/cloudstream3/plugins" "$fixture_temp/compiled" "$fixture_temp/dex"
cat >"$fixture_temp/stubs/android/content/Context.java" <<'JAVA'
package android.content; public class Context { public SharedPreferences getSharedPreferences(String name, int mode) { return null; } }
JAVA
cat >"$fixture_temp/stubs/android/content/SharedPreferences.java" <<'JAVA'
package android.content; public interface SharedPreferences { String getString(String key, String fallback); }
JAVA
cat >"$fixture_temp/stubs/kotlin/jvm/functions/Function1.java" <<'JAVA'
package kotlin.jvm.functions; public interface Function1 { Object invoke(Object value); }
JAVA
for preference in SwitchPreferenceCompat EditTextPreference ListPreference; do
    cat >"$fixture_temp/stubs/androidx/preference/$preference.java" <<JAVA
package androidx.preference; public class $preference { public $preference(android.content.Context context) {} public void setKey(String key) {} public void setTitle(CharSequence title) {} public void setDefaultValue(Object value) {} public void setEntries(CharSequence[] values) {} public void setEntryValues(CharSequence[] values) {} }
JAVA
done
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/MainAPI.java" <<'JAVA'
package com.lagradost.cloudstream3;
public class MainAPI {
    public String getName() { return null; }
    public void setName(String name) {}
    public String getMainUrl() { return null; }
    public void setMainUrl(String url) {}
    public void setLang(String lang) {}
    public Object search(String query, int page, kotlin.coroutines.Continuation continuation) { return null; }
    public Object loadLinks(String data, boolean casting, kotlin.jvm.functions.Function1 subtitles,
                            kotlin.jvm.functions.Function1 links, kotlin.coroutines.Continuation continuation) { return null; }
    public java.util.Set<TvType> getSupportedTypes() { return null; }
}
JAVA
cat >"$fixture_temp/stubs/kotlin/coroutines/Continuation.java" <<'JAVA'
package kotlin.coroutines; public interface Continuation {}
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/TvType.java" <<'JAVA'
package com.lagradost.cloudstream3; public enum TvType { Live }
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/plugins/BasePlugin.java" <<'JAVA'
package com.lagradost.cloudstream3.plugins;
public class BasePlugin { public void load() {} public void registerMainAPI(com.lagradost.cloudstream3.MainAPI api) {} }
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/plugins/Plugin.java" <<'JAVA'
package com.lagradost.cloudstream3.plugins;
public class Plugin extends BasePlugin { public void load(android.content.Context context) {} public void registerMainAPI(com.lagradost.cloudstream3.MainAPI api) {} public void setOpenSettings(kotlin.jvm.functions.Function1 callback) {} }
JAVA
javac --release 8 -d "$fixture_temp/signatures" $(find "$fixture_temp/stubs" -name '*.java')
javac --release 8 -classpath "$fixture_temp/signatures" -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/GenericSettingsFixture.java"
"$fixture_d8" --release --min-api 26 --output "$fixture_temp/dex" "$fixture_temp/compiled/app/cloudstream/GenericSettingsFixture"*.class
cp "$fixture_temp/dex/classes.dex" "$fixture_root/Tests/Fixtures/extension-settings-fixture.dex"
