# Les dispositions de fenêtres

Ce que fait le moteur, et la règle retenue quand la spécification du 2027-01-01 et l'existant ne disent pas la même chose. Tickets MLG-872 à MLG-883 (DISP-1 à DISP-12).

## Qui fait quoi

| Rôle | Où | Ne connaît pas |
|---|---|---|
| Partager la place entre les fenêtres | `kinesis-core/src/tuiles/`, un fichier par layout | le clavier, ce qui flotte, Wayland |
| Un écran : tuiles, flottantes, plein écran, onglets, ordre du clavier | `kinesis-core/src/ecran.rs` | la caméra, Wayland |
| Le plan : écrans, cases, espaces spéciaux, univers | `kinesis-core/src/monde.rs` | le rendu, Wayland |
| Aimantation du plan libre | `kinesis-core/src/grappes.rs` | tout le reste |
| Ressorts | `kinesis-motion` | les fenêtres |
| Tailles des clients, `configure`, règles | `kinesis/src/fenetres.rs` | le partage |
| Rendu et entrées | `kinesis/src/rendu.rs`, `entrees.rs`, `gestes.rs` | le partage |

`kinesis-core` et `kinesis-motion` s'essaient sans compositeur ni carte graphique ; `purity.toml` leur interdit d'en dépendre.

## L'interface d'un layout

`tuiles::Disposition` est le trait que chaque layout remplit ; `Tuiles` ne lui parle qu'à travers lui. Un layout de plus : un fichier, une variante de `Tuiles`, un nom dans `Rangement`.

| Demandé | Dans le code |
|---|---|
| `add_window` | `open` (neuve), `receive` (venue d'ailleurs), `adopt` (déjà là sous un autre layout) |
| `remove_window` | `close` |
| `focus_window`, `update_viewport` | `focus`, avec sa raison : la bande défilante suit, ou non |
| `move_window`, `resize_window`, `swap_windows` | `move_window`, `resize`, `swap` |
| `compute_geometry` | `redistribute`, puis `tiles` et `content` |
| `handle_command` | `handle_message` |
| `hit_test` | `Tuiles::closest`, `Ecran::placements` |
| `snapshot`, `restore` | l'état est une valeur : `Clone`, et `serde` pour la session |

Le plan libre n'est pas un `Disposition` : ses fenêtres flottent, chacune avec sa boîte, et c'est l'écran qui les tient.

## Choix

- **Valeurs par défaut.** Celles d'Hyprland, que les duels vérifient : `master.ratio = 0.55`, `dwindle.smart_split = false`. Les valeurs de la spécification (0,60, `true`) sont des réglages.
- **Noms.** Le dossier reste `tuiles/`, les identifiants en français, les noms publics en anglais.
- **Mesures.** `cargo run --release -p kinesis-core --example mesures` ; les chiffres sont dans [mesures-dispositions.md](mesures-dispositions.md).
