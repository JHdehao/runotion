#!/usr/bin/env bash
# Build a standalone signed Android ARM64 APK for Runotion without Gradle.
# Requires Android SDK (build-tools >= 35, android-35 platform), Android NDK, JDK 17+, kotlinc, and rustup target aarch64-linux-android.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

ABI="${1:-arm64-v8a}"
OUT_APK="${2:-$ROOT/runotion-android-arm64.apk}"
MIN_API=26
TARGET="aarch64-linux-android"
NDK_PREFIX="aarch64-linux-android"

ANDROID_SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$ANDROID_SDK" || ! -d "$ANDROID_SDK" ]]; then
  echo "ERROR: ANDROID_HOME / ANDROID_SDK_ROOT not found" >&2
  exit 1
fi

NDK_ROOT="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-$(ls -d "$ANDROID_SDK"/ndk/* 2>/dev/null | sort -V | tail -n 1 || true)}}"
if [[ -z "$NDK_ROOT" || ! -d "$NDK_ROOT" ]]; then
  echo "ERROR: Android NDK not found under $ANDROID_SDK/ndk" >&2
  exit 1
fi

HOST_TAG="$(ls "$NDK_ROOT/toolchains/llvm/prebuilt" | head -n 1)"
NDK_BIN="$NDK_ROOT/toolchains/llvm/prebuilt/$HOST_TAG/bin"
CC_PATH="$NDK_BIN/${NDK_PREFIX}${MIN_API}-clang"
AR_PATH="$NDK_BIN/llvm-ar"
STRIP_PATH="$NDK_BIN/llvm-strip"

BUILD_TOOLS="$(ls -d "$ANDROID_SDK"/build-tools/* 2>/dev/null | sort -V | tail -n 1 || true)"
ANDROID_JAR="$(ls "$ANDROID_SDK"/platforms/android-*/android.jar 2>/dev/null | sort -V | tail -n 1 || true)"
if [[ -z "$BUILD_TOOLS" || ! -x "$BUILD_TOOLS/aapt2" || -z "$ANDROID_JAR" ]]; then
  echo "ERROR: Android build-tools or android.jar missing (BUILD_TOOLS=$BUILD_TOOLS, ANDROID_JAR=$ANDROID_JAR)" >&2
  exit 1
fi

echo "==> [1/5] Building librunotion_app.so ($TARGET, release)"
export CC_aarch64_linux_android="$CC_PATH"
export AR_aarch64_linux_android="$AR_PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_PATH"
cargo build --release -p runotion-app --lib --target "$TARGET"

TARGET_DIR="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
SO_PATH="$TARGET_DIR/$TARGET/release/librunotion_app.so"
if [[ ! -f "$SO_PATH" ]]; then
  echo "ERROR: missing $SO_PATH" >&2
  exit 1
fi

echo "==> [2/5] Locating Rune Kotlin host sources"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
RUNE_KT_DIR="$(find "$CARGO_HOME_DIR/git/checkouts" -path "*/crates/rune/android/src/main/java/dev/rune" -type d 2>/dev/null | head -n 1 || true)"
if [[ -z "$RUNE_KT_DIR" ]]; then
  echo "ERROR: could not find Rune Kotlin host under $CARGO_HOME_DIR/git/checkouts" >&2
  exit 1
fi

WORK="$TARGET_DIR/android-apk-stage"
rm -rf "$WORK"
mkdir -p "$WORK/res/mipmap-xxxhdpi" "$WORK/res/mipmap-xxhdpi" "$WORK/res/mipmap-xhdpi" "$WORK/compiled" "$WORK/dex" "$WORK/apk/lib/$ABI"

echo "==> [3/5] Generating launcher icons and linking AndroidManifest.xml"
python3 - "$ROOT/crates/runotion-app/assets/AppIcon-1024.png" "$WORK/res" <<'PY'
from PIL import Image
import pathlib, sys
src = Image.open(sys.argv[1]).convert("RGBA")
res = pathlib.Path(sys.argv[2])
for d, sz in [("mipmap-xhdpi", 96), ("mipmap-xxhdpi", 144), ("mipmap-xxxhdpi", 192)]:
    src.resize((sz, sz), Image.Resampling.LANCZOS).save(res / d / "ic_launcher.png", "PNG", optimize=True)
PY

"$BUILD_TOOLS/aapt2" compile --dir "$WORK/res" -o "$WORK/res.zip"
"$BUILD_TOOLS/aapt2" link \
  -I "$ANDROID_JAR" \
  --manifest "$ROOT/crates/runotion-app/AndroidManifest.xml" \
  -o "$WORK/unaligned.apk" \
  "$WORK/res.zip"

echo "==> [4/5] Compiling Rune Kotlin host and dexing"
kotlinc -cp "$ANDROID_JAR" -jvm-target 11 -d "$WORK/classes.jar" "$RUNE_KT_DIR"/*.kt
KOTLINC_BIN="$(command -v kotlinc)"
KOTLIN_HOME="$(cd "$(dirname "$KOTLINC_BIN")/.." && pwd)"
D8_INPUTS=("$WORK/classes.jar")
for stdlib in "$KOTLIN_HOME/lib/kotlin-stdlib.jar" "$KOTLIN_HOME/libexec/lib/kotlin-stdlib.jar" "/usr/share/kotlin/lib/kotlin-stdlib.jar"; do
  if [[ -f "$stdlib" ]]; then
    D8_INPUTS+=("$stdlib")
    break
  fi
done
"$BUILD_TOOLS/d8" --lib "$ANDROID_JAR" --min-api "$MIN_API" --output "$WORK/dex" "${D8_INPUTS[@]}"

echo "==> [5/5] Packaging, aligning, and signing APK"
cp "$WORK"/dex/classes*.dex "$WORK/apk/"
if [[ -x "$STRIP_PATH" ]]; then
  "$STRIP_PATH" --strip-debug -o "$WORK/apk/lib/$ABI/librunotion_app.so" "$SO_PATH"
else
  cp "$SO_PATH" "$WORK/apk/lib/$ABI/librunotion_app.so"
fi

(
  cd "$WORK/apk"
  zip -q "$WORK/unaligned.apk" classes*.dex
  zip -q -0 "$WORK/unaligned.apk" "lib/$ABI/librunotion_app.so"
)

if "$BUILD_TOOLS/zipalign" 2>&1 | grep -Eq '(^|[[:space:]])-P([[:space:]]|<)'; then
  "$BUILD_TOOLS/zipalign" -f -P 16 4 "$WORK/unaligned.apk" "$WORK/aligned.apk"
else
  "$BUILD_TOOLS/zipalign" -f 4 "$WORK/unaligned.apk" "$WORK/aligned.apk"
fi

KEYSTORE="$WORK/release-selfsigned.keystore"
keytool -genkeypair -noprompt \
  -keystore "$KEYSTORE" \
  -storepass runotion -keypass runotion \
  -alias runotion \
  -keyalg RSA -keysize 2048 -validity 10000 \
  -dname "CN=Runotion Open Source,O=Runotion,C=SG" >/dev/null 2>&1

"$BUILD_TOOLS/apksigner" sign \
  --ks "$KEYSTORE" \
  --ks-pass pass:runotion --key-pass pass:runotion \
  --out "$OUT_APK" "$WORK/aligned.apk"

ls -lh "$OUT_APK"
