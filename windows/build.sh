#!/bin/bash
# Tests on Linux, then builds fernsay.exe for Windows x64 and ARM64 into ../dist.
set -euo pipefail
cd "$(dirname "$0")"
R=$HOME/redownload/fernsay; T=$R/toolchain
export RUSTUP_HOME=$T/rustup CARGO_HOME=$T/cargo PATH=$T/cargo/bin:$T/llvm-mingw/bin:$PATH FERNSAY_WINLIB=$R/winlib CARGO_TARGET_DIR=$R/target
get() { # file, address, SHA-256
  [ -f "$R/npu/$1" ] || curl -sfL --create-dirs -o "$R/npu/$1" "$2"
  echo "$3  $R/npu/$1" | sha256sum -c --quiet -
}
# All of the same version of llama.cpp: the last only gives the part for Qualcomm's NPU.
L=https://github.com/ggml-org/llama.cpp/releases/download/b13565
get llama-b13565-bin-win-cpu-arm64.zip $L/llama-b13565-bin-win-cpu-arm64.zip 8935c982cbcc002b3c61d852b350726567926a9bed385bbc7a953a6a531a8eff
get llama-b13565-bin-win-cpu-x64.zip $L/llama-b13565-bin-win-cpu-x64.zip b04710b727a01a358d53fe5acc00db001967b2bc3db7b7821a4fac5e297c39ef
get geniex-bench-windows-arm64-v0.14.0.zip https://github.com/qualcomm/GenieX/releases/download/v0.14.0/geniex-bench-windows-arm64-v0.14.0.zip 84566caa7a6290253cdd9f0d4873e897262578c3b8f9899fb70698d423541564
app() { # x86_64 or aarch64, x64 or arm64
  local t=$1-pc-windows-gnullvm u=${1}_pc_windows_gnullvm D=../dist/$2
  export "CC_$u=$1-w64-mingw32-clang" "AR_$u=llvm-ar" "CARGO_TARGET_${u^^}_LINKER=$1-w64-mingw32-clang" "CARGO_TARGET_${u^^}_RUSTFLAGS=-C target-feature=+crt-static --remap-path-prefix=$HOME=/build"
  CARGO_TARGET_DIR=$R/target/$2 cargo build -q --release --target "$t"
  rm -rf "$D"; mkdir -p "$D/llama"
  cp "$R/target/$2/$t/release/fernsay.exe" "$R/winlib/sherpa-onnx-v2.0.4-win-$2-shared-MT-Release-no-tts-lib/lib/"{sherpa-onnx-c-api,onnxruntime,onnxruntime_providers_shared}.dll "$CARGO_HOME"/registry/src/*/webview2-com-sys-0.38.*/$2/WebView2Loader.dll "$D/"
  unzip -qoj "$R/npu/llama-b13565-bin-win-cpu-$2.zip" llama-server.exe llama-server-impl.dll llama.dll llama-common.dll mtmd.dll 'ggml*.dll' libomp.dll 'LICENSE*' -x ggml-rpc.dll -d "$D/llama"
}
cargo fetch -q --locked
cargo test -q & T1=$!
app x86_64 x64 & T2=$!
app aarch64 arm64 & T3=$!
for p in $T1 $T2 $T3; do wait $p; done
# The part for the NPU goes in under another name, behind the small library from shared/npu.c, which says why.
N=../dist/arm64/llama
unzip -qoj "$R/npu/geniex-bench-windows-arm64-v0.14.0.zip" '*/lib/llama_cpp/ggml-hexagon.dll' '*/lib/llama_cpp/libggml-htp*' -d "$N"
mv "$N/ggml-hexagon.dll" "$N/fernsay-npu.dll"
printf 'LIBRARY fernsay-npu.dll\nEXPORTS\nggml_backend_hexagon_reg\n' > "$R/npu/npu.def"
llvm-dlltool -m arm64 -d "$R/npu/npu.def" -l "$R/npu/libnpu.a"
aarch64-w64-mingw32-clang -O2 -shared ../shared/npu.c "$R/npu/libnpu.a" -o "$N/ggml-hexagon.dll"
llvm-objdump -p "$N/ggml-hexagon.dll" | grep fernsay-npu.dll > /dev/null
(cd ../dist && sha256sum */fernsay.exe)
