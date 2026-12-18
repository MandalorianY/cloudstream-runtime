# Source records for bundled artifacts

Keep this directory, the [register](../distribution.json) and the original
notices together. The following checks were performed on 2026-12-17.
Matching a conversion does not establish a reproducible build from source.

Run `make sdk-build` to fetch the checksum-pinned upstream JARs and convert
them locally with the recorded D8 versions. The build reuses a complete verified
SDK and refuses any generated DEX that differs from the checked-in inventory.
It does not download compiled DEX or use binaries from this repository's history.

## Cloudstream SDK

The upstream pre-release tag resolved to
[744105c](https://github.com/recloudstream/cloudstream/tree/744105c80e0cb7069ccffce52300fafaa33ddd3e).
The [release workflow](https://github.com/recloudstream/cloudstream/blob/744105c80e0cb7069ccffce52300fafaa33ddd3e/.github/workflows/prerelease.yml)
uses JDK 17 and the Gradle wrapper. The relevant SDK task is
`./gradlew makeJar`; the release workflow also assembles the signed app.
For the conversion use the official `app/build/classes.jar` release artifact,
not an arbitrary debug JAR. [Asset 892616995](https://api.github.com/repos/recloudstream/cloudstream/releases/assets/892616995)
and the local input matched the [recorded digest](../Adapters/Cloudstream/SDK/cloudstream-release.json).
The tag and pre-release download can move. The build fetches the pinned asset ID,
not the tag URL, and validates its recorded digest.

## NiceHttp

[Tag 0.4.18](https://github.com/Blatzar/NiceHttp/tree/f1dee9dfc5b86a24c65bf8c6e8403d336341dd3e)
and the [JitPack build record](https://jitpack.io/api/builds/com.github.Blatzar/NiceHttp/0.4.18)
identify the same revision. Use JDK 17 and `./gradlew :library:jar` at that
revision. For conversion, the [published JAR](https://jitpack.io/com/github/Blatzar/NiceHttp/0.4.18/NiceHttp-0.4.18.jar)
and local Gradle input both matched [libraries.json](../Adapters/Cloudstream/SDK/libraries.json).

## Verify both DEX conversions

From the runtime root, set `JARS` to a directory with both original JARs.
The commands use Android Build Tools 37.0.0, leave the checkout untouched and
stop on an input or output mismatch. Both comparisons passed locally.

```sh
set -eu
out=$(mktemp -d)
printf '%s  %s\n' f594708e11613dd541d74512640f3d9273217ddef949b64050e4307c2489f389 "$JARS/classes.jar" \
  bd34e3598f3e8bb2fce8cb4c72f6407740b164a0e4a31c0b0268034847b7d816 "$JARS/NiceHttp-0.4.18.jar" | shasum -a 256 -c -
convert() {
  mkdir "$out/$1"
  "$ANDROID_HOME/build-tools/37.0.0/d8" --release --min-api 26 --output "$out/$1" "$JARS/$2"
  cmp "$out/$1/classes.dex" "Resources/Cloudstream/$1.dex"
}
convert cloudstream classes.jar
convert nicehttp NiceHttp-0.4.18.jar
```
