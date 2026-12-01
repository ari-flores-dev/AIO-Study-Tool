#!/usr/bin/env bash
# Downloads the offline OCR models into the app's resources, where the installer picks them
# up. Run once after cloning; CI runs it before every build. The files are checked against
# known hashes, so a changed download fails loudly.
#
# - Latin script (ocrs, about 12 MB).
# - Other scripts: PaddleOCR's PP-OCRv5 mobile models (Apache-2.0) as converted to ONNX by
#   RapidOCR, pinned to its v3.10.0 release; hashes are the ones RapidOCR publishes in its
#   default_models.yaml. One shared line finder plus a reader per script.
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
  local name="$1" sha="$2" url="${3:-$base/$1}"
  if [ -f "$dir/$name" ] && [ "$(hash "$dir/$name")" = "$sha" ]; then
    return
  fi
  curl -fsSL --retry 3 -o "$dir/$name.part" "$url"
  [ "$(hash "$dir/$name.part")" = "$sha" ] || { echo "checksum mismatch for $name" >&2; rm -f "$dir/$name.part"; exit 1; }
  mv "$dir/$name.part" "$dir/$name"
}
fetch text-detection.onnx a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe
fetch text-recognition.onnx 86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5
paddle="https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5"
fetch ppocr-det.onnx 4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae "$paddle/det/ch_PP-OCRv5_det_mobile.onnx"
# Chinese (Simplified and Traditional) and Japanese, with Latin letters mixed in.
fetch ppocr-rec-cjk.onnx 5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5 "$paddle/rec/ch_PP-OCRv5_rec_mobile.onnx"
fetch ppocr-rec-korean.onnx cd6e2ea50f6943ca7271eb8c56a877a5a90720b7047fe9c41a2e541a25773c9b "$paddle/rec/korean_PP-OCRv5_rec_mobile.onnx"
fetch ppocr-rec-arabic.onnx c1192e632d0baa9146ae5b756a0e635e3dc63c1733737ebfd1629e87144e9295 "$paddle/rec/arabic_PP-OCRv5_rec_mobile.onnx"
fetch ppocr-rec-devanagari.onnx d6f0a906580e3fa6b324a318718f1f31f268b6ea8ef985f91c2012a37f52c91e "$paddle/rec/devanagari_PP-OCRv5_rec_mobile.onnx"
# East Slavic: Russian, Ukrainian, Belarusian.
fetch ppocr-rec-cyrillic.onnx 08705d6721849b1347d26187f15a5e362c431963a2a62bfff4feac578c489aab "$paddle/rec/eslav_PP-OCRv5_rec_mobile.onnx"
echo "OCR models ready in $dir"
