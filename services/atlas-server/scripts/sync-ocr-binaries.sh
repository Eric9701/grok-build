#!/usr/bin/env bash
# Sync alibaba/open-code-review (ocr) release binaries into atlas-server releases/tools/ocr/{version}/.
#
# Usage (from services/atlas-server):
#   ./scripts/sync-ocr-binaries.sh
#   ./scripts/sync-ocr-binaries.sh --version v1.14.3
#   ./scripts/sync-ocr-binaries.sh --version v1.14.3 --mirror ghfast.top
#   ./scripts/sync-ocr-binaries.sh --version v1.14.3 --source-dir /path/to/offline/ocr-v1.14.3
#   ./scripts/sync-ocr-binaries.sh --version v1.14.3 --platforms linux-amd64,darwin-arm64

set -euo pipefail

VERSION="v1.14.3"
RELEASES_DIR=""
MIRROR="${OCR_GITHUB_MIRROR:-}"
SOURCE_DIR=""
PLATFORMS="darwin-amd64,darwin-arm64,linux-amd64,linux-arm64,windows-amd64,windows-arm64"
FORCE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --releases-dir) RELEASES_DIR="$2"; shift 2 ;;
    --mirror) MIRROR="$2"; shift 2 ;;
    --source-dir) SOURCE_DIR="$2"; shift 2 ;;
    --platforms) PLATFORMS="$2"; shift 2 ;;
    --force) FORCE=1; shift ;;
    -h|--help)
      sed -n '2,10p' "$0"
      exit 0
      ;;
    *) echo "error: unknown option: $1" >&2; exit 1 ;;
  esac
done

case "$VERSION" in
  ''|*[!A-Za-z0-9._-]*|*..*)
    echo "error: invalid version: $VERSION" >&2
    exit 1
    ;;
esac

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
if [[ -z "$RELEASES_DIR" ]]; then
  RELEASES_DIR="$(cd "$SCRIPT_DIR/.." && pwd)/releases"
fi
TARGET_DIR="$RELEASES_DIR/tools/ocr/$VERSION"
mkdir -p "$TARGET_DIR"

REPO="alibaba/open-code-review"
MIRROR="$(printf '%s' "$MIRROR" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//;s#^https\?://##;s#/$##')"
if [[ -n "$MIRROR" ]]; then
  case "$MIRROR" in *[[:space:]]*) echo "error: mirror contains spaces: $MIRROR" >&2; exit 1 ;; esac
  BASE_URL="https://${MIRROR}/github.com/${REPO}/releases/download/${VERSION}"
else
  BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

sha256_file() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print tolower($1)}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print tolower($1)}'
  else
    echo "error: shasum or sha256sum is required" >&2
    exit 1
  fi
}

lookup_checksum() {
  local sum_file="$1"
  local asset="$2"
  awk -v a="$asset" '{
    f = $2
    sub(/^\*/, "", f)
    if (f == a) { print tolower($1); exit }
  }' "$sum_file"
}

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

TMP_SUM="$TMP_DIR/sha256sum.txt"
if [[ -n "$SOURCE_DIR" ]]; then
  if [[ ! -f "$SOURCE_DIR/sha256sum.txt" ]]; then
    echo "error: sha256sum.txt not found in $SOURCE_DIR" >&2
    exit 1
  fi
  cp "$SOURCE_DIR/sha256sum.txt" "$TMP_SUM"
  echo "Loaded sha256sum.txt from $SOURCE_DIR/sha256sum.txt"
else
  command -v curl >/dev/null 2>&1 || { echo "error: curl is required" >&2; exit 1; }
  echo "Downloading sha256sum.txt from $BASE_URL/sha256sum.txt ..."
  curl -fsSL --connect-timeout 10 --max-time 30 -o "$TMP_SUM" "$BASE_URL/sha256sum.txt"
fi

IFS=',' read -r -a PLAT_ARRAY <<< "$PLATFORMS"
for plat in "${PLAT_ARRAY[@]}"; do
  plat="$(printf '%s' "$plat" | tr -d '[:space:]')"
  [[ -z "$plat" ]] && continue
  if [[ "$plat" == windows-* ]]; then
    asset="opencodereview-${plat}.exe"
  else
    asset="opencodereview-${plat}"
  fi

  want="$(lookup_checksum "$TMP_SUM" "$asset")"
  if [[ -z "$want" ]]; then
    echo "error: no checksum entry for $asset in sha256sum.txt" >&2
    exit 1
  fi

  dest="$TARGET_DIR/$asset"
  if [[ "$FORCE" -ne 1 && -f "$dest" ]]; then
    existing="$(sha256_file "$dest")"
    if [[ "$existing" == "$want" ]]; then
      echo "[skip] $asset already up to date (sha256 ok)"
      continue
    fi
    echo "[warn] $asset checksum mismatch on disk; re-syncing..."
  fi

  staging="$TARGET_DIR/.${asset}.tmp.$$"
  if [[ -n "$SOURCE_DIR" ]]; then
    if [[ ! -f "$SOURCE_DIR/$asset" ]]; then
      echo "error: asset not found in $SOURCE_DIR/$asset" >&2
      exit 1
    fi
    echo "[copy] $asset ..."
    cp "$SOURCE_DIR/$asset" "$staging"
  else
    echo "[download] $BASE_URL/$asset ..."
    if ! curl -fL --progress-bar --connect-timeout 10 --speed-limit 1024 --speed-time 30 -o "$staging" "$BASE_URL/$asset"; then
      rm -f "$staging"
      echo "error: download failed: $BASE_URL/$asset" >&2
      exit 1
    fi
  fi

  got="$(sha256_file "$staging")"
  if [[ "$got" != "$want" ]]; then
    rm -f "$staging"
    echo "error: SHA-256 mismatch for $asset (got=$got, want=$want)" >&2
    exit 1
  fi

  mv -f "$staging" "$dest"
  echo "[ok] $asset (sha256=$got)"
done

staging_sum="$TARGET_DIR/.sha256sum.txt.tmp.$$"
cp "$TMP_SUM" "$staging_sum"
mv -f "$staging_sum" "$TARGET_DIR/sha256sum.txt"

echo ""
echo "Published ocr $VERSION -> $TARGET_DIR"
echo "Verify:"
echo "  curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/$VERSION/sha256sum.txt"
echo "  curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/$VERSION/opencodereview-linux-amd64"
