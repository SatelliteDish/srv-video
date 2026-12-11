#!/usr/bin/env bash
# Installs the packages in a folder the way people will, and checks they work. Nothing here touches this
# machine's own packages or srv setup.
#   test-npm.sh FOLDER
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
folder=$(cd "$1" && pwd)
work=$(mktemp -d)
port=${PORT:-4873}
node "$here/local-registry.mjs" "$folder" "$port" &
trap 'kill %1; rm -rf "$work"' EXIT
for _ in $(seq 50); do curl -sf -o /dev/null "http://127.0.0.1:$port/@srv-video%2fcli" && break; sleep 0.1; done
export npm_config_registry="http://127.0.0.1:$port" npm_config_cache="$work/cache" npm_config_fund=false npm_config_audit=false

echo "== The command line tools, with npm"
npm install --silent --global --prefix "$work/global" @srv-video/cli
programs=$(dirname "$(find "$work/global" -name "srv-host*" -not -name "*.js" -not -type l -path "*cli-*" | head -1)")
[ "$(find "$programs/.." -maxdepth 1 -name "cli-*" | wc -l)" = 1 ] || { echo "It installed programs for other computers" >&2; exit 1; }
"$here/smoke-test.sh" "$work/global/bin"

echo "== The Node addon"
mkdir "$work/app" && cd "$work/app"
npm init --yes >/dev/null
npm install --silent @srv-video/node
node -e '
const { createSrv } = require("@srv-video/node");
const srv = createSrv({ publicUrl: "http://127.0.0.1/video", dataDir: process.argv[1], transcoding: false });
// Being told to log in means it works.
srv.fetch(new Request("http://127.0.0.1/video/api/v1/health")).then(async (r) => { console.log(r.status, await r.json()); srv.close(); if (r.status !== 401) process.exit(1); });
' "$work/data"

if compgen -G "$folder/srv-video-react-*" >/dev/null; then
  echo "== The React components"
  npm install --silent @srv-video/react react react-dom
  node --input-type=module -e '
  import { FeedViewer } from "@srv-video/react"; import { parseFeed } from "@srv-video/react/feed"; import { createElement } from "react"; import { renderToString } from "react-dom/server";
  if (typeof parseFeed !== "function" || !renderToString(createElement(FeedViewer, { url: "https://h/f.xml" })).includes("Loading")) process.exit(1);'
fi
echo "The packages work"
