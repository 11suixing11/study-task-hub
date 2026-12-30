#!/bin/sh
# Build only. Run explicitly on an isolated emulator; never on user data.
set -eu
root="$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"
out="$(mktemp -d "${CARGO_TARGET_DIR:-/tmp/study-target-android}/apk/tests.XXXXXXXX")"
bt="${ANDROID_BUILD_TOOLS:?set Android build tools directory}"
android="${ANDROID_JAR:?set API 35 android.jar}"
key="${CARGO_TARGET_DIR:-/tmp/study-target-android}/apk/local-test.p12"
export HUB_TEST_PASSWORD=android
mkdir "$out/classes"
javac --release 17 -encoding UTF-8 -classpath "$android" -d "$out/classes" "$root/packaging/rust-android/tests/BridgeSmoke.java"
java -cp "$bt/lib/d8.jar" com.android.tools.r8.D8 --min-api 28 --lib "$android" --output "$out" "$out"/classes/io/github/studytaskhub/rust/tests/*.class
"$bt/aapt2" link -I "$android" --manifest "$root/packaging/rust-android/tests/AndroidManifest.xml" -o "$out/test.apk"
(cd "$out" && jar uf test.apk classes.dex)
"$bt/zipalign" -f 4 "$out/test.apk" "$out/aligned.apk"
java -jar "$bt/lib/apksigner.jar" sign --ks "$key" --ks-pass env:HUB_TEST_PASSWORD --v4-signing-enabled false --out "$out/bridge-tests.apk" "$out/aligned.apk"
java -jar "$bt/lib/apksigner.jar" verify "$out/bridge-tests.apk"
cp "$out/bridge-tests.apk" "${CARGO_TARGET_DIR:-/tmp/study-target-android}/apk/bridge-tests.apk"
echo "Built separate bridge-tests.apk"
