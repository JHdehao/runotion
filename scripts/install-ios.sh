#!/usr/bin/env bash
# 将 Runotion iOS .ipa 重签并推送安装到 iPhone（优先 USB 直连，未插线时支持经 Tailscale RemotePairing 无线直装）
# 用法：
#   bash scripts/install-ios.sh [IPA_PATH]
#   MODE=usb bash scripts/install-ios.sh          # 仅走 USB
#   MODE=tailscale bash scripts/install-ios.sh    # 走 Tailscale RemotePairing
#   SKIP_SIGN=1 bash scripts/install-ios.sh <signed.ipa>
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

OUT_DIR="${OUT_DIR:-${CARGO_TARGET_DIR:-$ROOT/target}/ios-ipa}"
if [[ $# -ge 1 ]]; then
  IPA="$1"
  if [[ ! -f "$IPA" ]]; then
    echo "ERROR: 指定的 IPA 不存在: $IPA" >&2
    exit 1
  fi
else
  IPA="$OUT_DIR/Runotion-release.ipa"
  if [[ ! -f "$IPA" ]]; then
    IPA="$OUT_DIR/Runotion-debug.ipa"
  fi
  if [[ ! -f "$IPA" ]]; then
    echo "ERROR: 未找到 .ipa，请先运行 bash scripts/build-ipa.sh --release" >&2
    exit 1
  fi
fi

MODE="${MODE:-auto}"
BID="${BID:-dev.runotion.app}"
PLUME="${PLUME:-$(command -v plumesign 2>/dev/null || echo plumesign)}"
PMD_PY="${PMD_PY:-$(command -v python3 2>/dev/null || echo python3)}"
PMD_BIN="${PMD_BIN:-$(command -v pymobiledevice3 2>/dev/null || echo pymobiledevice3)}"
if ! command -v "$PMD_BIN" >/dev/null 2>&1; then
  echo "ERROR: 未找到 pymobiledevice3（$PMD_BIN）；请先 pipx/pip 安装 pymobiledevice3 或设置 PMD_BIN" >&2
  exit 1
fi
SIGNED="${SIGNED:-$OUT_DIR/Runotion-signed.ipa}"

if [[ "${SKIP_SIGN:-0}" == "1" ]]; then
  SIGNED="$IPA"
else
  if [[ ! -x "$PLUME" ]]; then
    echo "ERROR: 未找到 plumesign ($PLUME)，无法用 Apple ID 重签；可直接将未签名 IPA 传给 LiveContainer / SideStore。" >&2
    exit 1
  fi
  echo "==> [1/2] 使用 plumesign 重签 $IPA (BundleID: $BID)"
  "$PLUME" sign -p "$IPA" --apple-id --custom-identifier "$BID" --custom-name Runotion -o "$SIGNED"
fi

if [[ ! -f "$SIGNED" ]]; then
  echo "ERROR: 签名产物不存在: $SIGNED" >&2
  exit 1
fi

# 优先检测 USB 设备
USB_UDID=""
if [[ "$MODE" == "auto" || "$MODE" == "usb" ]]; then
  if command -v idevice_id >/dev/null 2>&1; then
    USB_UDID="$(idevice_id -l 2>/dev/null | head -n 1 || true)"
  fi
  if [[ -z "$USB_UDID" ]]; then
    USB_UDID="$("$PMD_BIN" usbmux list 2>/dev/null | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d[0].get("UniqueDeviceID","") if d else "")' 2>/dev/null || true)"
  fi
fi

if [[ -n "$USB_UDID" ]]; then
  echo "==> [2/2] 检测到 USB 设备 ($USB_UDID)，开始 USB 安装 $SIGNED"
  "$PMD_BIN" apps install --udid "$USB_UDID" "$SIGNED"
  echo "PASS: Runotion 已通过 USB 安装至 iPhone ($USB_UDID)"
  exit 0
fi

if [[ "$MODE" == "usb" ]]; then
  echo "ERROR: 未检测到已连接的 USB iPhone（请确认数据线已插入、手机已解锁并点「信任此电脑」，且 usbmuxd 服务已启动）" >&2
  exit 1
fi

echo "==> 未检测到 USB 设备，尝试经 Tailscale / Wi-Fi RemotePairing 无线直装"
UDID="${UDID:-}"
HOST="${HOST:-}"
PORT="${PORT:-}"
if [[ -z "$UDID" || -z "$HOST" || -z "$PORT" ]]; then
  echo "ERROR: 未检测到 USB 设备。无线直装请传入 UDID=<device-udid> HOST=<device-ip> PORT=<rp-port>，或直接插上 USB 线运行。" >&2
  exit 1
fi
echo "==> 目标设备 $HOST:$PORT ($UDID)"
# 无线直装创建 TUN 接口需要 root，因此保留 sudo，但参数改由 argv 传入，避免依赖 sudoers 透传环境变量。
# macOS 默认无 timeout/realpath，分别做 gtimeout 回退与 POSIX 路径规范化。
IPA_ABS="$(cd "$(dirname "$SIGNED")" && pwd -P)/$(basename "$SIGNED")"
PY_SCRIPT="$(mktemp "${TMPDIR:-/tmp}/runotion-install-ios.XXXXXX")"
trap 'rm -f "$PY_SCRIPT"' EXIT
cat >"$PY_SCRIPT" <<'PY'
import asyncio, inspect, sys
from pathlib import Path
from pymobiledevice3.remote.tunnel_service import (
    create_core_device_tunnel_service_using_remotepairing,
    start_tunnel_over_remotepairing,
)
from pymobiledevice3.remote.common import TunnelProtocol
from pymobiledevice3.remote.remote_service_discovery import RemoteServiceDiscoveryService
from pymobiledevice3.services.installation_proxy import InstallationProxyService

async def close_service(svc):
    for name in ("close", "aclose", "disconnect"):
        fn = getattr(svc, name, None)
        if callable(fn):
            result = fn()
            if inspect.isawaitable(result):
                await result
            return

async def main():
    ipa, udid, host, port_raw = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
    try:
        port = int(port_raw)
    except ValueError:
        raise SystemExit(f"ERROR: PORT 必须是整数，收到: {port_raw!r}")
    if not 1 <= port <= 65535:
        raise SystemExit(f"ERROR: PORT 超出 1-65535 范围: {port}")
    svc = await create_core_device_tunnel_service_using_remotepairing(udid, host, port)
    try:
        async with start_tunnel_over_remotepairing(svc, protocol=TunnelProtocol.TCP) as t:
            async with RemoteServiceDiscoveryService((t.address, t.port)) as rsd:
                await InstallationProxyService(lockdown=rsd).install_from_local(
                    Path(ipa), developer=True)
    finally:
        await close_service(svc)

asyncio.run(main())
PY
TIMEOUT_BIN="$(command -v timeout || command -v gtimeout || true)"
run_wireless_install() {
  if [[ -n "$TIMEOUT_BIN" ]]; then
    "$TIMEOUT_BIN" 150 sudo -n "$PMD_PY" "$PY_SCRIPT" "$IPA_ABS" "$UDID" "$HOST" "$PORT"
  else
    sudo -n "$PMD_PY" "$PY_SCRIPT" "$IPA_ABS" "$UDID" "$HOST" "$PORT"
  fi
}
if ! run_wireless_install; then
  echo "ERROR: 无线直装失败：需免密 sudo（pymobiledevice3 创建 TUN 接口需 root），并确认 $PMD_PY 可 import pymobiledevice3。" >&2
  exit 1
fi
echo "PASS: Runotion 已无线直装至 iPhone ($UDID)"
