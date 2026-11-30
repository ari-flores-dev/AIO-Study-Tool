#!/usr/bin/env bash
# Downloads the two offline OCR models (ocrs, about 12 MB) into the app's resources, where
# the installer picks them up. Run once after cloning; CI runs it before every build.
# The files are checked against known hashes, so a changed download fails loudly.
set -euo pipefail
dir="$(cd "$(dirname "$0")/.." && pwd)/app/src-tauri/resources/ocr"
mkdir -p "$dir"
base="https://ocrs-models.s3-accelerate.amazonaws.com"
# The file's SHA-256. shasum prints "hash  file" on macOS, Linux and Git Bash; macOS's own
# sha256sum doesn't accept GNU options, so it's only the fallback.
hash() {
  if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1"; else sha256sum "$1"; fi | cut -d' ' -f1
}
fetch() {
  local name="$1" sha="$2"
  if [ -f "$dir/$name" ] && [ "$(hash "$dir/$name")" = "$sha" ]; then
    return
  fi
  curl -fsSL --retry 3 -o "$dir/$name.part" "$base/$name"
  [ "$(hash "$dir/$name.part")" = "$sha" ] || { echo "checksum mismatch for $name" >&2; rm -f "$dir/$name.part"; exit 1; }
  mv "$dir/$name.part" "$dir/$name"
}
fetch text-detection.onnx a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe
fetch text-recognition.onnx 86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5
echo "OCR models ready in $dir"
