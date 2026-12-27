#!/usr/bin/env bash
# Build a standalone signed Android ARM64 APK for Runotion without Gradle.
# Requires Android SDK (build-tools >= 35, android-35 platform), Android NDK, JDK 17+, kotlinc, and rustup target aarch64-linux-android.
# Usage: bash scripts/build-apk.sh [arm64-v8a] [output.apk]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

ABI="${1:-arm64-v8a}"
if [[ "$ABI" != "arm64-v8a" ]]; then
  echo "ERROR: only arm64-v8a is supported (got '$ABI'); usage: bash scripts/build-apk.sh [arm64-v8a] [output.apk]" >&2
  exit 1
fi
OUT_APK="${2:-$ROOT/runotion-android-arm64.apk}"
APP_ID="${RUNOTION_APPLICATION_ID:-dev.runotion.app}"
if [[ ! "$APP_ID" =~ ^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$ ]]; then
  echo "ERROR: invalid RUNOTION_APPLICATION_ID '$APP_ID'" >&2
  exit 2
fi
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

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) DEFAULT_HOST_TAG="linux-x86_64" ;;
  Linux-aarch64|Linux-arm64) DEFAULT_HOST_TAG="linux-aarch64" ;;
  Darwin-x86_64) DEFAULT_HOST_TAG="darwin-x86_64" ;;
  Darwin-arm64) DEFAULT_HOST_TAG="darwin-arm64" ;;
  *)
    echo "ERROR: unsupported host $(uname -s)-$(uname -m) for Android NDK prebuilt toolchain" >&2
    exit 1 ;;
esac
HOST_TAG="${ANDROID_NDK_HOST_TAG:-$DEFAULT_HOST_TAG}"
NDK_PREBUILT="$NDK_ROOT/toolchains/llvm/prebuilt/$HOST_TAG"
if [[ ! -d "$NDK_PREBUILT" ]]; then
  echo "ERROR: Android NDK prebuilt '$HOST_TAG' not found under $NDK_ROOT/toolchains/llvm/prebuilt" >&2
  echo "       available: $(ls "$NDK_ROOT/toolchains/llvm/prebuilt" 2>/dev/null | tr '\n' ' ')" >&2
  exit 1
fi
NDK_BIN="$NDK_PREBUILT/bin"
CC_PATH="$NDK_BIN/${NDK_PREFIX}${MIN_API}-clang"
AR_PATH="$NDK_BIN/llvm-ar"
STRIP_PATH="$NDK_BIN/llvm-strip"
if [[ ! -x "$CC_PATH" || ! -x "$AR_PATH" ]]; then
  echo "ERROR: Android NDK toolchain binaries missing or not executable: $CC_PATH / $AR_PATH" >&2
  exit 1
fi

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
# NDK r27 及更早版本默认仍按 4 KB 页对齐 ELF LOAD 段，仅靠 zipalign 不足以保证 16 KB 页设备运行
NDK_MAJOR=""
if [[ -f "$NDK_ROOT/source.properties" ]]; then
  NDK_MAJOR="$(sed -n 's/^Pkg\.Revision[[:space:]]*=[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$NDK_ROOT/source.properties" | head -n 1 || true)"
fi
if [[ -z "$NDK_MAJOR" && "$(basename "$NDK_ROOT")" =~ ^([0-9]+) ]]; then
  NDK_MAJOR="${BASH_REMATCH[1]}"
fi
if [[ "$NDK_MAJOR" =~ ^[0-9]+$ ]] && (( NDK_MAJOR <= 27 )); then
  echo "==> NDK r${NDK_MAJOR}: 启用 16 KB ELF 段对齐链接参数"
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:+${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS} }-C link-arg=-Wl,-z,max-page-size=16384"
fi
cargo build --release -p runotion-app --lib --target "$TARGET"

TARGET_DIR="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
SO_PATH="$TARGET_DIR/$TARGET/release/librunotion_app.so"
if [[ ! -f "$SO_PATH" ]]; then
  echo "ERROR: missing $SO_PATH" >&2
  exit 1
fi

echo "==> [2/5] Locating Rune Kotlin host sources"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
RUNE_REV="$(python3 - <<'PY'
import re
from pathlib import Path
text = Path("Cargo.lock").read_text(encoding="utf-8")
m = re.search(
    r'^name = "rune"\nversion = "[^"]+"\nsource = "git\+[^"]*#([0-9a-f]{7,40})"',
    text,
    re.M,
)
print(m.group(1) if m else "")
PY
)"
if [[ -z "$RUNE_REV" ]]; then
  echo "ERROR: 无法从 Cargo.lock 解析 rune 的固定 git rev" >&2
  exit 1
