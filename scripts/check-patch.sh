#!/usr/bin/env bash
# 检查 patches/ 下所有补丁与当前源码的兼容性（按文件名顺序，与 CI 应用顺序一致）。
# 用法: bash scripts/check-patch.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

shopt -s nullglob
PATCHES=(patches/*.patch)
if [ ${#PATCHES[@]} -eq 0 ]; then
  echo "缺少补丁文件: patches/*.patch"
  exit 1
fi

STAGED=()
restore() {
  for applied in ${STAGED[@]+"${STAGED[@]}"}; do
    git apply --reverse "$applied" >/dev/null 2>&1 || true
  done
}
trap restore EXIT

for PATCH in "${PATCHES[@]}"; do
  if git apply --check "$PATCH" 2>/dev/null; then
    # 后一个补丁可能依赖前一个补丁的上下文，按顺序真正打上再检查下一个。
    git apply "$PATCH"
    STAGED+=("$PATCH")
    echo "补丁可应用: $PATCH"
  elif git apply --check --reverse "$PATCH" 2>/dev/null; then
    echo "补丁已应用: $PATCH"
  else
    echo "补丁冲突：源码已变化，需重新生成: $PATCH"
    exit 1
  fi
done
