#!/bin/sh
# Build the Leptos frontend with Trunk and run the Axum server.
# Usage: ./scripts/build.sh [port]
# Serves the app at http://127.0.0.1:<port> (default 3000).
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
PORT="${1:-3000}"
trunk build --release
PAWS_PORT="$PORT" cargo run --release -p paws-server
