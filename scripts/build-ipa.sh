#!/usr/bin/env bash
# 本机 Linux 零 macOS 交叉编译并打包 Runotion.ipa（Darwin SDK + clang/ld64.lld + rcodesign）
# 用法：
#   bash scripts/build-ipa.sh [--release] [--out <dir>] [--bundle-id <id>] [--allow-unsigned]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

PROFILE="debug"
BUNDLE_ID="${RUNOTION_BUNDLE_ID:-dev.runotion.app}"
DISPLAY_NAME="Runotion"
APP_VERSION="0.1.1"
DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-16.0}"
OUT_DIR="${OUT_DIR:-${CARGO_TARGET_DIR:-$ROOT/target}/ios-ipa}"
SKIP_BUILD=0
ALLOW_UNSIGNED=0
ICON_SRC="$ROOT/crates/runotion-app/assets/AppIcon-1024.png"

require_value() {
  if [[ $# -lt 2 || -z "${2:-}" ]]; then
    echo "ERROR: $1 requires a non-empty value" >&2
    exit 2
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release) PROFILE="release"; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --allow-unsigned) ALLOW_UNSIGNED=1; shift ;;
    --out) require_value "$@"; OUT_DIR="$2"; shift 2 ;;
    --bundle-id) require_value "$@"; BUNDLE_ID="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

canonicalize_path() {
  python3 -c 'import os,sys; print(os.path.realpath(os.path.abspath(os.path.expanduser(sys.argv[1]))))' "$1"
}
if [[ -z "$OUT_DIR" || "$OUT_DIR" == "/" ]]; then
  echo "ERROR: --out/OUT_DIR must be a non-root directory" >&2
  exit 2
fi
OUT_DIR_ABS="$(canonicalize_path "$OUT_DIR")"
if [[ -z "$OUT_DIR_ABS" || "$OUT_DIR_ABS" == "/" ]]; then
  echo "ERROR: --out/OUT_DIR must be a non-root directory" >&2
  exit 2
