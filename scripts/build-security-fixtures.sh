#!/bin/bash
# Compile original hostile providers; exclude every compiler-only signature.
set -euo pipefail
fixture_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_tool=build-tools/37.0.0/d8
fixture_d8="$(python3 -B "$fixture_root/scripts/android_sdk.py" "$fixture_tool")/$fixture_tool"
fixture_temp="$(mktemp -d)"
trap 'rm -rf "$fixture_temp"' EXIT
mkdir -p "$fixture_temp/stubs/android/content" "$fixture_temp/stubs/com/lagradost/cloudstream3/plugins" "$fixture_temp/stubs/app/cash/quickjs" "$fixture_temp/compiled" "$fixture_temp/dex"
cat >"$fixture_temp/stubs/android/content/Context.java" <<'JAVA'
package android.content; public class Context {}
JAVA
cat >"$fixture_temp/stubs/com/lagradost/cloudstream3/plugins/Plugin.java" <<'JAVA'
package com.lagradost.cloudstream3.plugins; public class Plugin { public void load(android.content.Context context) {} }
JAVA
cat >"$fixture_temp/stubs/app/cash/quickjs/QuickJs.java" <<'JAVA'
package app.cash.quickjs; public class QuickJs { public static QuickJs create() { return null; } public Object evaluate(String script) { return null; } }
JAVA
javac --release 8 -d "$fixture_temp/signatures" $(find "$fixture_temp/stubs" -name '*.java')
python3 - "$fixture_temp/SecurityDeflateData.java" <<'PYDATA'
import sys, zlib
from pathlib import Path
payload = zlib.compress(bytes(9 * 1024 * 1024))
values = ','.join(str(v if v < 128 else v - 256) for v in payload)
Path(sys.argv[1]).write_text('package app.cloudstream; final class SecurityDeflateData { static final byte[] DATA = {' + values + '}; }')
PYDATA
javac --release 8 -classpath "$fixture_temp/signatures" -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/SecurityFixture.java" "$fixture_temp/SecurityDeflateData.java"
"$fixture_d8" --release --min-api 26 --output "$fixture_temp/dex" "$fixture_temp/compiled/app/cloudstream/"*.class
python3 - "$fixture_temp/dex/classes.dex" "$fixture_root/Tests/Fixtures" <<'PY'
import json, sys, zipfile
from pathlib import Path
dex = Path(sys.argv[1]).read_bytes()
for attack in ['JSLoop', 'JSMemory', 'Engines', 'Sleep', 'Array', 'Buffer', 'Heap', 'File', 'Environment', 'Process', 'Deflate', 'Builder', 'Output', 'Integer', 'Decimal']:
    manifest = dict(name='Hostile ' + attack, version=1, requiresResources=False,
                    pluginClassName='app.cloudstream.SecurityFixture$' + attack + 'Plugin')
    with zipfile.ZipFile(Path(sys.argv[2]) / ('hostile-' + attack.lower() + '.cs3'), 'w', zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(zipfile.ZipInfo('manifest.json'), json.dumps(manifest), zipfile.ZIP_DEFLATED)
        archive.writestr(zipfile.ZipInfo('classes.dex'), dex, zipfile.ZIP_DEFLATED)
manifest = dict(name='Hostile archive', version=1, requiresResources=False,
                pluginClassName='app.cloudstream.SecurityFixture$ArrayPlugin')
with zipfile.ZipFile(Path(sys.argv[2]) / 'hostile-archive.cs3', 'w', zipfile.ZIP_DEFLATED) as archive:
    archive.writestr(zipfile.ZipInfo('manifest.json'), json.dumps(manifest), zipfile.ZIP_DEFLATED)
    archive.writestr(zipfile.ZipInfo('classes.dex'), dex, zipfile.ZIP_DEFLATED)
    resource = zipfile.ZipInfo('expanded-bomb.bin')
    resource.compress_type = zipfile.ZIP_DEFLATED
    with archive.open(resource, 'w') as entry:
        for _ in range(129 * 16):
            entry.write(bytes(65536))
PY
