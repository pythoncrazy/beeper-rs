#!/usr/bin/env bash
# Fetch the Desktop API specification from a running Beeper Desktop and compare it with beeper-rs.
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
exec python3 "$here/desktop_upstream.py" sync "$@"
