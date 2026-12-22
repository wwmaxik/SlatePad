#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
sdk=${ANDROID_HOME:-$HOME/android-sdk}
tools=$sdk/build-tools/34.0.0
jar=$sdk/platforms/android-35/android.jar
out=$PWD/target/panel
mkdir -p "$out/classes"
rm -f "$out"/classes/io/slatepad/panel/Panel*.class
javac -g:none --release 8 -cp "$jar" -d "$out/classes" panel/Panel.java
"$tools/d8" --lib "$jar" --min-api 27 --output "$out" "$out"/classes/io/slatepad/panel/*.class
"$tools/aapt" package -f -M panel/AndroidManifest.xml -I "$jar" -F "$out/base.apk"
cd "$out"
zip -q base.apk classes.dex
"$tools/zipalign" -f 4 base.apk aligned.apk
if [[ ! -f debug.keystore ]]; then
    keytool -genkeypair -keystore debug.keystore -alias slatepad -storepass android -keypass android \
        -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=SlatePad local debug'
fi
"$tools/apksigner" sign --ks debug.keystore --ks-pass pass:android --out SlatePad.apk aligned.apk
"$tools/apksigner" verify SlatePad.apk
