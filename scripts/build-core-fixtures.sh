#!/bin/bash
set -euo pipefail
fixture_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_tool=build-tools/37.0.0/d8
fixture_d8="$(python3 -B "$fixture_root/scripts/android_sdk.py" "$fixture_tool")/$fixture_tool"
fixture_temp="$(mktemp -d)"
trap 'rm -rf "$fixture_temp"' EXIT
mkdir -p "$fixture_temp/compiled" "$fixture_temp/main" "$fixture_temp/secondary" "$fixture_temp/primitive"
annotation_dir="$fixture_temp/stubs/com/fasterxml/jackson/annotation"
mkdir -p "$annotation_dir"
# Compile the original fixture against the external annotation's signature only.
cat >"$annotation_dir/JsonProperty.java" <<'JAVA'
package com.fasterxml.jackson.annotation;
@java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)
@java.lang.annotation.Target(java.lang.annotation.ElementType.METHOD)
public @interface JsonProperty { String value(); }
JAVA
javac --release 8 -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/RuntimeFixture.java" "$fixture_root/Tests/Sources/Multidex/"*.java "$annotation_dir/JsonProperty.java"
"$fixture_d8" --release --min-api 26 --output "$fixture_temp/primitive" "$fixture_temp/compiled/app/cloudstream/RuntimeFixture"*.class
"$fixture_d8" --release --min-api 26 --classpath "$fixture_temp/compiled" --output "$fixture_temp/main" "$fixture_temp/compiled/m2/Base.class" "$fixture_temp/compiled/m2/Main.class"
"$fixture_d8" --release --min-api 26 --classpath "$fixture_temp/compiled" --output "$fixture_temp/secondary" "$fixture_temp/compiled/m2/Helper.class"
mkdir -p "$fixture_temp/annotations"
javac --release 8 -d "$fixture_temp/compiled" "$fixture_root/Tests/Sources/DeclaredAnnotationFixture.java"
"$fixture_d8" --release --min-api 26 --output "$fixture_temp/annotations" "$fixture_temp/compiled/app/cloudstream/DeclaredAnnotationFixture"*.class
cp "$fixture_temp/annotations/classes.dex" "$fixture_root/Tests/Fixtures/declared-annotation.dex"
python3 - "$fixture_temp" "$fixture_root/Tests/Fixtures" <<'PY'
from pathlib import Path
import shutil
import sys
import zipfile
temporary, output = map(Path, sys.argv[1:])
shutil.copyfile(temporary / 'primitive/classes.dex', output / 'runtime-fixture.dex')
with zipfile.ZipFile(output / 'runtime-multidex.apk', 'w', zipfile.ZIP_DEFLATED) as archive:
    for name, source in [('classes.dex', 'main'), ('classes2.dex', 'secondary')]:
        entry = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
        entry.compress_type = zipfile.ZIP_DEFLATED
        archive.writestr(entry, (temporary / source / 'classes.dex').read_bytes())
PY
