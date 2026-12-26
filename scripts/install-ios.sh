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
IPA="${1:-$OUT_DIR/Runotion-release.ipa}"
if [[ ! -f "$IPA" ]]; then
  IPA="$OUT_DIR/Runotion-debug.ipa"
fi
if [[ ! -f "$IPA" ]]; then
  echo "ERROR: 未找到 .ipa，请先运行 bash scripts/build-ipa.sh --release" >&2
  exit 1
fi

MODE="${MODE:-auto}"
BID="${BID:-dev.runotion.app}"
PLUME="${PLUME:-$(command -v plumesign 2>/dev/null || echo plumesign)}"
PMD_PY="${PMD_PY:-$(command -v python3 2>/dev/null || echo python3)}"
PMD_BIN="${PMD_BIN:-$(command -v pymobiledevice3 2>/dev/null || echo pymobiledevice3)}"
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
  if [[ -z "$USB_UDID" && -x "$PMD_BIN" ]]; then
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
timeout 150 sudo -n IPA="$(realpath "$SIGNED")" UDID="$UDID" HOST="$HOST" PORT="$PORT" "$PMD_PY" - <<'PY'
import asyncio, os
from pathlib import Path
from pymobiledevice3.remote.tunnel_service import (
    create_core_device_tunnel_service_using_remotepairing,
    start_tunnel_over_remotepairing,
)
from pymobiledevice3.remote.common import TunnelProtocol
from pymobiledevice3.remote.remote_service_discovery import RemoteServiceDiscoveryService
from pymobiledevice3.services.installation_proxy import InstallationProxyService

async def main():
    svc = await create_core_device_tunnel_service_using_remotepairing(
        os.environ["UDID"], os.environ["HOST"], int(os.environ["PORT"]))
    async with start_tunnel_over_remotepairing(svc, protocol=TunnelProtocol.TCP) as t:
        async with RemoteServiceDiscoveryService((t.address, t.port)) as rsd:
            await InstallationProxyService(lockdown=rsd).install_from_local(
                Path(os.environ["IPA"]), developer=True)

asyncio.run(main())
PY
echo "PASS: Runotion 已无线直装至 iPhone ($UDID)"
