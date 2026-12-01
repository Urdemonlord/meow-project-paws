#!/usr/bin/env bash
# Canonical way to build the Paws web frontend (Phase 18).
#
# singlestage's build script runs Tailwind over its component CSS.
# It looks for `tailwindcss` on PATH first, then downloads the latest
# v4 release from GitHub when it cannot find one. This script pins a
# local binary instead, so builds are reproducible and work offline:
#   ~/workspace/tailwindcss-v4.1.17
#   version: tailwindcss v4.1.17 (linux-x64 standalone)
#   sha256: cc115d9b6c4ede4e423bfea6a3cfc3f03e6c1702b7d910369b9540e2b4cf3860
#   (matches the release's published sha256sums.txt; singlestage
#   0.4.1 itself expects v4.1.17, see its build.rs TAILWIND_URL)
#
# Usage:
#   ./build-web.sh            # trunk build --release
#   ./build-web.sh --watch    # extra trunk flags pass through
#
# Deploy (later phase) must use this script, never a bare
# `trunk build`, or the build will depend on a GitHub download.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export SINGLESTAGE_TAILWIND_PATH="$HOME/workspace/tailwindcss-v4.1.17"
exec trunk build --release "$@"
