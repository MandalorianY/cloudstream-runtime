#!/bin/bash
# Original fixture compiled against Android signatures; no Android implementations are packaged.
set -euo pipefail
fixture_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_tools=build-tools/37.0.0
fixture_platform=platforms/android-36/android.jar
fixture_sdk="$(python3 -B "$fixture_root/scripts/android_sdk.py" "$fixture_tools/d8" "$fixture_tools/aapt2" "$fixture_platform")"
fixture_temp="$(mktemp -d)"
trap 'rm -rf "$fixture_temp"' EXIT
mkdir -p "$fixture_temp/stubs/com/lagradost/cloudstream3/plugins" "$fixture_temp/stubs/kotlin/jvm/functions" "$fixture_temp/stubs/app/cloudstream" "$fixture_temp/compiled" "$fixture_temp/dex" "$fixture_temp/res/layout"
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/plugins/Plugin.java" <<'JAVA'
package com.lagradost.cloudstream3.plugins; public class Plugin { public void load(android.content.Context c) {} public void registerMainAPI(com.lagradost.cloudstream3.MainAPI api) {} public void setOpenSettings(kotlin.jvm.functions.Function1 f) {} }
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/MainAPI.java" <<'JAVA'
package com.lagradost.cloudstream3; public class MainAPI {}
JAVA
cat >"$fixture_temp/stubs/kotlin/jvm/functions/Function1.java" <<'JAVA'
package kotlin.jvm.functions; public interface Function1 {Object invoke(Object value);}
JAVA
# The reusable provider implementation is compiled into extension-settings-fixture.dex.
cat >"$fixture_temp/stubs/app/cloudstream/GenericSettingsFixture.java" <<'JAVA'
package app.cloudstream; public class GenericSettingsFixture {public static class Provider extends com.lagradost.cloudstream3.MainAPI {public Provider(String name,String url){}}}
JAVA
fixture_android="$fixture_sdk/$fixture_platform"
mkdir -p "$fixture_temp/stubs/androidx/fragment/app"
cat >"$fixture_temp/stubs/androidx/fragment/app/Fragment.java" <<'JAVA'
package androidx.fragment.app; public class Fragment { public void onStart() {} public android.content.Context requireContext() {return null;} }
JAVA
cat >"$fixture_temp/stubs/androidx/fragment/app/FragmentActivity.java" <<'JAVA'
package androidx.fragment.app; public class FragmentActivity extends android.app.Activity {public FragmentManager getSupportFragmentManager(){return null;}}
JAVA
cat >"$fixture_temp/stubs/androidx/fragment/app/FragmentManager.java" <<'JAVA'
package androidx.fragment.app; public class FragmentManager {public Fragment findFragmentByTag(String tag){return null;}}
JAVA
cat >"$fixture_temp/stubs/androidx/fragment/app/DialogFragment.java" <<'JAVA'
package androidx.fragment.app; public class DialogFragment extends Fragment {public android.app.Dialog onCreateDialog(android.os.Bundle state){return null;} public void show(FragmentManager manager,String tag){} public void dismiss(){}}
JAVA
mkdir -p "$fixture_temp/stubs/androidx/appcompat/app"
cat >"$fixture_temp/stubs/androidx/appcompat/app/AppCompatDialog.java" <<'JAVA'
package androidx.appcompat.app; public class AppCompatDialog extends android.app.Dialog {public AppCompatDialog(android.content.Context context){super(context);}}
JAVA
javac --release 8 -classpath "$fixture_android" -d "$fixture_temp/signatures" $(find "$fixture_temp/stubs" -name '*.java')
javac --release 8 -classpath "$fixture_android:$fixture_temp/signatures" -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/CustomSettingsFixture.java"
"$fixture_sdk/$fixture_tools/d8" --release --min-api 26 --lib "$fixture_android" --output "$fixture_temp/dex" "$fixture_temp/compiled/app/cloudstream/CustomSettingsFixture"*.class "$fixture_root/Tests/Fixtures/extension-settings-fixture.dex"
cat >"$fixture_temp/res/layout/settings.xml" <<'XML'
<LinearLayout xmlns:android="http://schemas.android.com/apk/res/android" android:layout_width="match_parent" android:layout_height="wrap_content" android:orientation="vertical">
<TextView android:id="@+id/heading" android:layout_width="match_parent" android:layout_height="wrap_content" android:text="Guest-defined controls" />
</LinearLayout>
XML
mkdir -p "$fixture_temp/res/xml" "$fixture_temp/res/values"
cat >"$fixture_temp/res/xml/preference_settings.xml" <<'XML'
<PreferenceScreen xmlns:android="http://schemas.android.com/apk/res/android">
    <SwitchPreferenceCompat android:key="toggle" android:title="Enable feature" android:defaultValue="true" />
    <ListPreference android:key="quality" android:title="Quality" android:entries="@array/quality_labels"
        android:entryValues="@array/quality_values" android:defaultValue="auto" />
    <EditTextPreference android:key="address" android:title="Address" />
    <SeekBarPreference android:key="buffer" android:title="Buffer size" />
    <SwitchPreferenceCompat android:key="transient" android:title="Temporary choice" android:defaultValue="true"
        android:persistent="false" />
    <SwitchPreferenceCompat android:key="implicit" android:title="No saved default" />
</PreferenceScreen>
XML
cat >"$fixture_temp/res/values/preference_settings.xml" <<'XML'
<resources>
    <string name="quality_auto">Automatic</string>
    <string-array name="quality_labels"><item>@string/quality_auto</item><item>High</item></string-array>
    <string-array name="quality_values"><item>auto</item><item>high</item></string-array>
</resources>
XML
cat >"$fixture_temp/AndroidManifest.xml" <<'XML'
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="app.cloudstream.fixture"><application android:label="Settings fixture" /></manifest>
XML
"$fixture_sdk/$fixture_tools/aapt2" compile --dir "$fixture_temp/res" -o "$fixture_temp/resources.zip"
"$fixture_sdk/$fixture_tools/aapt2" link --min-sdk-version 26 --target-sdk-version 36 -I "$fixture_android" --manifest "$fixture_temp/AndroidManifest.xml" -o "$fixture_temp/resources.apk" "$fixture_temp/resources.zip"
python3 - "$fixture_temp" "$fixture_root/Tests/Fixtures/custom-settings.cs3" <<'PY'
import json,sys,zipfile
from pathlib import Path
root=Path(sys.argv[1])
with zipfile.ZipFile(sys.argv[2],'w',zipfile.ZIP_DEFLATED) as output:
    def write(name, data):
        output.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)

    with zipfile.ZipFile(root/'resources.apk') as resources:
        for name in sorted(resources.namelist()):
            if name not in {'manifest.json', 'classes.dex'}:
                write(name, resources.read(name))
    write('manifest.json',json.dumps(dict(name='Custom settings fixture',version=1,requiresResources=True,pluginClassName='app.cloudstream.CustomSettingsFixture')))
    write('classes.dex',(root/'dex/classes.dex').read_bytes())
PY
