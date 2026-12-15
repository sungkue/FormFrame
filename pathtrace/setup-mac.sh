#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(uname -s) != Darwin || $(uname -m) != arm64 || $(sw_vers -productVersion | cut -d. -f1) -lt 14 ]]; then
  echo 'FormFrame Metal needs macOS 14+ and native Apple Silicon.' >&2
  exit 1
fi
command -v brew >/dev/null || { echo 'Install Homebrew first (https://brew.sh).' >&2; exit 1; }
brew install open-image-denoise ffmpeg python@3.12
"$(brew --prefix python@3.12)/bin/python3.12" -m venv .venv
py=.venv/bin/python3
"$py" -m pip install --only-binary=:all: numpy opencv-python opencolorio
"$py" setup_video.py --agx
"$py" smoke.py
echo 'Metal checks passed.'
