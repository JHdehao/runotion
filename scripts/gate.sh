#!/usr/bin/env bash
# 零 Token 本地机械门禁：在 AGY 审校前拦下越界、unwrap、硬编码色值、警告与单测失败
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

PKG=""
WHITELIST=""
CHECK_IOS=0
BASE_REF=""

require_value() {
  if [[ $# -lt 2 || -z "${2:-}" ]]; then
    echo "ERROR: $1 requires a non-empty value" >&2
    exit 2
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --pkg) require_value "$@"; PKG="$2"; shift 2 ;;
    --whitelist) require_value "$@"; WHITELIST="$2"; shift 2 ;;
    --ios) CHECK_IOS=1; shift ;;
    --base) require_value "$@"; BASE_REF="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$BASE_REF" ]]; then
  for candidate in origin/main origin/master main master; do
    if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
      BASE_REF="$candidate"
      break
    fi
  done
  BASE_REF="${BASE_REF:-HEAD}"
fi
BASE_COMMIT="$(git merge-base "$BASE_REF" HEAD)"

echo "==> [Gate 1/4] 检查文件修改范围与卫生"
CHANGED="$( { git diff --name-only "$BASE_COMMIT"; git ls-files --others --exclude-standard; } | sort -u | sed '/^$/d' )"

if [[ -n "$WHITELIST" ]]; then
  IFS=',' read -r -a ALLOWED <<< "$WHITELIST"
  VIOLATIONS=()
  while IFS= read -r file; do
    [[ -z "$file" || "$file" == "Cargo.lock" ]] && continue
    ok=0
    for pattern in "${ALLOWED[@]}"; do
      if [[ "$file" == $pattern ]]; then
        ok=1
        break
      fi
    done
    if [[ $ok -eq 0 ]]; then
      VIOLATIONS+=("$file")
    fi
  done <<< "$CHANGED"
  if [[ ${#VIOLATIONS[@]} -gt 0 ]]; then
    echo "FAIL: 越界修改了白名单以外的文件:" >&2
    printf '  - %s\n' "${VIOLATIONS[@]}" >&2
    exit 1
  fi
fi

echo "==> [Gate 2/4] 静态红线扫描（runotion-app 非 theme.rs 禁硬编码色值；unwrap/todo/panic 等红线由 Gate 3 clippy deny lints 执行，含测试豁免）"
BAD_HITS=0
COLOR_PATTERN='((^|[^:])\b(hex|rgb|rgba)[[:space:]]*\(|["'"'"']#[0-9A-Fa-f]{3,8}["'"'"']|\b0[xX][0-9A-Fa-f]{6,8}\b)'
while IFS= read -r file; do
  [[ -z "$file" || ! -f "$file" || "$file" != *.rs ]] && continue
  # 检查 runotion-app 非 theme.rs 禁止硬编码 hex()/rgb()/rgba()、"#rrggbb" 与 0xRRGGBB
  if [[ "$file" == crates/runotion-app/src/* && "$file" != "crates/runotion-app/src/theme.rs" ]]; then
    matches="$(grep -nE "$COLOR_PATTERN" "$file" || true)"
    if [[ -n "$matches" ]]; then
      echo "FAIL: $file 出现硬编码色值，请使用 NotionTheme Token:" >&2
      printf '%s\n' "$matches" >&2
      BAD_HITS=1
    fi
  fi
done <<< "$CHANGED"

if [[ $BAD_HITS -ne 0 ]]; then
  exit 1
fi

echo "==> [Gate 3/4] Cargo Clippy (-D warnings) + Cargo Test"
if [[ -n "$PKG" ]]; then
  cargo clippy -p "$PKG" --all-targets -- -D warnings
  cargo test -p "$PKG"
else
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
fi

if [[ $CHECK_IOS -eq 1 ]]; then
  echo "==> [Gate 4/4] iOS 交叉编译检查 (aarch64-apple-ios)"
  if [[ -n "$PKG" ]]; then
    bash scripts/check-ios.sh -p "$PKG"
  else
    bash scripts/check-ios.sh
  fi
else
  echo "==> [Gate 4/4] 跳过 iOS check（未传 --ios）"
fi

echo "PASS: 所有机械门禁通过！"
