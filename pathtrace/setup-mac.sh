#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(uname -s) != Darwin || $(uname -m) != arm64 || $(sw_vers -productVersion | cut -d. -f1) -lt 14 ]]; then
  echo 'FormFrame Metal needs macOS 14+ and native Apple Silicon.' >&2
  exit 1
fi
command -v brew >/dev/null || { echo 'Install Homebrew first (https://brew.sh).' >&2; exit 1; }
brew install ffmpeg python@3.12
"$(brew --prefix python@3.12)/bin/python3.12" -m venv .venv
py=.venv/bin/python3
"$py" -m pip install --only-binary=:all: numpy opencv-python==4.10.0.84 opencolorio
"$py" setup_video.py --agx
# Homebrew's CPU-only build lacks the optional Metal device.
oidn=oidn-2.5.1.arm64.macos
if [[ ! -f runtime/$oidn/lib/libOpenImageDenoise_device_metal.2.5.1.dylib || ! -f runtime/$oidn/lib/libOpenImageDenoise.dylib ]]; then
  archive=$(mktemp)
  trap 'rm -f "$archive"' EXIT
  curl -fsSL "https://github.com/RenderKit/oidn/releases/download/v2.5.1/$oidn.tar.gz" -o "$archive"
  echo "98e0aca8e7ab69e9f4f0191582a500fd8b0d9085d68662f18ab6469e934a6efd  $archive" | shasum -a 256 -c -
  tar -xzf "$archive" -C runtime "$oidn/lib"
fi
"$py" - <<'PY'
from movie import filter_rgb
from pathlib import Path
import numpy as np, os
mode = os.getenv('FORMFRAME_PT_DENOISE', 'cpu')
if mode not in ('cpu', 'metal', 'off'):
    raise SystemExit('FORMFRAME_PT_DENOISE must be cpu, metal or off')
with filter_rgb(Path('runtime/oidn-2.5.1.arm64.macos/lib').resolve(), mode, 64, 64) as apply:
    assert np.isfinite(apply(np.full((64, 64, 3), .5, np.float32))).all()
PY
"$py" test_temporal.py --native
"$py" smoke.py
echo 'Metal checks passed.'
