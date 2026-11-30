#!/usr/bin/env bash
# Downloads the two offline OCR models (ocrs, about 12 MB) into the app's resources, where
# the installer picks them up. Run once after cloning; CI runs it before every build.
# The files are checked against known hashes, so a changed download fails loudly.
set -euo pipefail
dir="$(cd "$(dirname "$0")/.." && pwd)/app/src-tauri/resources/ocr"
mkdir -p "$dir"
base="https://ocrs-models.s3-accelerate.amazonaws.com"
# sha256sum on Linux and Windows (Git Bash), shasum on macOS.
if command -v sha256sum >/dev/null 2>&1; then sum() { sha256sum "$@"; }; else sum() { shasum -a 256 "$@"; }; fi
fetch() {
  local name="$1" sha="$2"
  if [ -f "$dir/$name" ] && echo "$sha  $dir/$name" | sum -c --status 2>/dev/null; then
    return
  fi
  curl -fsSL --retry 3 -o "$dir/$name.part" "$base/$name"
  echo "$sha  $dir/$name.part" | sum -c --status || { echo "checksum mismatch for $name" >&2; rm -f "$dir/$name.part"; exit 1; }
  mv "$dir/$name.part" "$dir/$name"
}
fetch text-detection.onnx a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe
fetch text-recognition.onnx 86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5
echo "OCR models ready in $dir"
