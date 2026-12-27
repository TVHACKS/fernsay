#!/bin/bash
# Checks the code on the JVM, then builds and signs ../dist/fernsay.apk and, for Google Play, ../dist/fernsay.aab. Needs the Android SDK and JDK 21. No Gradle.
set -euo pipefail
cd "$(dirname "$0")"
R=$HOME/redownload/fernsay/android; S=$HOME/Android/Sdk; B=$S/build-tools/35.0.0; P=$S/platforms/android-36/android.jar
W=$R/build # kept between builds and overwritten
L=$HOME/redownload/fernsay/toolchain/llvm-mingw/bin # from setup-windows-toolchain.sh
export JAVA_HOME=$HOME/.local/opt/t3-android-jdk-21 PATH=$HOME/.local/opt/t3-android-jdk-21/bin:$PATH
get() { # file, address, SHA-256
  [ -f "$R/$1" ] || curl -sfL -o "$R/$1" "$2"
  echo "$3  $R/$1" | sha256sum -c --quiet -
}
rm -rf "$W"/{llama,npu,apk/lib}
mkdir -p "$W"/{test,llama,npu/stub,gen,classes} "$W"/apk/{assets,lib/arm64-v8a}
get sherpa.aar https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/sherpa-onnx-2.0.4.aar 1a0408dd0b315e20c2f7a340476c56e5581e923f44e0dc38e9f7750640905efc
# Both must be the same version: the second only gives the part for the NPU.
get llama-b13565.tgz https://github.com/ggml-org/llama.cpp/releases/download/b13565/llama-b13565-bin-android-arm64.tar.gz c5b4dd717e9f504e5d95765fae52079a48da7a6a26e993c911cc6e2245977642
get npu-b13565.tgz https://github.com/ggml-org/llama.cpp/releases/download/b13565/llama-b13565-bin-android-arm64-snapdragon.tar.gz db61459a16782f7506110a4cafd8b1cf521a73bd392d887aac4609b1172d06c1
get kotlin.jar https://repo1.maven.org/maven2/org/jetbrains/kotlin/kotlin-stdlib/2.0.21/kotlin-stdlib-2.0.21.jar f31cc53f105a7e48c093683bbd5437561d1233920513774b470805641bedbc09
get json.jar https://repo1.maven.org/maven2/org/json/json/20240303/json-20240303.jar 3cf6cd6892e32e2b4c1c39e0f52f5248a2f5b37646fdfbb79a66b46b618414ed
get bundletool.jar https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29

# json.jar comes before android.jar, whose own JSON classes are empty stubs.
javac -d "$W/test" -cp "$R/json.jar:$P" src/app/fernsay/{Config,Net,Tidy,Rules,Sounds,Store,Look,Ahead,Learn,Letters,Recorder}.java test/Checks.java
java -ea -cp "$R/json.jar:$W/test:$P" app.fernsay.Checks ../server/prompt.json ../shared/words.txt ../shared/{dictionary-cases,learn-cases,settings,undo-cases,rule-cases,guard-cases}.json

