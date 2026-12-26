#!/usr/bin/env bash
# 本机 Linux 零 macOS 交叉编译并打包 Runotion.ipa（Darwin SDK + clang/ld64.lld + rcodesign）
# 用法：
#   bash scripts/build-ipa.sh [--release] [--out <dir>] [--bundle-id <id>]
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
ICON_SRC="$ROOT/crates/runotion-app/assets/AppIcon-1024.png"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release) PROFILE="release"; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --out) OUT_DIR="$2"; shift 2 ;;
    --bundle-id) BUNDLE_ID="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

SDKS="${SWIFT_SDKS:-$HOME/data/sdk/swift-sdks}"
SDKROOT="$(ls -d "$SDKS"/darwin.artifactbundle/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS[0-9]*.sdk 2>/dev/null | tail -n 1 || true)"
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
if [[ ! -f "$BIN_PATH" ]]; then
  echo "ERROR: 编译产物不存在: $BIN_PATH" >&2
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
if [[ -f "$ICON_SRC" ]]; then
  python3 - "$ICON_SRC" "$APP_DIR" <<'PY'
from PIL import Image
import pathlib, sys
src = Image.open(sys.argv[1]).convert("RGB")
dst = pathlib.Path(sys.argv[2])
for name, sz in [
    ("AppIcon60x60@2x.png", 120),
    ("AppIcon60x60@3x.png", 180),
    ("AppIcon76x76@2x.png", 152),
    ("AppIcon83.5x83.5@2x.png", 167),
]:
    src.resize((sz, sz), Image.Resampling.LANCZOS).save(dst / name, "PNG", optimize=True)
PY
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
fi

cat >"$APP_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleDisplayName</key><string>${DISPLAY_NAME}</string>
  <key>CFBundleExecutable</key><string>${DISPLAY_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${DISPLAY_NAME}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${APP_VERSION}</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSRequiresIPhoneOS</key><true/>
  <key>MinimumOSVersion</key><string>${DEPLOYMENT_TARGET}</string>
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
    <key>NSAllowsArbitraryLoads</key><true/>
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
  <key>NSPrivacyAccessedAPITypes</key><array/>
</dict>
</plist>
PRIVACY

echo "==> [3/4] Ad-hoc 签名（供 SideStore / LiveContainer / rcodesign 重签安装）"
if command -v rcodesign >/dev/null 2>&1; then
  rcodesign sign "$APP_DIR" >/dev/null 2>&1 || echo "WARN: rcodesign ad-hoc 签名跳过（可由安装工具重签）"
fi

echo "==> [4/4] 打包 .ipa"
mkdir -p "$OUT_DIR"
IPA_PATH="$OUT_DIR/${DISPLAY_NAME}-${PROFILE}.ipa"
rm -f "$IPA_PATH"
(cd "$STAGE_DIR" && zip -qr "$IPA_PATH" Payload)

file "$APP_DIR/$DISPLAY_NAME"
ls -lh "$IPA_PATH"
echo "PASS: iOS 包已生成 -> $IPA_PATH"
echo "提示：可用 SideStore / LiveContainer 或 rcodesign + pymobiledevice3 无线直装至 iPhone。"
