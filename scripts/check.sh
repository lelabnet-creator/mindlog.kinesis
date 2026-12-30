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
# l'autre. Les machines virtuelles aussi : dix QEMU en même temps se gênent
# (trois de front passent). Et Firefox et OBS, qui occupent la carte
# pendant que d'autres essais la mesurent.
apart=(verification:: le_flou_ne_coule_pas_les_images it_rereads_itself_in_under_100_ms an_endless_loop_does_not_freeze_the_display a_configuration_does_not_run_forever an_endless_callback_is_cut_at_50_ms an_endless_callback_does_not_block_the_next_ones kill_stops_the_clicked_program portail:: vm::)
cargo xtask purity >"$journaux/purity" 2>&1 &
purete=$!
licences=
if command -v cargo-deny >/dev/null; then
    cargo deny --locked check --hide-inclusion-graph >"$journaux/licences" 2>&1 &
    licences=$!
fi
for paquet in crates/*/; do
    paquet=$(basename "$paquet")
    # Les machines virtuelles de xtask se jouent à la fin, une seule fois.
    cibles=()
    [ "$paquet" != xtask ] || cibles=(--lib --bins --test entree)
    cargo test --locked -p "$paquet" "${cibles[@]}" -- "${apart[@]/#/--skip=}" --skip=feuilles:: >"$journaux/$paquet" 2>&1 &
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
if [ -n "$licences" ]; then
    wait "$licences" || echec=1
    cat "$journaux/licences"
else
    echo "cargo-deny absent : licences et failles non vérifiées" >&2
fi
# Les mouvements comparés image par image : trois de front, sans rien d'autre.
cargo test --locked -p kinesis --test essais -- --test-threads=3 feuilles:: || echec=1
cargo test --locked -p kinesis --test essais -- --test-threads=1 "${apart[@]}" || echec=1
cargo test --locked -p kinesis-config -- --test-threads=1 "${apart[@]}" || echec=1
cargo test --locked -p xtask --test vm -- --test-threads=3 || echec=1
[ "$echec" = 0 ]
