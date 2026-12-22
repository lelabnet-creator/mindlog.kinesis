#!/usr/bin/env bash
# La porte de vérification : la même au poste et avant une fusion.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
bash -n scripts/*.sh
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --locked --workspace
# Les suites ne dépendent pas l'une de l'autre : compilées ensemble, jouées en
# même temps, chacune dans son journal.
cargo test --locked --workspace --no-run
cargo test --locked -p luna-core --no-run
journaux=$(mktemp -d)
trap 'rm -rf "$journaux"' EXIT
declare -A suites
# Une durée ne se mesure pas pendant que tout le reste tourne, et les verdicts
# occupent assez la machine pour gêner les gestes : joués après, l'un puis
# l'autre.
apart=(verification:: it_rereads_itself_in_under_100_ms an_endless_loop_does_not_freeze_the_display)
cargo xtask purity >"$journaux/purity" 2>&1 &
purete=$!
for paquet in crates/*/; do
    paquet=$(basename "$paquet")
    cargo test --locked -p "$paquet" -- "${apart[@]/#/--skip=}" >"$journaux/$paquet" 2>&1 &
    suites[$paquet]=$!
done
echec=0
for paquet in "${!suites[@]}"; do
    if wait "${suites[$paquet]}"; then
        grep -h '^test result' "$journaux/$paquet" | sed "s/^/$paquet : /"
    else
        cat "$journaux/$paquet"
        echec=1
    fi
done
wait "$purete" || echec=1
cat "$journaux/purity"
cargo test --locked -p kinesis --test essais -- --test-threads=1 "${apart[@]}" || echec=1
[ "$echec" = 0 ]
if command -v cargo-deny >/dev/null; then
    cargo deny --locked check --hide-inclusion-graph
else
    echo "cargo-deny absent : licences et failles non vérifiées" >&2
fi
