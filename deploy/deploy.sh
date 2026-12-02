#!/usr/bin/env bash
# Build a release binary for Linux and install it on a VPS prepared by theadoc-infra.
# Run from anywhere on a machine with Docker or Podman.
set -euo pipefail

usage="Usage: bash deploy/deploy.sh SSH_TARGET WORKSHOP_HOST LESSON_HOST"
target=${1:?$usage}
teacher_host=${2:?$usage}
lesson_host=${3:?$usage}
cd "$(dirname "$0")/.."

# Build locally, not on the VPS. Bookworm's glibc (2.36) is older than
# current Ubuntu's, so the binary runs there unchanged.
engine=$(command -v docker || command -v podman)
# build.rs bundles the workshop with esbuild from node_modules (a static
# Linux binary), so install the npm packages first.
"$engine" run --rm \
    --user "$(id -u):$(id -g)" \
    --volume "$PWD:/src" --workdir /src \
    --env npm_config_cache=/src/target/bookworm/npm-cache \
    docker.io/library/node:24-bookworm \
    npm ci
"$engine" run --rm \
    --user "$(id -u):$(id -g)" \
    --volume "$PWD:/src" --workdir /src \
    --env CARGO_HOME=/src/target/bookworm/cargo-home \
    --env CARGO_TARGET_DIR=/src/target/bookworm \
    docker.io/library/rust:1.91.1-bookworm \
    cargo build --locked --release --bin schule-theadoc

binary=target/bookworm/release/schule-theadoc
remote=$(ssh "$target" mktemp -d)
scp -q "$binary" deploy/install.sh "$target:$remote/"
ssh "$target" "bash $remote/install.sh $remote/schule-theadoc $teacher_host $lesson_host && rm -rf $remote"
