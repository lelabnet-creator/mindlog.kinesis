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

## Changer de layout

Chaque écran garde les layouts qu'il a eus, chacun tel qu'il l'a laissé (`Ecran::change_layout`).

1. Le layout quitté est mis de côté entier : arbre, parts, colonnes, ordre, ou boîtes du plan libre.
2. Celui où l'on revient est remis à jour : les fenêtres parties en sortent, les nouvelles y entrent.
3. Le clavier ne change pas de fenêtre ; la bande défilante montre celle qui l'a.
4. Un changement de taille d'écran pendant l'absence est suivi.

La première fois, le layout se fait de ce qui se voit :

| De | Vers | Ordre |
|---|---|---|
| tuiles | tuiles | celui du layout quitté, comme Hyprland |
| tuiles | plan libre | chaque fenêtre garde la boîte de sa tuile, au pixel |
| plan libre | dwindle | l'ordre de lecture, chacune au plus près de sa place |
| plan libre | master, scrolling, monocle | l'ordre de lecture : par rangées, puis de gauche à droite |

Une fenêtre qui flotte par choix ou par règle n'y prend aucune part : elle flotte partout, à la même boîte. Revenue sur le plan libre, une fenêtre qui n'y était pas se pose à côté de celles qu'elle couvrirait.

`hl.dsp.layout({ name = … })` change tous les écrans, comme sous Hyprland. `kinesis.dsp.workspace.layout({ name = … })` n'en change qu'un, l'emporte sur les règles, et tient après un redémarrage.

La position de la vue sur le plan libre revient avec lui. Le zoom du plan tient au moniteur : il ne dépend d'aucun layout.

## Choix

- **Valeurs par défaut.** Celles d'Hyprland, que les duels vérifient : `master.ratio = 0.55`, `dwindle.smart_split = false`. Les valeurs de la spécification (0,60, `true`) sont des réglages.
- **Noms.** Le dossier reste `tuiles/`, les identifiants en français, les noms publics en anglais.
- **Mesures.** `cargo run --release -p kinesis-core --example mesures` ; les chiffres sont dans [mesures-dispositions.md](mesures-dispositions.md).