fi
RUNE_KT_MATCHES=()
while IFS= read -r path; do
  [[ -z "$path" ]] && continue
  rel="${path#"$CARGO_HOME_DIR/git/checkouts/"}"
  rest="${rel#*/}"
  checkout_rev="${rest%%/*}"
  if [[ ${#checkout_rev} -ge 7 && ( "$RUNE_REV" == "$checkout_rev"* || "$checkout_rev" == "$RUNE_REV"* ) ]]; then
    RUNE_KT_MATCHES+=("$path")
  fi
done < <(find "$CARGO_HOME_DIR/git/checkouts" -type d -path "*/crates/rune/android/src/main/java/dev/rune" 2>/dev/null || true)
if [[ ${#RUNE_KT_MATCHES[@]} -eq 0 ]]; then
  echo "ERROR: 未在 $CARGO_HOME_DIR/git/checkouts 找到 Cargo.lock 锁定的 rune rev $RUNE_REV（请先运行 cargo fetch）" >&2
  exit 1
fi
if [[ ${#RUNE_KT_MATCHES[@]} -gt 1 ]]; then
  echo "ERROR: rune rev $RUNE_REV 匹配到多个 checkout：" >&2
  printf '  - %s\n' "${RUNE_KT_MATCHES[@]}" >&2
  exit 1
fi
RUNE_KT_DIR="${RUNE_KT_MATCHES[0]}"
if [[ ! -d "$RUNE_KT_DIR" ]]; then
  echo "ERROR: could not find Rune Kotlin host under $CARGO_HOME_DIR/git/checkouts" >&2
  exit 1
fi

WORK="$TARGET_DIR/android-apk-stage"
rm -rf "$WORK"
mkdir -p "$WORK/res/mipmap-xxxhdpi" "$WORK/res/mipmap-xxhdpi" "$WORK/res/mipmap-xhdpi" "$WORK/res/xml" "$WORK/compiled" "$WORK/dex" "$WORK/apk/lib/$ABI"
cp "$ROOT/crates/runotion-app/res/xml/network_security_config.xml" "$WORK/res/xml/network_security_config.xml"
# 独立 aapt2 构建不走 AGP manifest merger：在此替换 ${applicationId} 占位符并同步 package。
sed \
  -e "s/\${applicationId}/${APP_ID}/g" \
  -e "s/package=\"dev.runotion.app\"/package=\"${APP_ID}\"/" \
  "$ROOT/crates/runotion-app/AndroidManifest.xml" > "$WORK/AndroidManifest.xml"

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
  --manifest "$WORK/AndroidManifest.xml" \
  -o "$WORK/unaligned.apk" \
  "$WORK/res.zip"

echo "==> [4/5] Compiling Rune Kotlin host and dexing"
if ! command -v kotlinc >/dev/null 2>&1; then
  echo "ERROR: kotlinc not found" >&2
  exit 1
fi
KT_SOURCES=()
while IFS= read -r kt_file; do
  if [[ -n "$kt_file" ]]; then
    KT_SOURCES+=("$kt_file")
  fi
done < <(find "$RUNE_KT_DIR" -type f -name '*.kt' | sort)
if [[ ${#KT_SOURCES[@]} -eq 0 ]]; then
  echo "ERROR: no Kotlin sources found under $RUNE_KT_DIR" >&2
  exit 1
fi
kotlinc -cp "$ANDROID_JAR" -jvm-target 11 -d "$WORK/classes.jar" "${KT_SOURCES[@]}"
KOTLINC_BIN="$(command -v kotlinc)"
KOTLIN_HOME="$(cd "$(dirname "$KOTLINC_BIN")/.." && pwd)"
D8_INPUTS=("$WORK/classes.jar")
STDLIB_FOUND=0
for stdlib in \
  "$KOTLIN_HOME/lib/kotlin-stdlib.jar" \
  "$KOTLIN_HOME/libexec/lib/kotlin-stdlib.jar" \
  "/usr/share/kotlin/lib/kotlin-stdlib.jar" \
  "/snap/kotlin/current/lib/kotlin-stdlib.jar" \
  "$HOME/.sdkman/candidates/kotlin/current/lib/kotlin-stdlib.jar"; do
  if [[ -f "$stdlib" ]]; then
    D8_INPUTS+=("$stdlib")
    STDLIB_FOUND=1
    break
  fi
done
if [[ $STDLIB_FOUND -eq 0 ]]; then
  echo "ERROR: kotlin-stdlib.jar not found under $KOTLIN_HOME (searched lib/, libexec/lib/, /usr/share/kotlin, /snap/kotlin, sdkman)" >&2
  exit 1
fi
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

# zipalign 无参数调用会以非零状态打印用法；pipefail 下需 || true 才能让 grep 正确判定支持 -P
if ("$BUILD_TOOLS/zipalign" 2>&1 || true) | grep -Eq '(^|[[:space:]])-P([[:space:]]|<)'; then
  "$BUILD_TOOLS/zipalign" -f -P 16 4 "$WORK/unaligned.apk" "$WORK/aligned.apk"
else
  "$BUILD_TOOLS/zipalign" -f 4 "$WORK/unaligned.apk" "$WORK/aligned.apk"
fi

# 持久化签名密钥（位于固定用户目录而非每次删除的 WORK），避免升级安装时报
# INSTALL_FAILED_UPDATE_INCOMPATIBLE；密码经环境变量传给 keytool/apksigner，不出现在 ps 参数中。
KEYSTORE_DIR="${RUNOTION_KEYSTORE_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/runotion}"
KEYSTORE="$KEYSTORE_DIR/release-selfsigned.keystore"
KEY_PASS_FILE="$KEYSTORE_DIR/release-selfsigned.pass"
mkdir -p "$KEYSTORE_DIR"
chmod 700 "$KEYSTORE_DIR"
# 串行化密码与密钥对的首次创建，避免并发构建产生不匹配的半成品状态
if command -v flock >/dev/null 2>&1; then
  exec 9>"$KEYSTORE_DIR/.release-keystore.lock"
  flock 9
else
  KEYSTORE_LOCK_DIR="$KEYSTORE_DIR/.release-keystore.lockdir"
  LOCK_TRIES=0
  until mkdir "$KEYSTORE_LOCK_DIR" 2>/dev/null; do
    LOCK_TRIES=$((LOCK_TRIES + 1))
    if (( LOCK_TRIES > 120 )); then
      echo "ERROR: 等待 keystore 锁超时：$KEYSTORE_LOCK_DIR" >&2
      exit 1
    fi
    sleep 0.5
  done
  trap 'rmdir "$KEYSTORE_LOCK_DIR" 2>/dev/null || true' EXIT
fi
if [[ -z "${RUNOTION_KEYSTORE_PASSWORD:-}" ]]; then
  if [[ -f "$KEY_PASS_FILE" ]]; then
    RUNOTION_KEYSTORE_PASSWORD="$(<"$KEY_PASS_FILE")"
  elif [[ -f "$KEYSTORE" ]]; then
    echo "ERROR: keystore 已存在 ($KEYSTORE) 但未设置 RUNOTION_KEYSTORE_PASSWORD 且缺少密码文件 $KEY_PASS_FILE" >&2
    exit 1
  else
    RUNOTION_KEYSTORE_PASSWORD="$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
    (umask 077; printf '%s' "$RUNOTION_KEYSTORE_PASSWORD" >"$KEY_PASS_FILE")
  fi
fi
if [[ -f "$KEY_PASS_FILE" ]]; then
  chmod 600 "$KEY_PASS_FILE"
fi
export RUNOTION_KEYSTORE_PASSWORD
if [[ ! -f "$KEYSTORE" ]]; then
  (umask 077; keytool -genkeypair -noprompt \
    -keystore "$KEYSTORE" \
    -storepass:env RUNOTION_KEYSTORE_PASSWORD \
    -keypass:env RUNOTION_KEYSTORE_PASSWORD \
    -alias runotion \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Runotion Open Source,O=Runotion,C=SG" >/dev/null 2>&1)
fi
if [[ -f "$KEYSTORE" ]]; then
  chmod 600 "$KEYSTORE"
fi

"$BUILD_TOOLS/apksigner" sign \
  --ks "$KEYSTORE" \
  --ks-pass env:RUNOTION_KEYSTORE_PASSWORD \
  --key-pass env:RUNOTION_KEYSTORE_PASSWORD \
  --out "$OUT_APK" "$WORK/aligned.apk"

ls -lh "$OUT_APK"
