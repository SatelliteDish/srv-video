#!/usr/bin/env bash
# Tests `srv-host server install` for real: it starts, comes back from a crash, stays stopped when
# told to, and goes away. This installs a real service, so it's for throwaway CI machines only.
#
#   CI=true packaging/test-service.sh target/debug
set -euo pipefail
[ "${CI:-}" = true ] || { echo "This installs a real service, so it only runs in CI" >&2; exit 1; }

programs=$(cd "$1" && pwd)
export PATH="$programs:$PATH"
trap 'srv-host server log -n 30 || true' ERR

until_status() { # want, seconds
  for _ in $(seq 1 "$2"); do
    code=0; srv-host server status --quiet || code=$?
    [ "$code" = "$1" ] && return 0
    sleep 1
  done
  echo "status never became $1" >&2; return 1
}

code=0; srv-host server status --quiet || code=$?
[ "$code" = 3 ] || { echo "status should say it's stopped, said $code" >&2; exit 1; }

srv-host server install
srv-host server status

pid=$(srv-host server status | sed -n 's/.*(pid \([0-9]*\),.*/\1/p')
kill -9 "$pid"
sleep 2
until_status 0 40
new=$(srv-host server status | sed -n 's/.*(pid \([0-9]*\),.*/\1/p')
[ "$new" != "$pid" ] || { echo "it didn't restart" >&2; exit 1; }

srv-host server stop
sleep 15
until_status 3 1

srv-host server start
until_status 0 30

srv-host server uninstall
until_status 3 30
code=0; srv-host server uninstall || code=$?
[ "$code" != 0 ] || { echo "uninstalling twice should say so" >&2; exit 1; }
echo "Service test passed"
