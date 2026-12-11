#!/bin/sh
# For the conformance suite. Run `npm run setup && npm run build` here first.
cd "$(dirname "$0")" || exit 1
exec node_modules/.bin/next start --hostname 127.0.0.1 --port "$SRV_SERVER__PORT"
