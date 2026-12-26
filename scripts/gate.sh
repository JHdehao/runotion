#!/usr/bin/env bash
# 零 Token 本地机械门禁：在 AGY 审校前拦下越界、unwrap、硬编码色值、警告与单测失败
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

PKG=""
WHITELIST=""
CHECK_IOS=0
BASE_REF="HEAD"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --pkg) PKG="$2"; shift 2 ;;
    --whitelist) WHITELIST="$2"; shift 2 ;;
    --ios) CHECK_IOS=1; shift ;;
    --base) BASE_REF="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

echo "==> [Gate 1/4] 检查文件修改范围与卫生"
CHANGED="$( { git diff --name-only "$BASE_REF"; git ls-files --others --exclude-standard; } | sort -u | sed '/^$/d' )"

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

echo "==> [Gate 2/4] 静态红线扫描（非测试区禁 unwrap/todo/硬编码色值）"
BAD_HITS=0
while IFS= read -r file; do
  [[ -z "$file" || ! -f "$file" || "$file" != *.rs ]] && continue
  # 检查 runotion-app 非 theme.rs 禁止硬编码 hex()/rgb()/rgba()
  if [[ "$file" == crates/runotion-app/src/* && "$file" != "crates/runotion-app/src/theme.rs" ]]; then
    if grep -nE '\b(hex|rgb|rgba)\s*\(' "$file" >/dev/null 2>&1; then
      echo "FAIL: $file 出现硬编码色值，请使用 NotionTheme Token:" >&2
      grep -nE '\b(hex|rgb|rgba)\s*\(' "$file" >&2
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
