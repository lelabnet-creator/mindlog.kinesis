# Kinesis

[English version](README.md)

[![Licence : GPL v3+](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)
![Rust 1.99+](https://img.shields.io/badge/Rust-1.99%2B-dea584)
![Wayland](https://img.shields.io/badge/Wayland-compositeur-73edc2)

**Se déplacer dans son espace de travail.** Kinesis est un compositeur Wayland
spatial, en Rust : l'écran devient une fenêtre sur un plan beaucoup plus vaste.
On ne change pas de bureau, on s'y déplace.

![Kinesis à 75 % : un écran virtuel et ses trois fenêtres rangées au milieu, ses voisins au bord de la vue](docs/images/plane.png)

> **Logiciel jeune.** Kinesis tourne dans une fenêtre, en session complète dans
> une machine virtuelle et, depuis janvier 2027, en vraie session sur le poste
> de son auteur (NVIDIA). Un seul poste ne vaut pas validation, et aucun paquet
> n'est publié. À essayer, pas encore à adopter.

[L'idée](#lidée) · [Rangements](#rangements-et-îlots) · [kinesis_desktop](#kinesis-et-kinesis_desktop) · [Smithay](#kinesis-et-smithay) · [Hyprland](#compatible-avec-hyprland) · [Essayer](#essayer) · [État](#état)

## L'idée

Sur un bureau classique, les fenêtres s'empilent et les espaces de travail
portent des numéros. Dans Kinesis, chaque activité a un **lieu** : le code au
centre, la documentation à gauche, la supervision au-dessus. On retrouve une
application parce qu'on se souvient d'où elle est.

- **Les écrans virtuels ont une place fixe** sur un plan sans limites, et ne
  bougent jamais seuls. Le rangement automatique n'agit qu'à l'intérieur d'un
  écran.
- **La vue est une caméra.** Elle glisse librement, puis s'aimante sur l'écran
  le plus proche.
- **S'éloigner change ce que l'on voit.** De 150 % à 10 %, le texte des
  fenêtres laisse place aux titres, puis à une carte de l'ensemble.
- **L'atlas** (`Alt + A` dans le bac à sable) montre tous les écrans d'un coup,
  en miniatures vivantes. Une fenêtre s'y porte de l'un à l'autre.
- **Chaque moniteur a son univers :** une rangée, une grille, un plan sans bords
  ou un globe dont on fait le tour, avec son propre nombre d'écrans, comptés à
  partir de 1 :
  `hl.workspace_rule({ workspace = "m[DP-1]", universe = "globe", workspaces = 6 })`.
  Sur le plan sans bords, il n'y a plus d'écrans : les fenêtres flottent, la vue
  va partout, et les numéros sont des lieux où revenir.
- **Le mouvement tient en un réglage :** calme, vivant ou cinéma. La frappe
  n'attend jamais une animation, et une fenêtre immobile est parfaitement nette.

![L'atlas : trois écrans virtuels et leurs fenêtres, parmi les places libres du plan](docs/images/atlas.png)

![L'atlas d'un globe : les écrans font le tour d'une boule, l'actif devant](docs/images/globe.png)

## Rangements et îlots

Cinq rangements : `dwindle`, `master`, défilant, monocle et le plan libre.
Chaque écran a le sien (`Alt + Ctrl + L` passe au suivant), et retrouve chacun
tel qu'il l'a laissé.

- **Les tuiles respectent leurs fenêtres.** Tant qu'il y a la place, aucune ne
  descend sous la taille minimale que demande son programme. Quand le partage
  change, elles changent de taille ensemble, dans la même image.
- **Sur le plan libre, les fenêtres s'aimantent** entre elles, à la vue ou à une
  grille. Des traits montrent sur quoi elles s'alignent, et `Ctrl` tenu fait
  taire l'aimant.
- **Un îlot est un groupe de fenêtres avec un nom et une couleur** (`Alt + I`).
  Il se déplace d'un bloc, par son nom, et peut ranger ses fenêtres avec son
  propre rangement. Gardé, il revient plus tard avec ses fenêtres.
- **Une petite carte du plan** (`Alt + N`) montre ce qui est hors de la vue ; un
  clic y mène.

![Le plan libre : deux îlots, « code » rangé en master et « docs » ; la carte, dans le coin, en montre un troisième, hors de la vue](docs/images/islands.png)

Tout ce qu'on peut demander à un rangement est dans
[docs/DISPOSITIONS.md](docs/DISPOSITIONS.md).

## Kinesis et kinesis_desktop

**kinesis_desktop** est un bureau complet en Rust : barre, dock, lanceur,
widgets, notifications, réglages, écrans de connexion et de verrouillage,
portails. C'est le nouveau nom de **hyprdesk** : hyprdesk était la version qui
dépend d'Hyprland, kinesis_desktop est celle qui s'en passe. Les deux projets
frères se partagent le travail :

| | Rôle |
|---|---|
| **Kinesis** | Le compositeur : fenêtres, écrans, entrées, rendu, animations |
| **kinesis_desktop** | Le bureau : tout ce qui se voit et se clique autour des fenêtres |

| | hyprdesk (avant) | kinesis_desktop (maintenant) |
|---|---|---|
| Compositeur | Hyprland, installé à part | Kinesis, dans le même paquet |
| Besoin d'Hyprland | Oui | Non |
| Réglages | Fichiers Lua | `~/.config/kinesis/kinesis.db` |

Dans une machine virtuelle d'où les programmes d'Hyprland sont retirés, l'écran
de connexion tourne sur Kinesis, accepte un mot de passe et ouvre le bureau.

![L'écran de connexion du bureau sur Kinesis, dans une machine virtuelle sans Hyprland](docs/images/login-hyprdesk.png)

<sub>Prise le 27 décembre 2026, avant le nouveau nom.</sub>

Le code est toujours dans le [dépôt hyprdesk](https://github.com/jacquesh82/hyprdesk),
sous son ancien nom. Les versions publiées jusqu'ici, jusqu'à la 0.5.2, sont
hyprdesk, pour Hyprland ; kinesis_desktop les rejoint avec la 0.6.0. D'ici là,
`scripts/install_nightly_build.sh`, dans ce dépôt, le compile, Kinesis compris.

## Kinesis et Smithay

Kinesis est bâti sur [Smithay](https://github.com/Smithay/smithay), la
bibliothèque Rust de briques pour compositeurs Wayland. Smithay n'est pas un
compositeur, et Kinesis n'existerait pas sans elle.

| Vient de Smithay | Ajouté par Kinesis |
|---|---|
| Protocoles Wayland, surfaces, menus, sièges | Le plan, la caméra, les écrans virtuels, la navigation |
| Accès DRM/KMS et EGL, rendu GLES, suivi des dommages | Le moteur de rendu wgpu, rangements, groupes, décors, flou, shaders, zoom sémantique, atlas |
| La base du gestionnaire de fenêtres XWayland | Configuration Lua, base de réglages, IPC, `hyprctl` |
| | Les protocoles que Smithay ne sert pas, écrits à la main |

Smithay est figé sur un commit de sa branche principale. Kinesis remplace aussi
deux bibliothèques C par du Rust : la crate `xkbcommon` est réécrite sur
[kbvm](https://github.com/mahkoh/kbvm), et les périphériques se lisent par
`evdev`. **Aucun C, C++ ni assembleur n'est compilé ou lié**, et
`cargo xtask purity` le vérifie ; seuls les pilotes graphiques du système sont
chargés à l'exécution.

GLES dessine par défaut. Un second moteur de rendu, sur
[wgpu](https://github.com/gfx-rs/wgpu) et Vulkan, donne la même image :
`kinesis.config({ render = { backend = "wgpu" } })`, lu au démarrage de la
session. Il n'a pas encore tenu un vrai écran ; les mesures sont dans
[docs/WGPU.md](docs/WGPU.md).

## Compatible avec Hyprland

Kinesis est une réalisation à part et n'a pas besoin qu'Hyprland soit installé ;
les quelques noms et textes qu'il lui emprunte sont dans
[CREDITS.md](CREDITS.md). La compatibilité se mesure : le même scénario est joué sur un Hyprland 0.57.2
isolé et sur Kinesis, et les réponses sont comparées. Les écarts connus sont
listés un par un dans [docs/PARITE.md](docs/PARITE.md).

```sh
kinesis check ~/.config/hypr/hyprland.lua   # ce qui marche, ce qui est refusé
```

## Essayer

Il faut Rust 1.99 ou plus récent, `bubblewrap`, `kitty`, et une session Wayland
ouverte.

```sh
git clone https://github.com/lelabnet-creator/mindlog.kinesis
cd mindlog.kinesis
cargo xtask sandbox      # Kinesis dans une fenêtre, isolé de la session
cargo xtask demo         # joue le cahier de tests, scène par scène
cargo xtask vm           # Kinesis seul à l'écran d'une machine virtuelle (QEMU)
```

Dans le bac à sable : `Alt` + flèches change de fenêtre puis d'écran,
`Alt` + `Entrée` ouvre un terminal, `Alt` + `Q` ferme la fenêtre, `Alt` + `A`
ouvre l'atlas, `Alt` + `Origine` revient au départ.

Le bac à sable lit un fichier commenté, [kinesis.lua](kinesis.lua), appliqué dès
qu'on l'enregistre. Partout ailleurs, la configuration tient dans une seule
base, `~/.config/kinesis/kinesis.db`, et `kinesis lua` y range ton Lua :

```sh
kinesis lua inject ~/.config/hypr/hyprland.lua   # ce fichier et ses modules
kinesis lua edit                                 # l'ouvre dans l'éditeur
kinesis lua undo                                 # revient à celui d'avant
```

Une configuration fautive est refusée, avec son fichier et sa ligne, et ne
change rien.

Réglages, raccourcis, écrans et règles se déclarent aussi sans aucun Lua. Ils se
posent par-dessus lui, plusieurs à la fois s'il le faut : tous, ou aucun.

```sh
kinesis config set setting windows.border 4
kinesis config set bind "SUPER + T" '{"action": {"hl.dsp.exec_cmd": "kitty"}}'
kinesis config set monitor DP-1 '{"mode": "2560x1440@144", "scale": 1.25}'
kinesis config set window_rule calc '{"match": {"class": "calc"}, "float": true}'
kinesis config forget monitor DP-1               # le Lua reprend la main
kinesis config list > mine.json                  # et plus tard : kinesis config apply mine.json
kinesis config undo                              # reprend le dernier changement
```

Un écran mal réglé peut rester noir. Avec `--confirm-within 15`, l'ancien réglage
revient seul, sauf si `kinesis config confirm` est tapé à temps.

Ce qui bouge s'écrit en Lua, une procédure nommée par fonction. Une touche, un
événement ou une autre procédure l'appelle par son nom :

```sh
echo 'return function(n) hl.dispatch(hl.dsp.focus({ workspace = n })) end' > go.lua
kinesis proc create go go.lua --description "Va à un espace"
kinesis config set bind "SUPER + F2" '{"action": {"proc.go": 2}}'
kinesis proc list                                # et ce qui appelle chacune
kinesis proc edit go                             # changée pour tous d'un coup
kinesis proc history go                          # et : kinesis proc restore go LOT
```

Une procédure encore appelée ne s'en va pas, et aucune n'est remplacée sans
qu'on le dise.

Les sortes sont `setting`, `bind`, `monitor`, `window_rule`, `layer_rule`,
`workspace_rule`, `device`, `gesture`, `env` et `exec`. Sauf pour les réglages,
qui sont ceux de [kinesis.lua](kinesis.lua), les valeurs prennent les champs de
la fonction `hl.*` du même nom. Un programme fait de même par le socket que
nomme `KINESIS_SOCKET`, un JSON par ligne :
`{"configure": {"reason": "…", "changes": [{"kind": …, "name": …, "value": …}]}}`.

Un programme peut garder ses propres réglages dans la même base, sous son nom et
avec sa propre version de schéma, et être prévenu quand ils changent ;
`kinesis domain` les lit de partout. Les messages sont dans
[docs/KINESIS-DB.md](docs/KINESIS-DB.md).

## État

| Fonctionne, couvert par des essais | Pas encore là |
|---|---|
| Rangements (`dwindle`, `master`, défilant, monocle), plan libre, îlots, groupes, espaces spéciaux | La validation sur des machines variées |
| Zoom, atlas, un univers par moniteur, favoris de lieu, fenêtres en veille, retour de session | Un paquet publié |
| Plusieurs écrans, branchement à chaud, haute densité, applications X11 | Le HDR sur un vrai écran HDR |
| Partage d'écran, verrouillage, gestes du pavé tactile, écran tactile, méthodes de saisie, éclairage nocturne (`wlsunset`, `gammastep`) | Une vraie session dessinée par wgpu |

Ensuite : une extension du schéma de `kinesis.db` pour kinesis_desktop.

## Le dépôt

| Crate | Rôle |
|---|---|
| `kinesis` | Le compositeur : protocoles, rendu, shaders, entrées |
| `kinesis-core` | Plan, écrans, rangements ; ne connaît pas Wayland |
| `kinesis-motion` | Ressorts, élan, courbes |
| `kinesis-gpu` | Le moteur de rendu wgpu |
| `kinesis-config` | Le moteur Lua et les API `hl.*` et `kinesis.*` |
| `kinesis-base` | La base de réglages, sur [Turso](https://github.com/tursodatabase/turso) |
| `kinesis-ipc`, `hyprctl` | Les sockets de pilotage et la ligne de commande |
| `kinesis-banc`, `kinesis-amorce`, `xtask` | Banc d'essai, machine virtuelle, outils |

`scripts/check.sh` joue tout : format, analyse, essais, machines virtuelles,
pureté et licences. Les commentaires du code sont en anglais ; la
documentation, les commits et la plupart des identifiants sont en français.

Le détail des attendus est dans [docs/ATTENDUS.md](docs/ATTENDUS.md).

## Crédits et licence

GPL-3.0-or-later. Le code et les textes repris d'autres projets sont listés dans
[CREDITS.md](CREDITS.md), avec leurs licences. Le plan sans limites doit
beaucoup à [driftwm](https://github.com/malbiruk/driftwm). Kinesis n'est affilié
ni à Smithay, ni à Hyprland.
