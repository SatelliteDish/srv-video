#!/usr/bin/env bash
# Publishes a release's packages. See RELEASING.md.
#
#   publish.sh crates                  to crates.io, from this checkout
#   publish.sh npm FOLDER              to npm, from a release's srv-video-*.tgz files
#
# These only check, and say what they'd do. Add --for-real to do it, which can't be undone. Whatever's
# already there is skipped, so if it stops partway, run it again.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "error: $*" >&2; exit 1; }

# In the order they need each other.
crates=(srv-core srv-server srv-actix srv-cli srv-host srv-daemon srv-watch)

for_real=false args=()
for arg in "$@"; do [[ "$arg" == --for-real ]] && for_real=true || args+=("$arg"); done
version=$("$root/packaging/version.py")

publish_crates() {
  cd "$root"
  if $for_real; then
    [[ -z "$(git status --porcelain)" ]] || fail "there are changes that haven't been committed"
    git tag --points-at HEAD | grep -qx "v$version" || fail "this isn't the commit tagged v$version. Run: git switch --detach v$version"
  fi
  local waiting=() status
  for crate in "${crates[@]}"; do
    status=$(curl -s -o /dev/null -w '%{http_code}' -A "srv-release (https://github.com/SatelliteDish/srv-video)" "https://crates.io/api/v1/crates/$crate/$version")
    case "$status" in
      200) echo "$crate $version is already there" ;;
      404) waiting+=("$crate") ;;
      *) fail "crates.io answered $status when asked about $crate" ;;
    esac
    sleep 1 # what crates.io asks of programs
  done
  [[ ${#waiting[@]} -gt 0 ]] || { echo "Nothing to publish"; return; }
  if ! $for_real; then
    # All together, as each would otherwise look for the ones before it on crates.io.
    cargo publish --dry-run --locked "${waiting[@]/#/--package=}"
    echo "Would publish ${waiting[*]}, at $version"
    return
  fi
  for crate in "${waiting[@]}"; do
    cargo publish --locked --package "$crate" || fail "$crate wasn't published. If crates.io says that's too many new crates, wait until it says, and run this again"
  done
}

publish_npm() {
  local folder=${1:-} file name found flags=(--access public) platforms=() others=() wanted=0
  [[ -d "$folder" ]] || fail "say which folder the release's srv-video-*.tgz files are in"
  # `latest` is what people get without asking for a version.
  [[ "$version" != *-* ]] || flags+=(--tag next)
  for file in "$folder"/srv-video-*-"$version".tgz; do
    [[ -f "$file" ]] || fail "there are no packages for $version in $folder"
    # The ones for each kind of computer go first, or what needs them couldn't be installed for a while.
    case "$(basename "$file" "-$version.tgz")" in
      srv-video-cli-* | srv-video-node-*) platforms+=("$file") ;;
      *) others+=("$file") ;;
    esac
  done
  for file in "${others[@]}"; do
    wanted=$((wanted + 1 + $(tar xzOf "$file" package/package.json | python3 -c 'import json, sys; print(len(json.load(sys.stdin).get("optionalDependencies", {})))')))
  done
  [[ ${#others[@]} == 4 && $((${#platforms[@]} + ${#others[@]})) == "$wanted" ]] || fail "some packages are missing: there are $((${#platforms[@]} + ${#others[@]})) in $folder, for cdk, cli, node and react"
  for file in "${platforms[@]}" "${others[@]}"; do
    name=$(tar xzOf "$file" package/package.json | python3 -c 'import json, sys; print(json.load(sys.stdin)["name"])')
    found=$(npm view "$name@$version" version 2>/dev/null || true)
    if [[ "$found" == "$version" ]]; then
      echo "$name $version is already there"
    elif $for_real; then
      npm publish "$(realpath "$file")" "${flags[@]}" || fail "$name wasn't published. Once that's sorted out, run this again"
    else
      echo "Would publish $name $version (${flags[*]})"
    fi
  done
}

case "${args[0]:-}" in
  crates) publish_crates ;;
  npm) publish_npm "${args[1]:-}" ;;
  *) sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
$for_real || echo "Nothing was published. Add --for-real to do that."