fi
reject_protected_out_dir() {
  local protected_abs="$1"
  local label="$2"
  if [[ -z "$protected_abs" || "$protected_abs" == "/" ]]; then
    return 0
  fi
  if [[ "$OUT_DIR_ABS" == "$protected_abs" || "$protected_abs" == "$OUT_DIR_ABS"/* ]]; then
    echo "ERROR: --out/OUT_DIR ($OUT_DIR_ABS) 不能是 $label 或其上级目录（脚本会删除其中的 stage/ 等路径）" >&2
    exit 2
  fi
}
if [[ -n "${HOME:-}" ]]; then
  reject_protected_out_dir "$(canonicalize_path "$HOME")" "\$HOME"
fi
reject_protected_out_dir "$(canonicalize_path "$ROOT")" "仓库根目录"
OUT_DIR="$OUT_DIR_ABS"
if [[ ! "$BUNDLE_ID" =~ ^[A-Za-z0-9.-]+$ ]]; then
  echo "ERROR: invalid bundle id '$BUNDLE_ID' (expected [A-Za-z0-9.-]+)" >&2
  exit 2
fi

xml_escape() {
  python3 -c 'import sys, xml.sax.saxutils as x; sys.stdout.write(x.escape(sys.argv[1], {"\"": "&quot;", "\x27": "&apos;"}))' "$1"
}
DISPLAY_NAME_XML="$(xml_escape "$DISPLAY_NAME")"
BUNDLE_ID_XML="$(xml_escape "$BUNDLE_ID")"
APP_VERSION_XML="$(xml_escape "$APP_VERSION")"
DEPLOYMENT_TARGET_XML="$(xml_escape "$DEPLOYMENT_TARGET")"

SDKS="${SWIFT_SDKS:-$HOME/data/sdk/swift-sdks}"
SDKROOT="$(ls -d "$SDKS"/darwin.artifactbundle/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS[0-9]*.sdk 2>/dev/null | sort -V | tail -n 1 || true)"
if [[ -z "$SDKROOT" || ! -d "$SDKROOT" ]]; then
  echo "ERROR: 未找到本机 Darwin iPhoneOS SDK ($SDKS)" >&2
  exit 1
fi

LINKER_WRAPPER="$(mktemp "${TMPDIR:-/tmp}/runotion-ios-ld.XXXXXX.sh")"
trap 'rm -f "$LINKER_WRAPPER"' EXIT
cat >"$LINKER_WRAPPER" <<EOF
#!/usr/bin/env bash
exec clang -fuse-ld=lld --target=arm64-apple-ios${DEPLOYMENT_TARGET} -isysroot "${SDKROOT}" "\$@"
EOF
chmod +x "$LINKER_WRAPPER"

export SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET"
export CC_aarch64_apple_ios="clang"
export AR_aarch64_apple_ios="llvm-ar"
export CFLAGS_aarch64_apple_ios="--target=arm64-apple-ios${DEPLOYMENT_TARGET} -isysroot ${SDKROOT}"
export CARGO_TARGET_AARCH64_APPLE_IOS_LINKER="$LINKER_WRAPPER"

# 图标依赖预检：Pillow 缺失或源图非正方形时跳过图标步骤并继续产出 IPA。
ICON_READY=0
if [[ -f "$ICON_SRC" ]]; then
  if ! python3 -c 'from PIL import Image' >/dev/null 2>&1; then
    echo "WARN: 未安装 Python Pillow (PIL)，跳过图标生成（继续打包 IPA）" >&2
  else
    ICON_SIZE="$(python3 - "$ICON_SRC" <<'PY'
import sys
try:
    from PIL import Image
    w, h = Image.open(sys.argv[1]).size
    print("square" if w == h else f"{w}x{h}")
except Exception as exc:
    print(f"error:{exc}")
PY
)"
    if [[ "$ICON_SIZE" == "square" ]]; then
      ICON_READY=1
    else
      echo "WARN: 图标源文件不可用或非正方形 ($ICON_SIZE)，跳过图标生成（继续打包 IPA）" >&2
    fi
  fi
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "==> [1/4] 交叉编译 runotion-app (aarch64-apple-ios, $PROFILE, SDK: $(basename "$SDKROOT"))"
  CARGO_ARGS=(-p runotion-app --bin runotion-app --target aarch64-apple-ios)
  if [[ "$PROFILE" == "release" ]]; then
    CARGO_ARGS+=(--release)
  fi
  cargo build "${CARGO_ARGS[@]}"
else
  echo "==> [1/4] 跳过编译，复用现有产物 ($PROFILE)"
fi

TARGET_DIR="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
BIN_PATH="$TARGET_DIR/aarch64-apple-ios/$PROFILE/runotion-app"
if [[ ! -f "$BIN_PATH" || ! -s "$BIN_PATH" ]]; then
  echo "ERROR: 编译产物不存在或为空: $BIN_PATH" >&2
  exit 1
fi
BIN_FILE_INFO="$(file -b "$BIN_PATH" 2>/dev/null || true)"
if [[ "$BIN_FILE_INFO" != *"Mach-O"* || "$BIN_FILE_INFO" != *"arm64"* || "$BIN_FILE_INFO" == *"x86_64"* ]]; then
  echo "ERROR: 编译产物不是 arm64 Mach-O 可执行文件，拒绝打包: $BIN_PATH ($BIN_FILE_INFO)" >&2
  exit 1
fi
if [[ "$PROFILE" == "release" ]] && grep -aq "__DWARF" "$BIN_PATH"; then
  echo "ERROR: $PROFILE 产物包含调试信息（疑似 debug 构建），与请求的 PROFILE 不匹配: $BIN_PATH" >&2
  exit 1
fi

echo "==> [2/4] 组装 Payload/${DISPLAY_NAME}.app"
STAGE_DIR="$OUT_DIR/stage"
APP_DIR="$STAGE_DIR/Payload/${DISPLAY_NAME}.app"
rm -rf "$STAGE_DIR"
mkdir -p "$APP_DIR"

cp "$BIN_PATH" "$APP_DIR/$DISPLAY_NAME"
chmod +x "$APP_DIR/$DISPLAY_NAME"
printf 'APPL????' >"$APP_DIR/PkgInfo"

ICON_PLIST_FRAGMENT=""
if [[ -f "$ICON_SRC" && "$ICON_READY" -eq 1 ]]; then
  if python3 - "$ICON_SRC" "$APP_DIR" <<'PY'
from PIL import Image
import pathlib, sys
src = Image.open(sys.argv[1]).convert("RGB")
if src.width != src.height:
    raise SystemExit("icon source must be square")
dst = pathlib.Path(sys.argv[2])
for name, sz in [
    ("AppIcon60x60@2x.png", 120),
    ("AppIcon60x60@3x.png", 180),
    ("AppIcon76x76@2x.png", 152),
    ("AppIcon83.5x83.5@2x.png", 167),
]:
    src.resize((sz, sz), Image.Resampling.LANCZOS).save(dst / name, "PNG", optimize=True)
PY
  then
    ICON_PLIST_FRAGMENT='  <key>CFBundleIcons</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict>
      <key>CFBundleIconFiles</key>
      <array>
        <string>AppIcon60x60</string>
      </array>
    </dict>
  </dict>
  <key>CFBundleIcons~ipad</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict>
      <key>CFBundleIconFiles</key>
      <array>
        <string>AppIcon60x60</string>
        <string>AppIcon76x76</string>
        <string>AppIcon83.5x83.5</string>
      </array>
    </dict>
  </dict>'
  else
    echo "WARN: 图标生成失败，跳过图标资源（继续打包 IPA）" >&2
  fi
fi

cat >"$APP_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleDisplayName</key><string>${DISPLAY_NAME_XML}</string>
  <key>CFBundleExecutable</key><string>${DISPLAY_NAME_XML}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID_XML}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${DISPLAY_NAME_XML}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${APP_VERSION_XML}</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSRequiresIPhoneOS</key><true/>
  <key>MinimumOSVersion</key><string>${DEPLOYMENT_TARGET_XML}</string>
  <key>CADisableMinimumFrameDurationOnPhone</key><true/>
  <key>UIApplicationSupportsIndirectInputEvents</key><true/>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key><false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key><string>Default Configuration</string>
          <key>UISceneDelegateClassName</key><string>RuneIosSceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UIRequiredDeviceCapabilities</key><array><string>arm64</string><string>metal</string></array>
  <key>UILaunchScreen</key><dict/>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
  <key>UISupportedInterfaceOrientations~ipad</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationPortraitUpsideDown</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
${ICON_PLIST_FRAGMENT}
  <key>NSLocalNetworkUsageDescription</key><string>Runotion 需要访问本地或 Tailscale 网络以连接个人同步服务与本机 AI 引擎。</string>
  <key>UIFileSharingEnabled</key><true/>
  <key>LSSupportsOpeningDocumentsInPlace</key><true/>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key><true/>
  </dict>
</dict>
</plist>
PLIST

cat >"$APP_DIR/PrivacyInfo.xcprivacy" <<'PRIVACY'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>NSPrivacyTracking</key><false/>
  <key>NSPrivacyTrackingDomains</key><array/>
  <key>NSPrivacyCollectedDataTypes</key><array/>
  <key>NSPrivacyAccessedAPITypes</key>
  <array>
    <dict>
      <key>NSPrivacyAccessedAPIType</key>
      <string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
      <key>NSPrivacyAccessedAPITypeReasons</key>
      <array>
        <string>C617.1</string>
      </array>
    </dict>
    <dict>
      <key>NSPrivacyAccessedAPIType</key>
      <string>NSPrivacyAccessedAPICategoryUserDefaults</string>
      <key>NSPrivacyAccessedAPITypeReasons</key>
      <array>
        <string>CA92.1</string>
      </array>
    </dict>
    <dict>
      <key>NSPrivacyAccessedAPIType</key>
      <string>NSPrivacyAccessedAPICategoryDiskSpace</string>
      <key>NSPrivacyAccessedAPITypeReasons</key>
      <array>
        <string>E174.1</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PRIVACY

echo "==> [3/4] Ad-hoc 签名（供 SideStore / LiveContainer / rcodesign 重签安装）"
if command -v rcodesign >/dev/null 2>&1; then
  if ! rcodesign sign "$APP_DIR"; then
    if [[ "$ALLOW_UNSIGNED" -eq 1 ]]; then
      echo "WARN: rcodesign 签名失败，按 --allow-unsigned 继续打包未签名 IPA" >&2
    else
      echo "ERROR: rcodesign 签名失败；如确需未签名包请显式加 --allow-unsigned" >&2
      exit 1
    fi
  fi
elif [[ "$ALLOW_UNSIGNED" -eq 1 ]]; then
  echo "WARN: 未找到 rcodesign，按 --allow-unsigned 继续打包未签名 IPA" >&2
else
  echo "ERROR: 未找到 rcodesign，无法签名 IPA；如确需未签名包请显式加 --allow-unsigned" >&2
  exit 1
fi

echo "==> [4/4] 打包 .ipa"
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd -P)"
IPA_PATH="$OUT_DIR/${DISPLAY_NAME}-${PROFILE}.ipa"
rm -f "$IPA_PATH"
(cd "$STAGE_DIR" && zip -qr "$IPA_PATH" Payload)

file "$APP_DIR/$DISPLAY_NAME"
ls -lh "$IPA_PATH"
echo "PASS: iOS 包已生成 -> $IPA_PATH"
echo "提示：可用 SideStore / LiveContainer 或 rcodesign + pymobiledevice3 无线直装至 iPhone。"
