#!/usr/bin/env bash
# Fetches the reading models and libraries into models/ and runtime/.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p models runtime
ORT=1.32.0
PDFIUM=8230
CACTUS=https://huggingface.co/Cactus-Compute/cactus/resolve/d5ad8824d2f5305114f9b2eceb1e7c682b4edfc1/releases/4.2.2/python/cactus_runtime-4.2.2-py3-none
MODELS=https://huggingface.co/ieasybooks-org/waraqa/resolve/main
WORDS=https://raw.githubusercontent.com/LibreOffice/dictionaries/libreoffice-27.2.0.1/ar

get() { [ -s "$2" ] || { echo "Fetching $2"; curl -fL --retry 3 --speed-limit 2000 --speed-time 30 -sS -o "$2.part" "$1"; mv "$2.part" "$2"; }; }

get "$MODELS/models/v1-int8.onnx" models/reader.onnx
for name in lines english layout; do get "$MODELS/book/$name.onnx" "models/$name.onnx"; done
for name in ar.aff ar.dic; do get "$WORDS/$name" "models/$name"; done
get https://huggingface.co/TigreGotico/catt-diacritizer/resolve/main/catt_eo.int8.onnx models/tashkeel.onnx
get https://huggingface.co/PaddlePaddle/UVDoc_grid_v1_onnx/resolve/5bc4999aa3f5f2f47297bed660bba01e3782bda9/inference.onnx models/flatten.onnx
# For books in French and Persian.
small() {
  for kind in onnx yml; do get "https://huggingface.co/PaddlePaddle/$1/resolve/$2/inference.$kind" "models/$3.$kind"; done
}
small latin_PP-OCRv5_mobile_rec_onnx 89d3a50e2c27e2e7cceeab0e944c25c807d5db4f latin
small arabic_PP-OCRv5_mobile_rec_onnx 14aaedcd75825982689ecf5cd64ab33ee083215a persian

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ort=linux-x64 pdf=linux-x64 cactus=manylinux2014_x86_64 lib=libonnxruntime.so pdflib=lib/libpdfium.so ;;
  Linux-aarch64) ort=linux-aarch64 pdf=linux-arm64 cactus=manylinux2014_aarch64 lib=libonnxruntime.so pdflib=lib/libpdfium.so ;;
  Darwin-arm64) ort=osx-arm64 pdf=mac-arm64 cactus=macosx_11_0_arm64 lib=libonnxruntime.dylib pdflib=lib/libpdfium.dylib ;;
  MINGW*|MSYS*) ort=win-x64 pdf=win-x64 cactus=win_amd64 lib=onnxruntime.dll pdflib=bin/pdfium.dll ;;
  *) echo "This computer type is not supported yet: $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [ ! -s "runtime/$lib" ]; then
  base=https://github.com/microsoft/onnxruntime/releases/download/v$ORT/onnxruntime-$ort-$ORT
  if [ "$lib" = onnxruntime.dll ]; then
    get "$base.zip" "$tmp/ort.zip"; (cd "$tmp" && /c/Windows/System32/tar.exe -xf ort.zip)
  else
    get "$base.tgz" "$tmp/ort.tgz"; tar -xzf "$tmp/ort.tgz" -C "$tmp"
  fi
  cp -L "$tmp/onnxruntime-$ort-$ORT/lib/$lib" runtime/
fi
if [ ! -s "runtime/$(basename "$pdflib")" ]; then
  get "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$PDFIUM/pdfium-$pdf.tgz" "$tmp/pdfium.tgz"
  tar -xzf "$tmp/pdfium.tgz" -C "$tmp"
  cp "$tmp/$pdflib" runtime/
fi
# Only the engine is taken from the Python package, not the code that sends usage counts.
case "$lib" in *.dll) eyes=libcactus.dll ;; *.dylib) eyes=libcactus.dylib ;; *) eyes=libcactus.so ;; esac
if [ ! -s "runtime/$eyes" ]; then
  get "$CACTUS-$cactus.whl" "$tmp/cactus.zip"
  if [ "$eyes" = libcactus.dll ]; then
    (cd "$tmp" && /c/Windows/System32/tar.exe -xf cactus.zip)
  else
    unzip -q "$tmp/cactus.zip" -d "$tmp"
  fi
  cp "$tmp/cactus/$eyes" runtime/
  chmod 644 "runtime/$eyes"
fi
echo "Ready."
