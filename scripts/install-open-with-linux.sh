#!/usr/bin/env bash
# Universal File Opener (UFO) - Neo :: Linux "Open With" (.desktop) Installer
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
EXE_PATH="$PROJECT_DIR/target/release/ufo-neo"

if [ ! -x "$EXE_PATH" ]; then
    echo "Building release binary first..."
    (cd "$PROJECT_DIR" && cargo build --release)
fi

"$EXE_PATH" --register-open-with
echo "Done! UFO-Neo is now registered in your Linux 'Open With' file manager menu."