unzip -qo "$R/sherpa.aar" classes.jar 'jni/arm64-v8a/*' -d "$W"
cp "$W"/jni/arm64-v8a/lib{onnxruntime,sherpa-onnx-jni}.so "$W/apk/lib/arm64-v8a/"
tar -xzf "$R/llama-b13565.tgz" -C "$W/llama" --strip-components=1
cp "$W"/llama/lib{ggml*,llama,llama-common,llama-server-impl,mtmd}.so "$W/apk/lib/arm64-v8a/"
# Android only unpacks files named lib*.so, and only runs programs from that folder.
cp "$W/llama/llama-server" "$W/apk/lib/arm64-v8a/libllama-server.so"
# The part for the NPU goes in under another name, behind the small library from shared/npu.c, which says why.
tar -xzf "$R/npu-b13565.tgz" -C "$W/npu" --strip-components=2 --wildcards '*/lib/libggml-hexagon.so' '*/lib/libggml-htp-v*.so'
mv "$W/npu/libggml-hexagon.so" "$W/apk/lib/arm64-v8a/libfernsay-npu.so"
android() { "$L/clang" --target=aarch64-linux-android33 -O2 -nostdlib -shared -fPIC -fuse-ld=lld -Wl,-z,max-page-size=16384 "$@"; }
echo 'void *ggml_backend_hexagon_reg(void) { return 0; }' > "$W/npu/stub/stub.c"
android -Wl,-soname,libfernsay-npu.so "$W/npu/stub/stub.c" -o "$W/npu/stub/libfernsay-npu.so"
android -Wl,-soname,libfernsay-bridge.so ../shared/npu.c -L"$W/npu/stub" -lfernsay-npu -o "$W/apk/lib/arm64-v8a/libggml-hexagon.so"
# The debug data in these files is most of their size.
"$L/llvm-strip" --strip-unneeded "$W"/apk/lib/arm64-v8a/*.so
cp "$W"/npu/libggml-htp-v*.so "$W/apk/lib/arm64-v8a/" # programs for the NPU itself, left as they are
cp ../server/prompt.json ../shared/{words.txt,window.html,settings.json,models.json,apps.json} ../{THIRD_PARTY,PRIVACY}.md "$W/apk/assets/"

"$B/aapt2" compile --dir res -o "$W/res.zip"
M=AndroidManifest.xml J=$(ls src/app/fernsay/*.java)
if [ -z "${TIMING:-}" ]; then sed /.Timing/d $M > "$W/AndroidManifest.xml"; M=$W/AndroidManifest.xml J=$(grep -v Timing <<< "$J"); fi
"$B/aapt2" link -o "$W/base.apk" -I "$P" --manifest "$M" --java "$W/gen" "$W/res.zip"
rm -f "$W"/classes/app/fernsay/*.class
javac -Xlint:deprecation -d "$W/classes" -cp "$P:$W/classes.jar:$R/kotlin.jar" --release 17 $J "$W"/gen/app/fernsay/R.java
"$B/d8" --release --min-api 33 --lib "$P" --output "$W/apk" "$W"/classes/app/fernsay/*.class "$W/classes.jar" "$R/kotlin.jar"
jar uMf "$W/base.apk" -C "$W/apk" .
"$B/zipalign" -f -P 16 4 "$W/base.apk" "$W/aligned.apk"

K=$HOME/.config/fernsay
if [ ! -f "$K/app.jks" ]; then
  (umask 077; head -c 24 /dev/urandom | base64 > "$K/app.pass"
  keytool -genkeypair -keystore "$K/app.jks" -storepass:file "$K/app.pass" -alias fernsay -keyalg RSA -keysize 3072 -validity 10000 -dname CN=Fernsay 2>/dev/null)
fi
mkdir -p ../dist
"$B/apksigner" sign --ks "$K/app.jks" --ks-pass "file:$K/app.pass" --v4-signing-enabled false --out ../dist/fernsay.apk "$W/aligned.apk"

# The same app as a bundle, from which Google Play makes the downloads. The libraries must stay files: Android has to run libllama-server.so.
if [ -z "${TIMING:-}" ]; then
  rm -rf "$W/bundle" ../dist/fernsay.aab; mkdir -p "$W"/bundle/{manifest,dex}
  "$B/aapt2" link --proto-format -o "$W/proto.apk" -I "$P" --manifest "$M" "$W/res.zip"
  unzip -qo "$W/proto.apk" -d "$W/bundle"; mv "$W/bundle/AndroidManifest.xml" "$W/bundle/manifest/"
  cp "$W"/apk/*.dex "$W/bundle/dex/"; cp -r "$W/apk/lib" "$W/apk/assets" "$W/bundle/"
  jar cMf "$W/base.zip" -C "$W/bundle" .
  echo '{"optimizations": {"uncompressNativeLibraries": {"enabled": false}}}' > "$W/bundle.json"
  java -jar "$R/bundletool.jar" build-bundle --modules="$W/base.zip" --config="$W/bundle.json" --output=../dist/fernsay.aab
  jarsigner -keystore "$K/app.jks" -storepass:file "$K/app.pass" -sigalg SHA256withRSA -digestalg SHA-256 ../dist/fernsay.aab fernsay > /dev/null
fi
ls -la ../dist/fernsay.a*
