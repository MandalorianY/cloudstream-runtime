#!/bin/bash
# Original boundary test code; exclude compiler-only Android/SDK signatures.
set -euo pipefail
fixture_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_tool=build-tools/37.0.0/d8
fixture_d8="$(python3 -B "$fixture_root/scripts/android_sdk.py" "$fixture_tool")/$fixture_tool"
fixture_temp="$(mktemp -d)"
trap 'rm -rf "$fixture_temp"' EXIT
mkdir -p "$fixture_temp/stubs/android/content" "$fixture_temp/stubs/com/lagradost/cloudstream3/plugins" "$fixture_temp/compiled" "$fixture_temp/dex"
cat >"$fixture_temp/stubs/android/content/Context.java" <<'JAVA'
package android.content; public class Context { public SharedPreferences getSharedPreferences(String name, int mode) { return null; } }
JAVA
cat >"$fixture_temp/stubs/android/content/SharedPreferences.java" <<'JAVA'
package android.content; public interface SharedPreferences { Editor edit(); interface Editor { Editor putInt(String key, int value); void apply(); } }
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/plugins/Plugin.java" <<'JAVA'
package com.lagradost.cloudstream3.plugins; public class Plugin { public void load(android.content.Context context) {} public void registerMainAPI(com.lagradost.cloudstream3.MainAPI api) {} }
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/MainAPI.java" <<'JAVA'
package com.lagradost.cloudstream3; public class MainAPI { public MainAPI() {} }
JAVA
if [[ "${1:-}" == "--concurrency" || "${1:-}" == "--catalog" || "${1:-}" == "--guest-playback" ]]; then
    python3 - "$fixture_temp/stubs" <<'STUBS'
from pathlib import Path
import sys
root = Path(sys.argv[1])
for package, name, body in [
    ("com.lagradost.cloudstream3", "MainPageData", "class MainPageData { public MainPageData(String name, String data, boolean horizontalImages) {} }"),
    ("com.lagradost.cloudstream3", "MainPageRequest", "class MainPageRequest { public String getData() {return null;} public String getName() {return null;} }"),
    ("com.lagradost.cloudstream3", "HomePageResponse", "class HomePageResponse { public HomePageResponse(java.util.List items, boolean hasNext) {} }"),
    ("com.lagradost.cloudstream3", "HomePageList", "class HomePageList { public HomePageList(String name, java.util.List items, boolean horizontalImages) {} }"),
    ("kotlin.coroutines", "Continuation", "interface Continuation {}"),
    ("kotlin.coroutines", "CoroutineContext", "interface CoroutineContext {}"),
    ("kotlin.jvm.functions", "Function1", "interface Function1 { Object invoke(Object a); }"),
    ("kotlin.jvm.functions", "Function2", "interface Function2 { Object invoke(Object a, Object b); }"),
    ("kotlinx.coroutines", "CoroutineScope", "interface CoroutineScope {}"),
    ("kotlinx.coroutines", "CoroutineStart", "class CoroutineStart {}"),
    ("kotlinx.coroutines", "Deferred", "interface Deferred { Object await(kotlin.coroutines.Continuation c); }"),
    ("kotlinx.coroutines", "BuildersKt", "class BuildersKt { public static Deferred async(CoroutineScope s, kotlin.coroutines.CoroutineContext c, CoroutineStart t, kotlin.jvm.functions.Function2 f) {return null;} }"),
]:
    path = root / package.replace(".", "/") / (name + ".java")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("package " + package + "; public " + body)
STUBS
    fixture_class=ConcurrentLookupFixture
    fixture_plugin='app.cloudstream.ConcurrentLookupFixture'
    fixture_archive=concurrent-lookup.cs3
    if [[ "$1" == "--catalog" ]]; then
        fixture_class=CatalogFixture
        fixture_plugin='app.cloudstream.CatalogFixture'
        fixture_archive=catalog.cs3
    elif [[ "$1" == "--guest-playback" ]]; then
        fixture_class=GuestPlaybackFixture
        fixture_plugin='app.cloudstream.GuestPlaybackFixture'
        fixture_archive=guest-playback.cs3
        # Test data only. No media utility is linked into the app or helper.
        ffmpeg -loglevel error -f lavfi -i testsrc2=s=320x240:r=24 -f lavfi -i sine=f=880:r=48000 \
            -t 10 -c:v libx264 -threads 2 -g 96 -sc_threshold 0 -c:a aac -f hls -hls_time 4 \
            -hls_segment_filename "$fixture_temp/%d.ts" "$fixture_temp/local.m3u8"
    fi
else
    fixture_class=IsolationFixture
    fixture_plugin='app.cloudstream.IsolationFixture$HTTPPlugin'
    fixture_archive=isolation-http.cs3
fi
javac --release 8 -d "$fixture_temp/signatures" $(find "$fixture_temp/stubs" -name '*.java')
javac --release 8 -classpath "$fixture_temp/signatures" -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/$fixture_class.java"
"$fixture_d8" --release --min-api 26 --output "$fixture_temp/dex" "$fixture_temp/compiled/app/cloudstream/$fixture_class"*.class
fixture_output="$fixture_root/Tests/Fixtures/$fixture_archive"
if [[ "${1:-}" == "--guest-playback" ]]; then
    fixture_output="${2:?provide a new fixture output directory}/$fixture_archive"
    test ! -e "$fixture_output"
fi
python3 - "$fixture_temp/dex/classes.dex" "$fixture_output" "$fixture_plugin" <<'PY'
import json, sys, zipfile
from pathlib import Path
manifest = dict(name='Catalog fixture' if sys.argv[3] == 'app.cloudstream.CatalogFixture' else 'Isolation HTTP fixture', version=1, requiresResources=False,
                pluginClassName=sys.argv[3])
with zipfile.ZipFile(sys.argv[2], 'w', zipfile.ZIP_DEFLATED) as archive:
    archive.writestr(zipfile.ZipInfo('manifest.json'), json.dumps(manifest), zipfile.ZIP_DEFLATED)
    archive.writestr(zipfile.ZipInfo('classes.dex'), Path(sys.argv[1]).read_bytes(), zipfile.ZIP_DEFLATED)
    if sys.argv[3] == 'app.cloudstream.GuestPlaybackFixture':
        for index in range(3):
            archive.write(Path(sys.argv[1]).parent.parent / f'{index}.ts', f'{index}.ts')
PY
