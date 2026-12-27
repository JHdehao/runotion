#!/usr/bin/env bash
# 本机 Linux 使用 Darwin iPhoneOS SDK 交叉检查 aarch64-apple-ios（零 macOS 依赖）
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SDKS="${SWIFT_SDKS:-$HOME/data/sdk/swift-sdks}"
SDKROOT="$(ls -d "$SDKS"/darwin.artifactbundle/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS[0-9]*.sdk 2>/dev/null | sort -V | tail -n 1 || true)"

if [[ -z "$SDKROOT" || ! -d "$SDKROOT" ]]; then
  echo "ERROR: 未找到本机 Darwin iPhoneOS SDK ($SDKS)" >&2
  exit 1
fi
if [[ "$SDKROOT" == *[[:space:]]* ]]; then
  echo "ERROR: SDK 路径包含空白字符，无法安全传递给 CFLAGS: $SDKROOT" >&2
  exit 1
fi

export SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-16.0}"
export CC_aarch64_apple_ios="clang"
export AR_aarch64_apple_ios="llvm-ar"
export CFLAGS_aarch64_apple_ios="--target=arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET} -isysroot ${SDKROOT}"

echo "==> iOS 交叉编译检查 (SDK: $(basename "$SDKROOT"))"
cargo check --workspace --target aarch64-apple-ios "$@"
echo "PASS: aarch64-apple-ios 全仓交叉检查通过！"
