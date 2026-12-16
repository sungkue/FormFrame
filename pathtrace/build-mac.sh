#!/bin/bash
# Build alongside the CLI. No system Python packages are changed.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $(uname -s) != Darwin || $(uname -m) != arm64 || $(sw_vers -productVersion | cut -d. -f1) -lt 14 ]]; then
  echo 'FormFrame Metal needs macOS 14+ and native Apple Silicon.' >&2
  exit 1
fi
out=target/release/pathtrace
mkdir -p "$out"
xcrun clang++ -std=c++17 -O3 -fobjc-arc -mmacosx-version-min=14.0 \
  -framework Foundation -framework Metal pathtrace/metal_host.mm -o "$out/worker-metal"
xcrun clang++ -std=c++17 -O3 -fblocks -dynamiclib -mmacosx-version-min=14.0 \
  pathtrace/travel.cpp -o "$out/travel.dylib"
python3 pathtrace/metal_shader.py > "$out/path.metal.tmp"
mv "$out/path.metal.tmp" "$out/path.metal"
if [[ ${1:-} == --compile-only || ${1:-} == --package ]]; then
  if ! xcrun metal --version >/dev/null 2>&1; then
    xcodebuild -downloadComponent MetalToolchain
  fi
  xcrun metal -std=metal3.1 -DFF_GUIDE=1 -DFF_LIGHTS=1 -DFF_SSS=1 -DFF_MEDIUM=1 -DFF_GLASS=1 \
    -c "$out/path.metal" -o "$out/path.air"
  if [[ ${1:-} == --compile-only ]]; then exit 0; fi
fi
if ! command -v cargo >/dev/null; then brew install rust; fi
cargo build --offline --release --target-dir target --bin formframe --bin ff-path
cp target/release/ff-path pathtrace/setup-mac.sh pathtrace/{render,prepare,atmosphere,exr,movie,temporal,test_temporal,setup_video,smoke,furnace,workspace,publish}.py "$out/"
if [[ ${1:-} == --package ]]; then
  target/release/formframe path --help
  file "$out/travel.dylib" "$out/worker-metal" "$out/ff-path" target/release/formframe | grep -c arm64 | grep -qx 4
  exit 0
fi
bash "$out/setup-mac.sh"
echo 'Run target/release/formframe shot shot.json --photoreal on'
