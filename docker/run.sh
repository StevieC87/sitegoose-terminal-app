#!/bin/sh
# Run a command in the build box, as you (so files stay yours), with Rust's caches kept between runs.
# Usage: docker/run.sh <command…>     e.g. docker/run.sh cargo test --manifest-path src-tauri/Cargo.toml
cd "$(dirname "$0")/.." || exit 1
avail=$(df -Pk . | awk 'NR==2 {print int($4/1048576)}')
if [ "$avail" -lt 8 ]; then echo "Only ${avail} GB free on this disk; stopping before the build fills it (needs 8 GB)."; exit 1; fi
exec docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_TARGET_DIR=/target \
  -v "$PWD":/src -v sgt-target:/target -v sgt-registry:/opt/cargo/registry -v sgt-xwin:/tmp/.cache \
  -w /src sgt-build "$@"
