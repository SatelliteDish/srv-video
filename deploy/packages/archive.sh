#!/usr/bin/env bash
# Puts programs in dist/ as NAME.tar.gz or NAME.zip, with the licence and a pointer to the docs.
#   archive.sh NAME tar.gz|zip FOLDER PROGRAM...
set -euo pipefail
name=$1 kind=$2 folder=$3
shift 3
staging=$(mktemp -d)
mkdir -p "$staging/$name" dist
for program in "$@"; do cp "$folder/$program" "$staging/$name/"; done
cp LICENSE* README.md "$staging/$name/"
dist=$PWD/dist
cd "$staging"
case "$kind" in
  tar.gz) tar czf "$dist/$name.tar.gz" "$name" ;;
  # Windows runners have no zip, and Python's in all of them.
  zip) python3 -c 'import shutil,sys; shutil.make_archive(sys.argv[1], "zip", ".", sys.argv[2])' "$dist/$name" "$name" ;;
  *) echo "Unknown archive kind: $kind" >&2; exit 1 ;;
esac
