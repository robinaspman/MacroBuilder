#!/usr/bin/env bash
set -euo pipefail

payload="$(cat)"

path=""
if command -v jq >/dev/null 2>&1; then
  path="$(printf '%s' "$payload" | jq -r '.active_buffer.path // ""')"
fi

if [[ -n "$path" ]]; then
  printf '{"message":"agent pipe received context for %s"}\n' "$path"
else
  printf '%s\n' '{"message":"agent pipe received context"}'
fi
