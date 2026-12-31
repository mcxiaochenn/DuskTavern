#!/usr/bin/env bash
# Builds a single-file DuskTavern AppImage from a Flutter Linux release bundle.
#
# Usage:
#   scripts/packaging/linux/build_appimage.sh <bundle_dir> <output_appimage_path>
#
# Environment:
#   APPIMAGETOOL     Path to the pinned appimagetool AppImage (default: appimagetool in PATH).
#                    CI downloads a fixed version and verifies its SHA-256 before calling this
#                    script; this script never downloads anything itself.
#   DUSK_ICON_PATH   Optional icon override (default: <repo>/app/linux/dusktavern.png).
#
# The AppImage is produced with APPIMAGE_EXTRACT_AND_RUN=1 and ARCH=x86_64 so it also builds on
# GitHub Actions Ubuntu runners without FUSE.

set -euo pipefail

usage() {
  cat >&2 <<'USAGE'
Usage: build_appimage.sh <bundle_dir> <output_appimage_path>

  <bundle_dir>            Flutter Linux release bundle (contains dusk_tavern and lib/libdusk_core.so)
  <output_appimage_path>  Destination path of the produced .AppImage file
USAGE
}

if [ "$#" -ne 2 ]; then
  usage
  exit 2
fi

BUNDLE_DIR="$1"
OUT_APPIMAGE="$2"

if [ ! -d "$BUNDLE_DIR" ]; then
  echo "error: bundle directory not found: $BUNDLE_DIR" >&2
  exit 1
fi

BUNDLE_DIR="$(cd "$BUNDLE_DIR" && pwd)"

if [ ! -x "$BUNDLE_DIR/dusk_tavern" ]; then
  echo "error: missing executable $BUNDLE_DIR/dusk_tavern" >&2
  exit 1
fi

if [ ! -s "$BUNDLE_DIR/lib/libdusk_core.so" ]; then
  echo "error: missing native library $BUNDLE_DIR/lib/libdusk_core.so" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
ICON_SRC="${DUSK_ICON_PATH:-$REPO_ROOT/app/linux/dusktavern.png}"

if [ ! -s "$ICON_SRC" ]; then
  echo "error: application icon not found: $ICON_SRC" >&2
  exit 1
fi

APPIMAGETOOL_BIN="${APPIMAGETOOL:-appimagetool}"
case "$APPIMAGETOOL_BIN" in
  */*)
    if [ ! -x "$APPIMAGETOOL_BIN" ]; then
      echo "error: appimagetool is not executable: $APPIMAGETOOL_BIN" >&2
      exit 1
    fi
    ;;
  *)
    if ! command -v "$APPIMAGETOOL_BIN" >/dev/null 2>&1; then
      echo "error: appimagetool not found in PATH (set APPIMAGETOOL to the pinned AppImage)" >&2
      exit 1
    fi
    ;;
esac

OUT_DIR="$(dirname "$OUT_APPIMAGE")"
mkdir -p "$OUT_DIR"
OUT_APPIMAGE="$(cd "$OUT_DIR" && pwd)/$(basename "$OUT_APPIMAGE")"
rm -f "$OUT_APPIMAGE"

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

APPDIR="$WORK_DIR/DuskTavern.AppDir"
mkdir -p "$APPDIR"

# 1. Copy the complete Flutter bundle (executable, lib/, data/) into the AppDir root.
cp -a "$BUNDLE_DIR/." "$APPDIR/"

# 2. Entry point used both by direct AppImage execution and by desktop integration.
cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
LD_LIBRARY_PATH="$HERE/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export LD_LIBRARY_PATH
# Desktop integration may pass the entry point name back as the first argument.
if [ "${1:-}" = "AppRun" ] || [ "${1:-}" = "dusk_tavern" ]; then
  shift
fi
exec "$HERE/dusk_tavern" "$@"
APPRUN
chmod +x "$APPDIR/AppRun"

# 3. Desktop entry and icons (root + hicolor) required by the AppImage specification.
# Drop any desktop file shipped by the bundle so appimagetool sees exactly one entry point.
find "$APPDIR" -type f -name '*.desktop' -delete
cat > "$APPDIR/dusktavern.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=DuskTavern
GenericName=AI Roleplay Client
Exec=AppRun
Icon=dusktavern
Terminal=false
Categories=Utility;Chat;
DESKTOP

cp -f "$ICON_SRC" "$APPDIR/dusktavern.png"
cp -f "$ICON_SRC" "$APPDIR/.DirIcon"
mkdir -p "$APPDIR/usr/share/icons/hicolor/512x512/apps"
cp -f "$ICON_SRC" "$APPDIR/usr/share/icons/hicolor/512x512/apps/dusktavern.png"

# 4. Pack the AppDir into a single-file AppImage (no FUSE required on CI runners).
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL_BIN" "$APPDIR" "$OUT_APPIMAGE"

# 5. Verify the produced artifact is a non-empty ELF executable.
if [ ! -s "$OUT_APPIMAGE" ]; then
  echo "error: appimagetool did not produce $OUT_APPIMAGE" >&2
  exit 1
fi
chmod +x "$OUT_APPIMAGE"
ELF_MAGIC="$(head -c 4 "$OUT_APPIMAGE" | od -An -tx1 | tr -d '[:space:]')"
if [ "$ELF_MAGIC" != "7f454c46" ]; then
  echo "error: produced AppImage is not an ELF executable (magic=$ELF_MAGIC)" >&2
  exit 1
fi

ls -lh "$OUT_APPIMAGE"
