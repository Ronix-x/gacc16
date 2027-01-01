#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
installer="$repo_dir/scripts/install-gacc16.sh"

if [[ -f "$installer" ]]; then
  exec bash "$installer" "$@"
fi

echo "Error: $installer was not found." >&2
echo "Please clone the full repository rather than copying this file alone:" >&2
echo "  https://github.com/Ronix-x/gacc16" >&2
exit 1
