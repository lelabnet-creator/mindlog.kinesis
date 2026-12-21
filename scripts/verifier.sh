#!/usr/bin/env bash
# La porte de vérification : la même au poste et avant une fusion.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
bash -n scripts/*.sh
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --locked --workspace
cargo test --locked --workspace --quiet
if command -v cargo-deny >/dev/null; then
    cargo deny --locked check --hide-inclusion-graph
else
    echo "cargo-deny absent : licences et failles non vérifiées" >&2
fi
# Rapport seul jusqu'à la preuve P6 (MLG-756), qui retire libxkbcommon.
cargo xtask purity --rapport | grep -v '^info:'
