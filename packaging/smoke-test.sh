#!/usr/bin/env bash
# Checks that built programs run together: the server starts in the background, answers, and stops.
# Uses a temporary home, so that nothing here touches this machine's real srv setup.
#   smoke-test.sh FOLDER
set -euo pipefail
folder=$(cd "$1" && pwd)
home=$(mktemp -d)
export HOME="$home" USERPROFILE="$home" APPDATA="$home" LOCALAPPDATA="$home" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data"
export SRV_DATA_DIR="$home/host" SRV_SERVER__PORT=18990
"$folder/srv-host" --version
"$folder/srv-watch" --version
"$folder/srv-host" server start
trap '"$folder/srv-host" server log -n 30 || true' ERR
"$folder/srv-host" server status --quiet
"$folder/srv-host" server stop
code=0; "$folder/srv-host" server status --quiet || code=$?
[ "$code" = 3 ] || { echo "It should have stopped, but status said $code" >&2; exit 1; }
echo "Smoke test passed"
