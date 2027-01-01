# Crédits

Tout code repris d'un autre projet est listé ici, avec sa licence. Les textes
complets sont dans [LICENSES/](LICENSES).

| Projet | Licence | Ce que Kinesis en reprend |
|---|---|---|
| [Smithay](https://github.com/Smithay/smithay) | MIT | Dépendance. `crates/kinesis/src/{etat,entrees,protocoles}.rs` suivent la structure de son exemple `smallvil`, et `sortie.rs` la mise en place de `dmabuf` de `anvil`. Copyright (c) 2017 Victor Berger et Victoria Brekenfeld. |
| [Hyprland](https://github.com/hyprwm/Hyprland) | BSD-3-Clause | `crates/kinesis-config/src/noms.txt` : les noms de l'API `hl.*`, tirés de `hl.meta.lua` (0.57.2). `crates/kinesis-core/src/{tuiles/,voisinage.rs,ecran.rs}` : les règles de placement, réécrites en Rust d'après ses rangements `dwindle` et `master`, sa recherche de fenêtre voisine et ses états. `crates/hyprctl/src/main.rs` : les textes d'aide (`usage`) de son client `hyprctl` (0.57.2), repris tels quels — ils font partie du contrat. Copyright (c) 2022-2026, vaxerski. |
| [hyprland-protocols](https://github.com/hyprwm/hyprland-protocols) | BSD-3-Clause | `crates/kinesis/src/hyprland-input-capture-v1.xml` : la description du protocole `hyprland_input_capture_v1` (0.8), copiée telle quelle — c'est le contrat que les portails attendent. Copyright (c) 2025 Fl0w ; le texte de sa licence est dans le fichier. |
| [luna](https://github.com/goliajp/luna) | MIT ou Apache-2.0 | `crates/luna-core` : la crate `luna-core` 4.0.3 recopiée, avec des corrections du compilateur marquées « Kinesis: ». Copyright (c) 2026 GOLIA K.K. |
| [Noto](https://github.com/notofonts) | OFL-1.1 | `crates/kinesis/polices/` : les flèches, les tirets et les autres signes que la police intégrée (`noto-sans-mono-bitmap`, tirée de Noto Sans Mono) n'a pas, dessinés par `cargo xtask glyphs` depuis Noto Sans Mono, Noto Sans Symbols 2 et Noto Sans Math. Copyright 2022 The Noto Project Authors ; Copyright 2022 Google LLC. |
| frost (mindlog) | GPL-3.0-or-later | `crates/xtask/src/purity`, l'outil qui vérifie l'absence de C. |

## Idées, sans code

- [driftwm](https://github.com/malbiruk/driftwm) : le bureau sur plan infini (l'univers `pan` : la vue comme caméra, la fenêtre la plus proche dans une direction, les voisines poussées, la vue emmenée au bord, les lieux dits comme des espaces), l'élan, les favoris de lieu, l'essai imbriqué piloté par script.
- [Hyprland](https://github.com/hyprwm/Hyprland) : la référence de comportement et de compatibilité.

## Clavier

- **[kbvm](https://github.com/mahkoh/kbvm)** (MIT ou Apache-2.0) compile les dispositions XKB.
- **[libxkbcommon](https://github.com/xkbcommon/libxkbcommon)** (MIT) : `crates/xkbcommon` en reprend les règles d'état du clavier, réécrites en Rust d'après `src/state.c`, et l'API de sa crate Rust.
