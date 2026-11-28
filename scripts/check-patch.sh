#!/usr/bin/env bash
# 检查空间同步补丁与当前源码的兼容性。
# 用法: bash scripts/check-patch.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PATCH="$ROOT/patches/0001-sync-workbuddy-spaces-on-switch.patch"
cd "$ROOT"

if [ ! -f "$PATCH" ]; then
  echo "缺少补丁文件: $PATCH"
  exit 1
fi

if git apply --check "$PATCH" 2>/dev/null; then
  echo "补丁可应用"
elif git apply --check --reverse "$PATCH" 2>/dev/null; then
  echo "补丁已应用"
else
  echo "补丁冲突：源码已变化，需重新生成"
  exit 1
fi
