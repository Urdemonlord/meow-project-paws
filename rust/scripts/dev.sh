#!/bin/sh
# Dev loop: Trunk serves the frontend with rebuild on change (port 8080),
# the Axum server is not used in this mode.
# Usage: ./scripts/dev.sh
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
trunk serve
