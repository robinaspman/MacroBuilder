#!/bin/sh
# Build Bundles (bb = buildb): many CLI commands and vim edits as one. buildb NAME --set K=V runs bundle NAME;
# bb run|vim|list. Lean: no api-p startup.
root=$(cd "$(dirname "$(readlink -f "$0")")/../.." && pwd -P)
py="$root/backend/.venv/bin/python"; [ -x "$py" ] || py=python3
APIPLANNER_PYDANTIC_DEFER=0 PYTHONPATH="$root/backend/src" exec "$py" -m apiplanner_api.build_bundles "$@"
