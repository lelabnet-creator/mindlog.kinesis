# Kinesis

[English version](README.md)

[![Licence : GPL v3+](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)
![Rust 1.99+](https://img.shields.io/badge/Rust-1.99%2B-dea584)
![Wayland](https://img.shields.io/badge/Wayland-compositeur-73edc2)

**Se déplacer dans son espace de travail.** Kinesis est un compositeur Wayland
spatial, en Rust : l'écran devient une fenêtre sur un plan beaucoup plus vaste.
On ne change pas de bureau, on s'y déplace.

![Kinesis à 75 % : un écran virtuel et ses trois fenêtres rangées au milieu, ses voisins au bord de la vue](docs/images/plane.png)

> **Logiciel jeune.** Kinesis tourne dans une fenêtre, et en session complète
> dans une machine virtuelle. Il n'est pas encore validé comme session de tous
> les jours sur une vraie machine, NVIDIA compris. Il n'y a pas de paquet.
> À essayer, pas encore à adopter.

[L'idée](#lidée) · [hyprdesk](#kinesis-et-hyprdesk) · [Smithay](#kinesis-et-smithay) · [Hyprland](#compatible-avec-hyprland) · [Essayer](#essayer) · [État](#état)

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
- **Le mouvement tient en un réglage :** calme, vivant ou cinéma. La frappe
  n'attend jamais une animation, et une fenêtre immobile est parfaitement nette.

![L'atlas : trois écrans virtuels et leurs fenêtres, parmi les places libres du plan](docs/images/atlas.png)

## Kinesis et hyprdesk

[hyprdesk](https://github.com/jacquesh82/hyprdesk) est un bureau complet en
Rust : barre, dock, lanceur, widgets, notifications, réglages, écrans de
connexion et de verrouillage, portails. Il a été construit pour Hyprland. Ce
sont deux projets frères, qui se partagent le travail :

| | Rôle |
|---|---|
| **Kinesis** | Le compositeur : fenêtres, écrans, entrées, rendu, animations |
| **hyprdesk** | Le bureau : tout ce qui se voit et se clique autour des fenêtres |

Kinesis parle la langue que hyprdesk connaît déjà : la configuration Lua
`hl.*`, `hyprctl` et ses sockets. Dans une machine virtuelle d'où les
programmes d'Hyprland sont retirés, l'écran de connexion de hyprdesk tourne sur
Kinesis, accepte un mot de passe et ouvre le bureau.

![L'écran de connexion de hyprdesk sur Kinesis, dans une machine virtuelle sans Hyprland](docs/images/login-hyprdesk.png)

Les changements correspondants de hyprdesk ne sont pas encore dans une version
publiée. Le bureau pour Kinesis aura son propre paquet, **kinesis_desktop**,
tiré du même code ; hyprdesk reste le bureau pour Hyprland.

## Kinesis et Smithay

Kinesis est bâti sur [Smithay](https://github.com/Smithay/smithay), la
bibliothèque Rust de briques pour compositeurs Wayland. Smithay n'est pas un
compositeur, et Kinesis n'existerait pas sans elle.

| Vient de Smithay | Ajouté par Kinesis |
|---|---|
| Protocoles Wayland, surfaces, menus, sièges | Le plan, la caméra, les écrans virtuels, la navigation |
| Accès DRM/KMS et EGL, rendu GLES, suivi des dommages | Rangements, groupes, décors, flou, shaders, zoom sémantique, atlas |
| La base du gestionnaire de fenêtres XWayland | Configuration Lua, base de réglages, IPC, `hyprctl` |
| | Les protocoles que Smithay ne sert pas, écrits à la main |

Smithay est figé sur un commit de sa branche principale. Kinesis remplace aussi
deux bibliothèques C par du Rust : la crate `xkbcommon` est réécrite sur
[kbvm](https://github.com/mahkoh/kbvm), et les périphériques se lisent par
`evdev`. **Aucun C, C++ ni assembleur n'est compilé ou lié**, et
`cargo xtask purity` le vérifie ; seuls les pilotes graphiques du système sont
chargés à l'exécution.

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
| Rangements (`dwindle`, `master`, défilant, monocle, libre), groupes, espaces spéciaux | La validation sur une vraie machine, NVIDIA surtout |
| Zoom, atlas, favoris de lieu, fenêtres en veille, retour de session | Un paquet |
| Plusieurs écrans, branchement à chaud, haute densité, applications X11 | Le HDR sur un vrai écran HDR |
| Partage d'écran, verrouillage, gestes du pavé tactile, écran tactile, méthodes de saisie, éclairage nocturne (`wlsunset`, `gammastep`) | |

Ensuite : une extension du schéma de `kinesis.db` pour kinesis_desktop.

## Le dépôt

| Crate | Rôle |
|---|---|
| `kinesis` | Le compositeur : protocoles, rendu, shaders, entrées |
| `kinesis-core` | Plan, écrans, rangements ; ne connaît pas Wayland |
| `kinesis-motion` | Ressorts, élan, courbes |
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
