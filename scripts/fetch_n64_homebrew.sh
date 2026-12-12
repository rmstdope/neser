#!/usr/bin/env bash
# Fetches the N64 homebrew game the MVP plays, N64brew Game Jam 2024 (release 1.2.1), into
# roms/n64/homebrew/ (gitignored: 11.9 MB, minigame assets under mixed licences) and checks its
# hash. Tests that need the ROM skip when it is absent,
# except on CI (CI set), where they fail.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST_DIR="$ROOT_DIR/roms/n64/homebrew"
NAME="gamejam2024.z64"
URL="https://github.com/n64brew/N64brew-GameJam2024/releases/download/1.2.1/$NAME"
SHA256="6856206289fbfc9a79cae73c19f51fec9e383de550e058556e26dead925cfae1"

sha_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

mkdir -p "$DEST_DIR"
if [ -f "$DEST_DIR/$NAME" ] && [ "$(sha_of "$DEST_DIR/$NAME")" = "$SHA256" ]; then
  echo "$NAME is already in $DEST_DIR and matches the pinned hash."
  exit 0
fi

tmp="$(mktemp "$DEST_DIR/$NAME.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
echo "Fetching $URL"
curl -sS -L --fail -o "$tmp" "$URL"
actual="$(sha_of "$tmp")"
if [ "$actual" != "$SHA256" ]; then
  echo "Hash mismatch for $NAME: expected $SHA256, got $actual" >&2
  exit 1
fi
mv "$tmp" "$DEST_DIR/$NAME"
trap - EXIT
echo "Fetched $NAME into $DEST_DIR (sha256 verified)."
