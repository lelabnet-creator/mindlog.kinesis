# Mesures de référence (P5)

Mesuré le 2026-12-29 07:07:48 UTC, par `cargo xtask measure` — rejouable à l'identique : la
commande réécrit ce fichier entier.

La machine d'essai : QEMU q35 sur KVM, quatre processeurs du poste, 2 Gio,
carte `virtio-gpu` 1280×800@60, noyau du poste, programmes lus dans son
`/usr`. Hyprland 0.57.2 built from branch v0.57.2 at commit 11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947 clean (VERSION: bump to 0.57.2). et Kinesis 0.1.0, chacun session complète de la même
machine, tour à tour, dans le même ordre — Hyprland d'abord, Kinesis
ensuite —, même terminal au démarrage (`kitty --config NONE -o cursor_blink_interval=0`), même bureau
(`hyprdesk start`, hyprdesk isolé : absent côté Hyprland, absent côté Kinesis), même
charge.

## L'écart de la machine

La carte de la machine est virtuelle : le rendu passe par llvmpipe, au
processeur. Les valeurs absolues du GPU — temps d'image, images perdues,
latence — ne sont pas celles du métal (RTX 3070, nvidia-open 620). Ce qui
tient ici, c'est la comparaison relative des deux compositeurs dans le
même environnement, la même charge, les mêmes gestes. Les six chiffres du
métal se prendront sur la vraie carte, avec la même charge rejouée par le
même scénario : le 99e centile de QUA-1 (6,9 ms à 144 Hz) se mesure là.

## Méthode

Un tour par compositeur, la même machine reconfigurée à l'identique, les
mêmes gestes dans le même ordre. Chaque chiffre se prend en trois
échantillons ; la médiane est le résultat. Deux secondes de stabilisation
précèdent chaque mesure.

1. **Temps d'image.** Sous la charge (voir la charge, en bas), le client
compteur du banc (`compteur`, une fenêtre d'essai qui propose son image
à chaque image) note l'instant de chaque image que le compositeur lui
laisse, pendant 18 s. Le temps d'image est la médiane des intervalles
entre deux images ; la fenêtre du compteur se coupe en trois tranches
de 6 s, ce sont les trois échantillons. Hyprland n'a aucun compteur
d'images que son IPC dise ; le compteur client est l'instrument qui
mesure les deux compositeurs pareil. Côté Kinesis, son propre compteur
(l'état de l'IPC, champ `images`) corrobore sur la même fenêtre de
temps.
2. **Images perdues.** Les mêmes intervalles : tout écart de plus de
25 ms — une fois et demie la période du mode 60 Hz de la carte — est
une image perdue. Le chiffre est le nombre de ces écarts par fenêtre
de 6 s, en médiane.
3. **Latence entrée→affichage.** Une frappe jouée par QEMU (la lettre
`a` dans le terminal ouvert au démarrage), puis des captures d'écran
QMP en rafale jusqu'à ce que les pixels changent : la première capture
changée, moins l'instant de la frappe. Chaque capture coûte son
écriture : le chiffre est une borne haute, la même pour les deux
compositeurs — la granularité de QMP est l'écart écrit ici.
4. **Processeur au repos.** Dans l'invité : utime + stime de
`/proc/<pid>/stat`, trois fenêtres de 2 s, session rendue à l'écran,
une fenêtre kitty ouverte, rien qui bouge. En % d'un processeur.
5. **Mémoire.** Dans l'invité : RSS et PSS de `/proc/<pid>/smaps_rollup`
du processus du compositeur, trois échantillons à une seconde
d'intervalle, au repos. La mémoire sous charge va aux détails.
6. **Démarrage.** Un démarrage d'échauffement (le cache des pages du
`/usr` prêté se remplit), puis trois démarrages mesurés : de
l'ouverture de QEMU à la première image sur l'écran — la première
capture avec assez de pixels allumés. Hyprland garde son logo de
démarrage là où Kinesis dessine le contour de ses écrans : l'un comme
l'autre allume l'écran dès sa première image. La machine s'arrête dès
l'image vue.

La charge : les vingt fenêtres kitty de QUA-1, ouvertes par l'interface
propre de chaque compositeur (`hyprctl` pour l'un, l'IPC pour l'autre,
même commande), puis déplacées en boucle par les mêmes gestes joués par
QEMU — maj + alt, bouton gauche pris sur une fenêtre, la souris la porte,
relâche, fenêtre suivante. Chaque drag la fait flotter, la pose, et la
remet en tuile là où elle tombe : tout l'écran redessine, le rangement se
remue. Hyprland tourne sans animations (la base de l'oracle), Kinesis avec
les siennes coupées d'une ligne ajoutée à sa configuration livrée : le
même dégât coûte la même composition.

| Chiffre | Hyprland | Kinesis | Verdict |
|---|---:|---:|---|
| temps d'image, sous charge | 16.0 ms | 13.0 ms | Kinesis bat |
| images perdues, par fenêtre de 6 s | 26.0  | 0.0  | Kinesis bat |
| latence frappe→écran, borne haute | 17.0 ms | 19.0 ms | égal |
| CPU au repos | 0.0 % | 0.0 % | égal |
| mémoire au repos, PSS | 214.1 Mio | 157.4 Mio | Kinesis bat |
| démarrage, première image | 11.5 s | 4.4 s | Kinesis bat |

Le verdict : égal à la tolérance près (10 % ; 25 % pour la latence, dont
la granularité de QMP écrase la précision), « Kinesis bat » quand il
descend davantage, « Kinesis perd » sinon.

## Détails

Les trois échantillons de chaque chiffre, dans l'ordre pris :

| | Hyprland | Kinesis |
|---|---|---|
| temps d'image (ms) | 16.0 / 16.0 / 16.0 | 13.0 / 13.0 / 13.0 |
| images perdues (par fenêtre de 6 s) | 26.0 / 26.0 / 7.0 | 0.0 / 0.0 / 1.0 |
| latence (ms) | 17.0 / 17.0 / 17.0 | 21.0 / 19.0 / 18.0 |
| CPU au repos (%) | 0.0 / 0.0 / 0.0 | 0.5 / 0.0 / 0.0 |
| mémoire au repos (ko) | 219271.0 / 219274.0 / 219266.0 | 161134.0 / 161133.0 / 161135.0 |
| CPU sous charge (%) | 1.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 |
| mémoire sous charge (ko) | 212346.0 / 212346.0 / 212346.0 | 187371.0 / 187371.0 / 187371.0 |
| démarrage (s) | 19.8 / 11.2 / 11.5 | 4.4 / 4.4 / 4.6 |
| images de l'IPC de Kinesis (images/s) | — | 78.5 |


- compteur d'images de Kinesis, sous la charge : 78.5 images/s — la corroboration
du compteur client.
- compteur d'images gelé au repos (QUA-1) : côté Kinesis NON gelé ; côté
Hyprland, rien à lire.
- hyprdesk isolé : absent côté Hyprland, absent côté Kinesis. Il ne tourne dans aucune : les six chiffres comparent les
compositeurs seuls. La section 1 le demande présent sur le
métal — l'écart est écrit ici, et le tour du métal le
gardera.

