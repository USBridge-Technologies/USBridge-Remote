#!/bin/bash
# Prints the version of the Rust client: the one in client-rs/Cargo.toml, with
# the number of commits as its third number. So every build of newer sources is
# a newer version, and nobody has to raise it. "-alpha" only says how far it has
# been tried. crates/app/build.rs does the same for the client itself.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/client-rs/Cargo.toml" | head -1)"
commits="$(git -C "$ROOT" rev-list --count HEAD)"
echo "$version" | sed -E "s/^([0-9]+\.[0-9]+)\.[0-9]+/\1.$commits/"
