# Cahier de tests de Kinesis

Une démonstration de ce qui est codé, fonction par fonction, à la date du
2026-12-27 (lots 1 à 5, et le lot 6 en cours). Chaque test dit le geste, ce qu'on
doit voir, et porte une case à cocher.

Ce fichier se lit **et** se joue : les blocs `demo` sont les gestes exécutés.

    cargo xtask demo              # tout, avec une question après chaque test
    cargo xtask demo E            # un chapitre
    cargo xtask demo DRI-3 A2     # un ticket, un test
    cargo xtask demo list         # ce qu'il contient
    cargo xtask demo --auto       # tout, sans question
    cargo xtask demo --headless   # sans fenêtre : seulement ce que la machine vérifie

Il faut `kitty`, dont les fenêtres servent aux tests.
Chaque test s'ouvre dans un bac à sable neuf, isolé de la session. Après les
gestes, la fenêtre reste ouverte pour essayer à la main, puis on répond
« conforme » ou « non conforme ». Le rapport et une capture par test vont
dans `target/cahier/<date>/rapport.md`.

**Taille de la fenêtre :** la session hôte range la fenêtre du bac parmi les
autres. La mettre en flottant ou en plein écran pour bien voir.

**Clavier du bac :** les raccourcis prennent `Alt`, parce que `Super`
appartient à la session hôte. Si l'un d'eux ne répond pas, la session hôte
l'intercepte peut-être.

## A. Fenêtres et espace (lot 1)

### A1 · Ouvrir et taper (BAS-2)

**À voir :** un terminal s'ouvre et prend le clavier. À la main : cliquer
dedans et taper ; `Alt + Entrée` en ouvre un autre, `Alt + Q` le ferme.

```demo
dire Un terminal s'ouvre et prend le clavier
ouvrir a #12343b
verifier fenetres 1
verifier active a
```

- [ ] Conforme

### A2 · Tuiles dwindle, puis master (RAN-1)

**À voir :** quatre fenêtres se partagent l'écran sans se couvrir ; en
`master`, une grande zone à gauche et une pile à droite ; de retour en
`dwindle`, aucune n'est perdue.

```demo
dire Dwindle : chaque fenêtre coupe la place d'une autre
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
ouvrir d #2a1f3b
verifier etat d tiled
dire Master : une grande à gauche, les autres empilées
faire hl.dsp.layout({ name = "master" })
pause 1.5
verifier reponse activeworkspace => tiledLayout: master
faire hl.dsp.layout({ name = "dwindle" })
verifier fenetres 4
```

- [ ] Conforme

### A3 · Naviguer et déplacer au clavier (ECR-4)

**À voir :** `Alt + flèches` change la fenêtre active (bord clair) ;
`Alt + Maj + flèches` la déplace.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
dire Alt et une flèche : l'autre fenêtre devient active
touches alt+gauche
verifier active a
touches alt+droite
verifier active b
retenir
dire Alt, Maj et une flèche : elle change de place
touches alt+maj+gauche
verifier bouge b
```

- [ ] Conforme

### A4 · Écrans virtuels (ECR-1)

**À voir :** la vue glisse vers l'écran 2, vide, puis revient. La fenêtre
envoyée sur l'écran 3 y est, et la vue la suit.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
dire Alt et 2 : la vue glisse vers l'écran 2
touches alt+2
verifier ecran 2
pause 1
touches alt+debut
verifier ecran 1
dire Alt, Maj et 3 : la fenêtre active part sur l'écran 3
touches alt+maj+3
verifier ecran 3
verifier active b
```

- [ ] Conforme

### A5 · Glisser la vue à la souris (ECR-3)

**À voir :** la vue suit la souris, puis se pose d'elle-même sur un écran,
sans saut. À la main : `Alt + glisser`, lancer la vue et l'arrêter en vol.

```demo
ouvrir a #12343b
faire hl.dsp.focus({ workspace = 2 })
ouvrir b #3b1f2b
dire Alt et glisser : la vue suit la main, puis se pose
promener 700 0
pause 1
```

- [ ] Conforme

### A6 · Flottant, plein écran, maximisé (FEN-1)

**À voir :** chaque état s'applique, et le quitter rend la place d'avant.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
retenir
dire Plein écran, puis retour
touches alt+f
verifier etat b fullscreen
pause 1
touches alt+f
verifier places
dire Maximisée, puis retour
faire hl.dsp.window.fullscreen({ mode = "maximized" })
verifier etat b maximized
pause 1
faire hl.dsp.window.fullscreen({ mode = "maximized" })
verifier places
dire Flottante, puis rangée
touches alt+v
verifier etat b floating
pause 1
touches alt+v
verifier etat b tiled
```

- [ ] Conforme

### A7 · Épingler (FEN-1)

**À voir :** la fenêtre épinglée reste à l'écran quand la vue change
d'écran virtuel.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
touches alt+v
faire hl.dsp.window.resize({ x = 420, y = 260 })
dire Épinglée, elle suit la vue d'un écran à l'autre
touches alt+p
faire hl.dsp.focus({ workspace = 2 })
pause 1.5
verifier ecran 2
verifier active b
```

- [ ] Conforme

### A8 · Dialogues et menus (FEN-2)

**À voir :** dans une application GTK ou Qt lancée depuis le bac, le
sélecteur de fichiers s'ouvre centré sur sa fenêtre, et un menu ouvert près
d'un bord ne dépasse pas de l'écran. Couvert aussi par
`cargo test -p kinesis --test essais dialogues`.

- [ ] Conforme

## B. Configuration et outils (lot 2)

### B1 · Réglages à chaud (SBX-4)

**À voir :** les marges, puis la bordure, changent aussitôt, sans relancer.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
retenir
dire Les marges grandissent
regler hl.config({ general = { gaps_in = 20, gaps_out = 60 } })
verifier bouge a
pause 1
dire La bordure active devient épaisse et rouge
regler hl.config({ general = { border_size = 8, col = { active_border = "rgb(e5484d)" } } })
verifier reponse getoption general:border_size => int: 8
pause 1
```

- [ ] Conforme

### B2 · Rechargement et faute de configuration (LUA-2)

**À voir :** une ligne fautive affiche une bannière avec le fichier et la
ligne ; les derniers réglages valides restent. La faute corrigée, la bannière
s'en va.

```demo
ouvrir a #12343b
dire J'enregistre une configuration avec une faute
configurer kinesis.config({ windows = { border = "épaisse" } })
verifier erreur oui
pause 3
dire Je corrige : la bannière disparaît
configurer -- corrigé
verifier erreur non
```

- [ ] Conforme

### B3 · Règles de fenêtre (LUA-4)

**À voir :** la fenêtre `regle` s'ouvre d'elle-même flottante, à la taille et
à la place dites par la règle.

```demo
configurer hl.window_rule({ match = { class = "regle" }, float = true, size = "500 260", move = "60 60" })
ouvrir a #12343b
dire Une règle fait flotter la prochaine fenêtre, en haut à gauche
ouvrir regle #3b1f2b
verifier etat regle floating
verifier etat a tiled
```

- [ ] Conforme

### B4 · hyprctl et notifications (IPC-1, IPC-4)

**À voir :** une notification rouge en haut de la vue ; dans le terminal,
`clients` décrit la fenêtre comme le ferait Hyprland.

```demo
ouvrir a #12343b
demander notify 3 4000 rgb(e5484d) Notification envoyée par hyprctl
demander clients
verifier reponse clients => class: a
verifier reponse version => 0.57.2
pause 2
```

- [ ] Conforme

### B5 · hyprdesk dans Kinesis (HYP-1)

**À voir :** barre, dock et fond de hyprdesk se dessinent, et répondent à la
souris et au clavier. Se joue isolé, sans toucher au démon de la session :
`cargo test -p kinesis --test essais hyprdesk`.

- [ ] Conforme

## C. Décor et rangements (lot 4)

### C1 · Arrondis, ombres, opacité, flou (REN-1)

**À voir :** des coins ronds, une ombre plus large, puis la fenêtre inactive
translucide. La fenêtre flottante laisse voir celle du dessous, floutée.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
dire Coins arrondis et ombre large
regler kinesis.config({ decoration = { rounding = 18, shadow = { range = 24 } } })
pause 1.5
dire Une fenêtre translucide floute ce qu'elle couvre
touches alt+v
faire hl.dsp.window.resize({ x = 520, y = 320 })
faire hl.dsp.window.center()
regler kinesis.config({ decoration = { active_opacity = 0.7, inactive_opacity = 0.85 } })
pause 2
verifier etat b floating
```

- [ ] Conforme

### C2 · Animation d'ouverture et mouvement réduit (REN-1, A11Y-1)

**À voir :** la première fenêtre s'ouvre en grandissant et en fondu ; avec le
mouvement réduit, la suivante apparaît d'un coup et la vue saute sans glisser.

```demo
dire Ouverture animée
ouvrir a #12343b
pause 1
dire Mouvement réduit : plus rien ne glisse
regler kinesis.config({ animations = { reduced_motion = true } })
ouvrir b #3b1f2b
faire hl.dsp.focus({ workspace = 2 })
verifier ecran 2
faire hl.dsp.focus({ workspace = 1 })
```

- [ ] Conforme

### C3 · Barres de titre (REN-2)

**À voir :** une bande avec le titre et deux boutons au-dessus de chaque
fenêtre. À la main : glisser par la bande, double-clic pour maximiser, bouton
pour fermer.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
retenir
dire Les barres de titre apparaissent
regler kinesis.config({ decoration = { title_bar = { enabled = true, height = 24, text_size = 14 } } })
verifier bouge a
pause 2
```

- [ ] Conforme

### C4 · Groupes en onglets (FEN-3, REN-2 bis)

**À voir :** deux fenêtres partagent une tuile, avec une barre d'onglets ;
l'onglet suivant montre l'autre. À la main : cliquer sur un onglet.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
touches alt+gauche
faire hl.dsp.group.toggle()
touches alt+droite
dire B rejoint le groupe de A
faire hl.dsp.window.move({ into_group = "left" })
verifier active b
pause 1.5
dire Onglet suivant
faire hl.dsp.group.next()
verifier active a
pause 1
```

- [ ] Conforme

### C5 · Espace spécial (FEN-3)

**À voir :** la fenêtre part dans l'espace spécial, qui se montre par-dessus
l'écran puis se cache.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
dire B part dans l'espace spécial
faire hl.dsp.window.move({ workspace = "special:magie", follow = false })
verifier active a
pause 1
faire hl.dsp.workspace.toggle_special("magie")
verifier active b
pause 1.5
faire hl.dsp.workspace.toggle_special("magie")
verifier active a
```

- [ ] Conforme

### C6 · Disposition défilante (RAN-2)

**À voir :** les fenêtres forment une bande de colonnes plus large que
l'écran ; la vue suit la colonne active.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
dire La bande défile avec la fenêtre active
faire hl.dsp.layout({ name = "scrolling" })
verifier reponse activeworkspace => tiledLayout: scrolling
pause 1
touches alt+gauche
touches alt+gauche
verifier active a
pause 1
```

- [ ] Conforme

### C7 · Loupe (A11Y-1)

**À voir :** l'écran grossit à 150 % puis 200 % autour du pointeur, sans
flou, et revient à 100 %.

```demo
ouvrir a #12343b
souris 0.2 0.15
dire La loupe grossit autour du pointeur
faire kinesis.dsp.zoom_in()
verifier zoom 1.5
faire kinesis.dsp.zoom_in()
verifier zoom 2
pause 1.5
faire kinesis.dsp.zoom_out()
faire kinesis.dsp.zoom_out()
verifier zoom 1
```

- [ ] Conforme

## D. Session quotidienne (lot 3)

### D1 · Diagnostic (OBS-1)

**À voir :** `target/debug/kinesis doctor` rend un rapport en six sections,
sans erreur, session ouverte ou non.

- [ ] Conforme

### D2 · Session complète en machine virtuelle (AFF-1, SBX-6)

**À voir :** `cargo xtask vm` ouvre une machine où Kinesis est seul maître de
l'écran et du clavier ; un terminal y répond.

- [ ] Conforme

### D3 · Applications X11 (X11-1)

**À voir :** une application X11 lancée dans le bac s'affiche nette, se range
comme les autres, et le copier-coller passe dans les deux sens avec une
fenêtre Wayland. Reste à juger : Steam et une application Java.

- [ ] Conforme

### D4 · Vraie carte graphique (P1, AFF-1, AFF-3, AFF-4)

**À voir :** depuis une console (`Ctrl + Alt + F3`), `cargo xtask session`
affiche un terminal sur l'écran réel, sans scintillement, et rend la main
après 30 secondes. Journal : `target/session.log`.

- [ ] Conforme

## E. Idées de driftwm (lot 5)

### E1 · Plan libre (DRI-1)

**À voir :** passer au plan libre ne bouge aucune fenêtre ; on les place
alors où l'on veut. Le retour aux tuiles n'en perd aucune.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
retenir
dire Plan libre : rien ne bouge, mais tout flotte
faire hl.dsp.layout({ name = "free" })
verifier etat a floating
verifier places
faire hl.dsp.window.resize({ x = 360, y = 240 })
glisser c 120 90
verifier bouge c
pause 1
dire Retour aux tuiles
faire hl.dsp.layout({ name = "dwindle" })
verifier etat c tiled
verifier fenetres 3
```

- [ ] Conforme

### E2 · Zoom net sous 100 % (DRI-2)

**À voir :** à 50 %, tout l'écran tient en plus petit, et le texte reste fait
de pixels francs, sans flou.

```demo
regler kinesis.config({ zoom = { steps = { 50, 75, 150, 200, 300 } } })
ouvrir a #12343b
ouvrir b #3b1f2b
dire La vue rétrécit jusqu'à 50 %
faire kinesis.dsp.zoom_out()
verifier zoom 0.75
faire kinesis.dsp.zoom_out()
verifier zoom 0.5
pause 2
```

- [ ] Conforme

### E3 · Aimant et grappes (DRI-3)

**À voir :** A, traînée près de B, s'y colle et s'aligne. Poussée, elle
emmène B ; tirée assez loin, elle se détache. À la main :
`Alt + Maj + glisser`, pour juger la sensation.

```demo
faire hl.dsp.layout({ name = "free" })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 320, y = 240 })
faire hl.dsp.window.move({ x = 80, y = 130 })
ouvrir b #3b1f2b
faire hl.dsp.window.resize({ x = 320, y = 240 })
faire hl.dsp.window.move({ x = 640, y = 110 })
faire hl.dsp.focus({ window = "class:a" })
dire A approche de B : elle s'y colle
glisser a 228 -16
retenir
pause 1
dire La grappe : B suit quand on pousse A
glisser a 60 60
verifier bouge b
retenir
pause 1
dire Tirée assez loin, A se détache
glisser a -240 30
verifier bouge a
```

- [ ] Conforme

### E4 · Favori de lieu (DRI-4)

**À voir :** après le désordre, `Alt + B` rend la vue gardée : chaque fenêtre
retrouve sa place, même partie sur un autre écran.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
retenir
dire Alt, Maj et B : je garde cette vue
touches alt+maj+b
dire Je mets le désordre
faire hl.dsp.window.move({ workspace = 3 })
faire hl.dsp.focus({ workspace = 1 })
touches alt+maj+gauche
verifier bouge c
pause 1
faire hl.dsp.focus({ workspace = 2 })
dire Alt et B : tout revient
touches alt+b
verifier ecran 1
verifier places
```

- [ ] Conforme

### E5 · Le favori survit au redémarrage (DRI-4)

**À voir :** Kinesis redémarre ; l'écran nommé est toujours là, et on y
retourne par son nom.

```demo
ouvrir a #12343b
faire hl.dsp.focus({ workspace = 4 })
ouvrir b #3b1f2b
faire kinesis.dsp.bookmark.save("atelier")
dire Kinesis redémarre
relancer
verifier reponse workspaces => (atelier)
faire kinesis.dsp.bookmark.go("atelier")
verifier ecran 4
```

- [ ] Conforme

### E6 · Fenêtre en veille (DRI-5)

**À voir :** l'application se ferme et laisse son image assombrie, avec
« En veille » ; ses voisines ne bougent pas. Un clic dessus la relance à la
même place.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
retenir
dire Alt et S : l'application se ferme, son image reste
touches alt+s
verifier veilleuses 1
verifier fenetres 1
pause 2
dire Un clic sur l'image la relance au même endroit
clic b
verifier veilleuses 0
verifier places
verifier active b
```

- [ ] Conforme

### E7 · Une image se déplace et se ferme (DRI-5)

**À voir :** l'image part sur l'écran 3 comme une fenêtre et s'y réveille ;
remise en veille puis fermée, elle disparaît et rien ne reste.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
touches alt+s
verifier veilleuses 1
dire L'image part sur l'écran 3, puis se réveille là-bas
touches alt+maj+3
verifier ecran 3
touches alt+maj+s
verifier veilleuses 0
verifier active b
touches alt+s
verifier veilleuses 1
dire Fermée, l'image disparaît
faire hl.dsp.window.close()
verifier veilleuses 0
verifier fenetres 1
```

- [ ] Conforme

### E8 · La session revient (DRI-6)

**À voir :** Kinesis redémarre ; les trois fenêtres reviennent chacune à sa
place, la flottante comprise, et la vue est sur l'écran où on l'avait
laissée. Les programmes repartent à neuf.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
touches alt+v
faire hl.dsp.window.resize({ x = 360, y = 240 })
ouvrir c #2b2f12
touches alt+maj+3
verifier ecran 3
retenir
pause 1
dire Kinesis redémarre
relancer
verifier fenetres 3
verifier veilleuses 0
verifier places
verifier ecran 3
verifier active c
dire Les fenêtres de l'écran 1 aussi sont revenues
touches alt+debut
verifier ecran 1
```

- [ ] Conforme

### E9 · Widgets (DRI-7)

**À voir :** B, fixée au plan par `Alt + Maj + P`, reste sur place quand la
vue part vers l'écran 2, et on la retrouve en revenant. Fixée à l'écran, elle
suit la vue. À la main : la déplacer par `Alt + Maj + glisser`.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
touches alt+v
faire hl.dsp.window.resize({ x = 380, y = 240 })
retenir
dire B est fixée au plan : elle reste derrière quand la vue s'en va
touches alt+maj+p
verifier places
touches alt+2
verifier ecran 2
verifier active aucune
pause 1.5
touches alt+1
verifier places
faire hl.dsp.focus({ window = "class:b" })
dire Fixée à l'écran, elle suit la vue
faire kinesis.dsp.window.anchor({ to = "screen" })
touches alt+2
verifier ecran 2
verifier active b
verifier bouge b
pause 1.5
```

- [ ] Conforme

### E10 · Bords et coins (DRI-8)

**À voir :** la souris posée contre le bord droit mène la vue à l'écran 2, le
bord gauche la ramène ; le coin en haut à gauche mène à l'écran 2. Les deux
sont éteints dans la configuration livrée (`edges`).

```demo
configurer kinesis.config({ edges = { scroll = true, corners = { top_left = "2" } } })
ouvrir a #12343b
touches alt+2
ouvrir b #3b1f2b
touches alt+1
verifier ecran 1
dire La souris se pose contre le bord droit
souris 0.9999 0.5
verifier ecran 2
souris 0.5 0.5
pause 1.5
dire Puis contre le bord gauche
souris 0 0.5
verifier ecran 1
souris 0.5 0.5
pause 1.5
dire Et dans le coin en haut à gauche
souris 0 0
verifier ecran 2
souris 0.5 0.5
```

- [ ] Conforme

## F. Ce qui ne se montre pas

Ces fonctions n'ont rien à voir à l'œil : un essai automatique les juge. Tout
se joue par `scripts/check.sh`, ou groupe par groupe avec
`cargo test -p kinesis --test essais <groupe>`.

| Fonction | Tickets | Groupe |
|---|---|---|
| Stockage, coupures, historique, export | STO-1 à 3 | `stockage` |
| Bac à sable Lua, `kinesis check` | LUA-3, LUA-5 | `configuration`, `verification` |
| Événements Hyprland, abonnement natif | IPC-2, IPC-3 | `evenements`, `abonnement` |
| Protocoles du bureau et restants | PRO-1, PRO-3 | `protocoles` |
| Capture d'écran et de fenêtre | PRO-2 | `capture` |
| Saisie, touches mortes | ENT-2 | `saisie` |
| Fenêtre de candidats | QUO-8 | `candidates` |
| Groupes comparés à Hyprland | QUO-9 | `groups_against_hyprland` |
| Souris sur la bande d'onglets | QUO-9 | `la_bande_des_onglets` |
| Barre cliquable sur chaque écran du plan | QUO-8 | `a_layer_answers` |
| Verrouillage qui survit à un plantage | SEC-1 | `protocoles` |
| Permissions | SEC-2 | `protocoles` |
| Moniteurs, échelle, rotation, miroir | AFF-2 | `moniteurs` |
| Focus et espaces d'un écran à l'autre | QUO-20 | `moniteurs::the_actions` |
| Flou des couches, comparé à Hyprland | QUO-20 | `protocoles::couches` |
| Synchronisation, VRR, affichage direct | AFF-3 à 5 | `synco`, `tearing`, `affichage` |
| Dix bits et HDR (aucun écran HDR ici) | AFF-6 | `couleurs` |
| Menus, bulles et lanceurs X11 | QUO-21 | `x11::menus` |
| Partage d'écran, enregistrement | QUO-16 | `portail::`, `capture::` |
| Presse-papiers (`cliphist`), glisser X11 ↔ Wayland | QUO-6, QUO-22 | `x11` |
| Vitesse de la souris, comparée à libinput | QUO-5 | `cargo test -p xtask --test vm the_mouse_goes` |
| Boutons du vrai hyprlock | QUO-7 | `protocoles::hyprlock` |
| Raccourcis : accords, appui long, clic, glisse | QUO-4 | `raccourcis` |
| Gestes, sur un pavé fabriqué par le noyau | QUO-4 | `gestes`, `cargo test -p xtask --test vm a_touchpad` |
| Veille, consoles, plantage, périphériques | AFF-1, ENT-1, SÛR-1 | `cargo test -p xtask --test vm` |

## G. Nos améliorations (lot 6)

### G1 · Fond en parallaxe (VIV-1)

**À voir :** les points du fond glissent quand la vue change d'écran, les plus
sombres moins vite que les autres. À l'arrêt, `images` ne monte plus.

```demo
dire La vue part à droite : deux couches de points, deux vitesses
touches alt+2
verifier ecran 2
pause 2
dire Et revient
touches alt+1
verifier ecran 1
```

- [ ] Conforme

### G2 · Gestes du pavé tactile (QUO-4)

**À voir :** trois doigts tirent la vue vers l'écran 2, qui suit la main ; un
geste trop court la laisse revenir. Trois doigts vers le haut mettent la
fenêtre en plein écran, et l'en sortent. Le pincement grossit la vue, puis la
rend. Sur un vrai pavé, les mêmes gestes se font à la main.

```demo
configurer hl.gesture({ direction = "horizontal", fingers = 3, action = "workspace" }) hl.gesture({ direction = "up", fingers = 3, action = "fullscreen" }) hl.gesture({ direction = "pinch", fingers = 2, action = "cursorZoom", mode = "live" }) hl.config({ gestures = { workspace_swipe_min_speed_to_force = 0 } })
ouvrir a #12343b
touches alt+2
ouvrir b #3b1f2b
touches alt+1
verifier ecran 1
dire Trois doigts vers la gauche, trop court : la vue revient
doigts 3 -80 0
verifier ecran 1
dire Plus loin : l'écran 2
doigts 3 -260 0
verifier ecran 2
dire Et retour
doigts 3 260 0
verifier ecran 1
dire Trois doigts vers le haut : plein écran, puis non
doigts 3 0 -200
verifier etat a fullscreen
doigts 3 0 -200
verifier etat a tiled
dire Deux doigts s'écartent : la loupe
doigts 2 0 0 2
verifier zoom 2
doigts 2 0 0 0.5
verifier zoom 1
```

- [ ] Conforme

### G3 · Menus des applications X11 (QUO-21)

**À voir :** une application Java, passée par X11, s'ouvre en tuile, sa barre
de menus entière. Le menu « Fichier » s'ouvre sous son titre, sa seconde ligne
se choisit à la souris, et il se ferme. Tout se passe sur l'écran 2, hors du
seul écran que X11 connaît. Il faut Java 11 ou plus.

```demo
touches alt+2
verifier ecran 2
lancer env -u WAYLAND_DISPLAY java {racine}/crates/kinesis/tests/essais/x11/Essai.java
verifier reponse j/clients => "title": "pret"
dire Un clic sur « Fichier »
clic 72 42
verifier reponse j/clients => "title": "ouvert"
pause 1
dire Puis sur la seconde ligne
clic 122 152
verifier reponse j/clients => "title": "seconde"
```

- [x] Conforme

### G4 · Partage d'écran sans Hyprland (QUO-16)

Pas de démonstration jouée : elle demande la vraie session, où
`cargo xtask session` ouvre Kinesis depuis une console, sans session Hyprland
ouverte à côté (sinon Kinesis lui laisse les portails, et le journal le dit).

**Avant :** installer `xdg-desktop-portal-wlr` et `obs-studio`, puis copier
`session/kinesis-portals.conf` dans `~/.config/xdg-desktop-portal/`. La session
Hyprland n'en est pas changée.

**À voir :** dans Firefox, une réunion partage l'écran, puis une seule
fenêtre ; une autre fenêtre passée devant ne se voit pas chez les autres ;
fermer la fenêtre arrête le partage. OBS montre l'écran, puis la fenêtre, et
s'arrête proprement. La capture et l'enregistrement de hyprdesk marchent.

- [ ] Conforme

### G5 · Vitre floutée d'une couche (QUO-20)

**À voir :** `fuzzel`, un lanceur, s'ouvre en vitre sombre. D'abord le texte du
terminal se lit net à travers ; puis la règle est posée, la même que celle de
hyprdesk pour sa barre, et il devient flou, sous la vitre seulement. Il faut
`fuzzel`. Les raccourcis d'un écran à l'autre se jugent sans l'œil (chapitre F) :
le bac n'a qu'un écran.

```demo
lancer kitty --class texte -o background=#12343b sh -c 'for i in $(seq 60); do echo "Kinesis montre ce texte derrière la vitre, ligne $i, encore et encore, jusqu au bord de la fenêtre et au delà"; done; sleep 600'
verifier reponse clients => class: texte
pause 1
dire La vitre, sans règle : le texte reste net
lancer fuzzel --background-color=10182066 --width=60 --lines=12
verifier reponse layers => launcher
pause 3
dire La règle de flou est posée
regler hl.layer_rule({ match = { namespace = "launcher" }, blur = true, ignore_alpha = 0.2 })
pause 3
```

- [ ] Conforme

### G6 · Fenêtre de candidats (QUO-8)

**À voir :** on tape « bon » dans un champ GTK. Les lettres restent soulignées,
et la liste des mots s'ouvre juste sous elles. Un clic sur « bonsoir » l'écrit
dans le champ, qui garde le clavier. Au second mot, la liste a suivi le
curseur. fcitx5 ferait de même ; une petite méthode de saisie d'essai le
remplace ici. Il faut GTK 4 et ses liaisons Python.

```demo
lancer {racine}/target/debug/candidats
lancer env GTK_IM_MODULE=wayland GDK_BACKEND=wayland python3 {racine}/crates/kinesis/tests/essais/clients/champ.py
verifier reponse j/clients => "title": "champ"
pause 1
dire On tape « bon » : la liste s'ouvre sous le curseur
touches b
touches o
touches n
pause 2
dire Un clic sur « bonsoir »
clic 120 160
verifier reponse j/clients => "title": "champ bonsoir"
pause 1
dire Un second mot : la liste a suivi le curseur
touches b
touches o
touches n
pause 3
```

- [ ] Conforme

### G7 · Groupes flottants et bande d'onglets (QUO-9)

**À voir :** « beta » rejoint le groupe d'« alpha » ; la molette sur la bande
change d'onglet. Le groupe se met à flotter, d'un bloc, puis revient. La bande
change d'allure à chaud, avec les réglages d'Hyprland : fonds de couleur, puis
onglets empilés. Enfin, un onglet tiré hors de la bande quitte le groupe, et la
fenêtre lâchée dessus y revient.

```demo
ouvrir alpha #3a2a4a
ouvrir beta #1b4a3a
faire hl.dsp.group.toggle()
faire hl.dsp.focus({ direction = "left" })
faire hl.dsp.window.move({ into_group = "right" })
ouvrir gamma #4a3a1b
faire hl.dsp.window.move({ out_of_group = "right" })
pause 1
dire La molette sur la bande change d'onglet
faire hl.dsp.focus({ direction = "left" })
souris 0.2 0.04
molette 1
pause 1
molette 1
dire Le groupe entier flotte, puis revient
faire hl.dsp.window.float({ action = "toggle" })
pause 1
faire hl.dsp.window.float({ action = "toggle" })
dire Des fonds de couleur, puis des onglets empilés
regler hl.config({ group = { groupbar = { gradients = true, height = 18, font_size = 11, gradient_rounding = 6 } } })
pause 2
regler hl.config({ group = { groupbar = { stacked = true } } })
pause 2
regler hl.config({ group = { groupbar = { stacked = false } } })
dire Tiré par son onglet, « alpha » quitte le groupe
glisser 480 34 480 400
pause 2
dire Lâchée sur le groupe, elle y revient
glisser alpha -600 0
pause 1
```

- [ ] Conforme

### G8 · Fermetures, fondus et bordures animés (QUO-10)

**À voir :** tout est ralenti exprès. Chaque fenêtre entre et repart avec son
style : elle grandit et rapetisse (popin), glisse depuis un bord (slide), se
déplie (gnome). Rien ne disparaît d'un coup. Le clavier passe d'une fenêtre à
l'autre : la bordure change de couleur peu à peu. Enfin, une bordure en
dégradé tourne sans s'arrêter.

```demo
regler hl.curve("douce", { type = "bezier", points = { { 0.2, 0.9 }, { 0.3, 1 } } })
regler hl.animation({ leaf = "windows", enabled = true, speed = 12, bezier = "douce", style = "popin 60%" })
regler hl.animation({ leaf = "fade", enabled = true, speed = 12, bezier = "douce" })
regler hl.animation({ leaf = "border", enabled = true, speed = 12, bezier = "douce" })
regler hl.config({ general = { border_size = 6, col = { active_border = "rgb(ffb454)", inactive_border = "rgb(3a4a6a)" } } })
dire Elle grandit, puis rapetisse en s'effaçant
ouvrir alpha #3a2a4a
pause 1
ouvrir beta #1b4a3a
pause 2
faire hl.dsp.window.close()
pause 2
dire Elle glisse depuis le bord, et y retourne
regler hl.animation({ leaf = "windows", enabled = true, speed = 12, bezier = "douce", style = "slide" })
ouvrir gamma #4a3a1b
pause 2
faire hl.dsp.window.close()
pause 2
dire Elle se déplie, et se replie
regler hl.animation({ leaf = "windows", enabled = true, speed = 12, bezier = "douce", style = "gnome" })
ouvrir delta #1b3a4a
pause 2
dire Le clavier passe : la bordure change peu à peu
faire hl.dsp.focus({ direction = "left" })
pause 2
faire hl.dsp.focus({ direction = "right" })
pause 2
dire Une bordure en dégradé, qui tourne
regler hl.config({ general = { col = { active_border = { colors = { "rgb(ffb454)", "rgb(4ad0ff)" }, angle = 45 } } } })
regler hl.animation({ leaf = "borderangle", enabled = true, speed = 40, bezier = "douce", style = "loop" })
faire hl.dsp.focus({ direction = "left" })
pause 4
```

- [ ] Conforme

### G9 · Coins traversés par la souris, et souris libérée (QUO-11)

**À voir :** « dessus » a de grands coins ronds. Quand le pointeur est dans un
coin coupé, là où l'on voit « dessous », c'est « dessous » qui prend le
clavier : sa bordure s'allume. Un peu plus à l'intérieur, c'est « dessus ».

À la main, avec un jeu ou une machine virtuelle qui retient la souris :
`ALT + Échap` la libère, un clic dans la fenêtre la lui rend.

```demo
regler hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 5, col = { active_border = "rgb(ffb454)", inactive_border = "rgb(3a4a6a)" } }, decoration = { rounding = 90 }, input = { follow_mouse = 1 } })
ouvrir dessous #1b4a3a
ouvrir dessus #3a2a4a
faire hl.dsp.window.float({ action = "on" })
faire hl.dsp.window.resize({ x = 400, y = 400 })
faire hl.dsp.window.center()
pause 2
souris 0.5 0.5
dire Au milieu : « dessus » a le clavier
pause 2
dire Dans le coin coupé : c'est « dessous »
faire hl.dsp.window.move({ x = 100, y = 100, window = "class:dessus" })
souris 0.5 0.95
pause 1
souris 107 107
pause 2
verifier reponse j/activewindow => dessous
dire Plus à l'intérieur : « dessus »
souris 300 300
pause 2
verifier reponse j/activewindow => dessus
```

- [ ] Conforme

### G10 · Fenêtre portée par le bord, session complète (QUO-12)

**À voir :** « b », tenue à la souris contre le bord droit, reste sous la main
pendant que la vue glisse vers l'écran 2, où elle se pose. Puis Kinesis
redémarre : le widget « horloge » revient à son point du plan, « b » sur
l'écran 2. Il faut `edges.scroll`, éteint dans la configuration livrée.

À la main : `Alt + Maj + glisser` jusqu'au bord ; ou, la fenêtre en main,
lâcher `Maj` et faire `Alt + 2`.

```demo
configurer kinesis.config({ edges = { scroll = true, delay = 400 } })
ouvrir horloge #3a2a4a
touches alt+v
faire hl.dsp.window.resize({ x = 300, y = 180 })
faire kinesis.dsp.window.anchor({ to = "plane" })
touches alt+2
ouvrir c #2b2f12
touches alt+1
ouvrir a #12343b
ouvrir b #3b1f2b
pause 1
dire « b » part vers l'écran 2, sans quitter la souris
porter b 0.7
verifier ecran 2
verifier active b
pause 1
retenir
dire Kinesis redémarre
relancer
verifier fenetres 4
verifier places
verifier ecran 2
dire Et le widget est à sa place, sur l'écran 1
touches alt+1
verifier ecran 1
```

- [ ] Conforme

### G11 · Plusieurs écrans (QUO-23)

Pas de démonstration jouée : le bac n'est qu'une fenêtre. La machine virtuelle
a joué toute la scène avec deux écrans ; il reste le poste.

**Avant :** fermer la session Hyprland, puis `cargo xtask session` depuis
Ctrl+Alt+F3. Les règles `hl.monitor` de `monitors.lua` se recopient dans
`kinesis.lua` : elles nomment les mêmes connecteurs.

**À voir :** les écrans s'allument à leur place, celui qui est debout est lu
debout, et celui que sa règle éteint reste noir. La souris passe de l'un à
l'autre, le focus la suit, une fenêtre tenue aussi. La barre et le fond sont
sur chacun ; verrouiller les couvre tous. Débrancher un écran cache ses
espaces, le rebrancher les ramène.

- [ ] Conforme

### G12 · Repères : crochets, onde, lueur (VIV-2)

**À voir :** une onde part de chaque fenêtre qui s'ouvre. Quand le clavier
change de fenêtre, quatre crochets se referment sur les coins de celle qui le
prend, puis s'effacent. « appel » sonne : une lueur orange bat trois fois
autour d'elle, puis reste, immobile, jusqu'à ce qu'on y aille.

À la main : chacun s'éteint dans `decoration.highlights` (`brackets`, `ripple`,
`glow`). Comme dans Hyprland, une fenêtre qui demande le clavier ne le prend
pas, sauf avec `misc.focus_on_activate`.

```demo
dire Une onde part de chaque fenêtre qui s'ouvre
ouvrir a #12343b
pause 1
lancer kitty --class appel --title appel -o window_alert_on_bell=yes -o background=#3b1f2b sh -c 'until [ -e $XDG_RUNTIME_DIR/sonne ]; do sleep 0.2; done; printf "\a"; exec sleep 600'
ouvrir c #2b2f12
verifier fenetres 3
pause 1
dire Des crochets se referment sur la fenêtre qui prend le clavier
faire hl.dsp.focus({ window = "class:a" })
pause 1.5
faire hl.dsp.focus({ window = "class:appel" })
pause 1.5
faire hl.dsp.focus({ window = "class:c" })
pause 1
faire hl.dsp.focus({ window = "class:a" })
dire « appel » sonne : une lueur l'entoure, a garde le clavier
lancer touch $XDG_RUNTIME_DIR/sonne
verifier reponse eval error(tostring(hl.get_active_workspace().has_urgent)) => true
verifier active a
pause 4
pause 2
dire On y va : la lueur s'éteint
faire hl.dsp.focus({ urgent_or_last = true })
verifier active appel
```

- [ ] Conforme

### G13 · Calme, Vivant, Cinéma (VIV-3)

**À voir :** les mêmes gestes trois fois : une fenêtre s'ouvre, la vue va à
l'écran voisin et revient, la fenêtre se ferme. En « lively », tout glisse ;
en « cinema », tout glisse plus lentement ; en « calm », chaque chose est là
d'un coup, et le fond ne fait plus deux couches.

À la main : en « calm », `Alt + glisser` mène toujours la vue, qui s'arrête
où on la lâche. Le réglage est `animations.level`.

```demo
ouvrir a #12343b
dire Vivant
regler kinesis.config({ animations = { level = "lively" } })
ouvrir b #3b1f2b
pause 1
touches alt+2
verifier ecran 2
pause 1.5
touches alt+1
pause 1.5
faire hl.dsp.window.close()
verifier fenetres 1
pause 1
dire Cinéma : la même chose, en prenant son temps
regler kinesis.config({ animations = { level = "cinema" } })
ouvrir b #3b1f2b
pause 1.5
touches alt+2
verifier ecran 2
pause 2
touches alt+1
pause 2
faire hl.dsp.window.close()
verifier fenetres 1
pause 1.5
dire Calme : rien ne glisse
regler kinesis.config({ animations = { level = "calm" } })
ouvrir b #3b1f2b
pause 1
touches alt+2
verifier ecran 2
pause 1
touches alt+1
verifier ecran 1
```

- [ ] Conforme

### G14 · Reculer du plan (ZOO-1)

**À voir :** la vue recule de 75 à 10 %. Chaque écran devient une carte avec
son numéro ; à partir de 50 %, le titre des fenêtres se lit au milieu, toujours
à la même taille. La barre éventuelle ne bouge pas. Un clic sur une fenêtre
lointaine y mène, à 100 %, net.

À la main : `Alt + -` recule, `Alt + =` approche, `Alt + 0` revient à 100 %. À
150 %, la vue suit la souris.

```demo
ouvrir a #12343b
touches alt+2
ouvrir b #3b1f2b
ouvrir c #2b3b1f
dire Un pas en arrière, puis un autre
faire kinesis.dsp.scale("out")
verifier recul 75
pause 1.5
faire kinesis.dsp.scale("out")
verifier recul 50
pause 1.5
faire kinesis.dsp.scale("out")
verifier recul 25
pause 2
faire kinesis.dsp.scale("out")
verifier recul 10
pause 2
dire Retour à 100 %, net
faire kinesis.dsp.scale(100)
verifier recul 100
pause 1.5
dire De plus près : la vue suit la souris
faire kinesis.dsp.scale("in")
verifier recul 150
souris 200 200
pause 1
souris 1000 600
pause 1
faire kinesis.dsp.scale(100)
verifier recul 100
```

- [ ] Conforme

### G15 · L'atlas (ZOO-2)

**À voir :** tous les écrans d'un coup, chacun à sa place, en miniatures
vivantes : l'horloge de l'écran 1 avance. La souris prend l'horloge et la porte
sur l'écran 2 ; la carte visée s'éclaire, les fenêtres se rangent, l'atlas reste
ouvert. Il se ferme ensuite sur l'écran actif.

À la main : `Alt + A` ouvre et ferme. Poser une fenêtre sur une place libre y
crée un écran ; un simple clic mène à ce qu'il touche.

```demo
lancer kitty --class horloge -o background=#12343b sh -c 'while :; do date +%T; sleep 1; done'
verifier fenetres 1
touches alt+2
ouvrir b #3b1f2b
faire kinesis.dsp.atlas()
pause 4
verifier reponse eval error(tostring(hl.get_window("class:horloge").workspace.id)) => 1
dire L'horloge passe sur l'écran 2
tirer 0.33 0.5 0.6 0.55
verifier reponse eval error(tostring(hl.get_window("class:horloge").workspace.id)) => 2
pause 3
faire kinesis.dsp.atlas()
verifier recul 100
verifier ecran 2
```

- [ ] Conforme

### G16 · L'entrée de l'écran de connexion (QUO-2)

Se joue au poste, par toi : l'installateur demande `sudo`. Il pose cinq
fichiers et ne touche à aucune entrée existante.

    cargo build --release -p kinesis -p hyprctl
    sudo session/install.sh

Se déconnecter, choisir « hyprdesk sur Kinesis ». Pour y retrouver tes écrans,
ton clavier et tes raccourcis, les ranger d'abord dans `kinesis.db` (scène G17) ;
sans cela, la configuration livrée sert.

**À voir :** hyprdesk démarre, barre comprise ; se déconnecter ramène à l'écran
de connexion ; l'entrée « hyprdesk » d'avant ouvre toujours Hyprland, sans rien
réparer. En cas d'ennui, `Ctrl + Alt + F3` donne une console, et le journal est
dans `~/.local/state/kinesis/session.log`.

L'écran de connexion reste sur Hyprland tant qu'il est installé. Sans lui,
Kinesis le porte (QUO-18) : se voit en machine virtuelle, photos comprises, avec
un hyprdesk de la branche `kinesis/installation-diagnostic`.

    KINESIS_PHOTOS=/un/dossier HYPRDESK_BINAIRE=/chemin/de/hyprdesk \
      cargo test -p xtask --test vm -- one_logs_in

Pour tout retirer : `sudo session/install.sh --remove`.

- [ ] Conforme

### G17 · Le Lua rangé dans kinesis.db (QUO-24)

Se joue dans un terminal, par toi : c'est ta configuration qui est copiée.
`~/.config/hypr` est lu, jamais modifié, et Hyprland ne voit rien changer.

    cargo build -p kinesis
    target/debug/kinesis lua inject ~/.config/hypr/hyprland.lua
    target/debug/kinesis lua list
    target/debug/kinesis check
    EDITOR=nano target/debug/kinesis lua edit
    target/debug/kinesis lua undo

**À voir :** `list` nomme tes fichiers ; `check` compte autant de raccourcis que
`kinesis check ~/.config/hypr/hyprland.lua`. Dans l'éditeur, une faute de frappe
est refusée avec son fichier et sa ligne, sans rien changer, et ton texte reste
dans le dossier indiqué. `undo` revient à la version d'avant.

Pour tout retirer : effacer `~/.config/kinesis/kinesis.db` et
`~/.config/kinesis/kinesis.db-wal`, Kinesis fermé.

- [ ] Conforme

### G18 · Déclarer sans Lua (QUO-25)

**À voir :** la bordure s'épaissit, puis `Alt + N` ouvre un terminal flottant,
alors qu'aucun fichier Lua ne le dit. Kinesis redémarre, rouvre les
deux fenêtres, et tout est encore là. L'annulation rend d'un coup la bordure d'avant et retire le raccourci.

À la main, depuis un terminal du bac : `kinesis config list` montre ce qui est
déclaré ; `kinesis config set setting windows.border 300` est refusé et dit
pourquoi.

```demo
ouvrir a #12343b
dire Une bordure, un raccourci et une règle, en une seule fois
declarer [{"kind":"setting","name":"windows.border","value":12},{"kind":"bind","name":"ALT + N","value":{"action":{"hl.dsp.exec_cmd":"kitty --class declaree"}}},{"kind":"window_rule","name":"flotter","value":{"match":{"class":"declaree"},"float":true}}]
verifier reponse getoption general:border_size => int: 12
touches alt+n
verifier fenetres 2
verifier etat declaree floating
pause 2
dire Après un redémarrage, tout est encore là
relancer
verifier reponse getoption general:border_size => int: 12
touches alt+n
verifier fenetres 3
verifier etat declaree floating
pause 2
dire Annuler rend tout d'un coup
declarer
verifier reponse binds => !key: N
pause 1
```

- [ ] Conforme

### G19 · Un programme range ses réglages dans kinesis.db (QUO-26)

**À voir :** un programme déclare ses propres réglages et épaissit la bordure du
même coup. Il passe ensuite à la version 2 de ses réglages. Kinesis redémarre :
la bordure et les réglages sont encore là. L'annulation rend la version 1.

Kinesis ne connaît pas le sens de ces réglages : rien ne change à l'écran, à part
la bordure. C'est au bureau de s'en servir (son dépôt, REGLAGES-PROG.6).

À la main, depuis un terminal du bac : `kinesis domain read desktop` les montre,
et `kinesis domain watch desktop` dit chaque changement.

```demo
ouvrir a #12343b
dire Un programme range ses réglages, et change la bordure du même coup
declarer {"reason":"cahier","changes":[{"kind":"setting","name":"windows.border","value":12}],"domains":{"desktop":{"version":1,"from":0,"values":{"bar":28}}}}
verifier domaine desktop => 1 {"bar":28}
verifier reponse getoption general:border_size => int: 12
pause 2
dire Il passe à la version 2 : la valeur change de nom
declarer {"reason":"cahier","changes":[{"kind":"setting","name":"windows.border","value":4}],"domains":{"desktop":{"version":2,"from":1,"values":{"bar":null,"bar.height":28}}}}
verifier domaine desktop => 2 {"bar.height":28}
pause 2
dire Après un redémarrage, tout est encore là
relancer
verifier domaine desktop => 2 {"bar.height":28}
verifier reponse getoption general:border_size => int: 4
pause 2
dire Annuler rend la version 1, et la bordure qui allait avec
declarer
verifier domaine desktop => 1 {"bar":28}
verifier reponse getoption general:border_size => int: 12
pause 1
```

- [ ] Conforme

### G20 · Un mauvais réglage revient seul (QUO-30)

**À voir :** la bordure devient énorme, et personne ne confirme : elle revient
seule après 3 secondes. La fois suivante, elle est confirmée et reste, même
quand un autre réglage revient seul à côté.

Dans le bac, la fenêtre de l'hôte ne change pas de taille : la bordure tient ici
la place de l'écran. Le vrai retour d'un écran, éteint ou dans un autre mode, est
vu en machine virtuelle.

À la main, sur un vrai Kinesis :
`kinesis config set monitor NOM '{"scale": 3}' --confirm-within 15`, puis ne rien
faire. `kinesis config confirm` le garde.

```demo
ouvrir a #12343b
dire Une bordure énorme, et personne pour confirmer
declarer {"reason":"cahier","confirm_within":3,"changes":[{"kind":"setting","name":"windows.border","value":60}]}
verifier reponse getoption general:border_size => int: 60
verifier reponse getoption general:border_size => !int: 60
pause 1
dire Confirmée, elle reste
declarer {"reason":"cahier","confirm_within":2,"changes":[{"kind":"setting","name":"windows.border","value":12}]}
confirmer
declarer {"reason":"cahier","confirm_within":3,"changes":[{"kind":"setting","name":"windows.gaps_in","value":40}]}
verifier reponse getoption general:gaps_in => 40
verifier reponse getoption general:gaps_in => !40
verifier reponse getoption general:border_size => int: 12
pause 1
```

- [ ] Conforme

### G21 · L'éclairage nocturne (QUO-27)

**À voir :** l'image devient chaude, le blanc tire vers l'orange, comme le soir
avec `wlsunset`. Quelques secondes plus tard le programme se ferme, et les
couleurs d'avant reviennent.

Dans le bac, c'est le dessin qui change les couleurs. En session, c'est la carte
elle-même : vu en machine virtuelle sur une carte qui a une table. Les captures
gardent les vraies couleurs, comme sous Hyprland.

À la main, sur un vrai Kinesis : `wlsunset -t 3000 -T 3001 -S 06:00 -s 18:00`,
puis Ctrl + C. Il faut `wlsunset`.

```demo
ouvrir a #f2efe6
ouvrir b #6a8fc0
verifier couleurs none
pause 1.5
dire La nuit tombe
lancer wlsunset -t 3000 -T 3001 -S 06:00 -s 18:00 & echo $! > "$XDG_RUNTIME_DIR/nuit"; wait
verifier couleurs drawing
pause 5
dire Le programme se ferme : les couleurs reviennent
lancer kill $(cat "$XDG_RUNTIME_DIR/nuit")
verifier couleurs none
pause 1
```

- [ ] Conforme

### G22 · Les flèches, les tirets et les apostrophes (QUO-29)

**À voir :** l'annonce en haut montre « → », « ’ », « — » et « ✓ » tels quels ;
la seconde montre une case vide à la place du signe japonais, jamais un « ? ».
Puis la barre de titre de la fenêtre montre elle aussi ses signes.

```demo
ouvrir ete-→-hiver-—-notes… #12343b
dire Une annonce avec une flèche
demander notify 1 5000 0 Alt + → : l’écran suivant — ✓
pause 4
dire Un signe inconnu devient une case vide
demander notify 1 5000 0 Un signe inconnu : 日
pause 4
demander dismissnotify
dire Les barres de titre montrent les mêmes signes
regler kinesis.config({ decoration = { title_bar = { enabled = true, height = 24, text_size = 14 } } })
pause 3
verifier fenetres 1
```

- [ ] Conforme

### G23 · Des procédures qui s'appellent par leur nom (QUO-31)

**À voir :** la même touche mène d'abord à l'écran 2, puis à l'écran 3 : la
procédure qu'elle appelle n'a pas changé, celle que cette dernière appelle, si.
Après un redémarrage, tout est encore là. Annuler ramène à l'écran 2.

À la main, depuis un terminal du bac : `kinesis proc list` les montre avec ce qui
les appelle, et `kinesis proc forget aller` est refusé tant que `mode` l'appelle.

```demo
ouvrir a #12343b
dire Une touche appelle « mode », qui appelle « aller »
declarer {"reason":"cahier","changes":[{"kind":"procedure","name":"mode","value":{"description":"Change d'écran","lua":"return function() proc.aller(2) end"}},{"kind":"procedure","name":"aller","value":{"description":"Va à un écran","lua":"return function(n) hl.dispatch(hl.dsp.focus({ workspace = n })) end"}},{"kind":"bind","name":"ALT + n","value":{"action":"proc.mode"}}]}
touches alt+n
verifier ecran 2
pause 1.5
faire hl.dsp.focus({ workspace = 1 })
dire « aller » change : « mode » s'en sert aussitôt
declarer {"reason":"cahier","overwrite":true,"changes":[{"kind":"procedure","name":"aller","value":{"description":"Va un écran plus loin","lua":"return function(n) hl.dispatch(hl.dsp.focus({ workspace = n + 1 })) end"}}]}
touches alt+n
verifier ecran 3
pause 1.5
dire Après un redémarrage, tout est encore là
relancer
touches alt+n
verifier ecran 3
faire hl.dsp.focus({ workspace = 1 })
dire Annuler rend celle d'avant
declarer
touches alt+n
verifier ecran 2
pause 1
```

- [ ] Conforme

### G24 · La grille sous les écrans (ESSAI-5)

**À voir :** à 100 %, rien ne change. Dès qu'on recule, un trait fin passe au
milieu de chaque intervalle, sous les cartes, places libres comprises. L'atlas
le montre aussi.

```demo
ouvrir a #12343b
touches alt+2
ouvrir b #3b1f2b
dire À 100 %, pas de grille
pause 1.5
dire Un pas en arrière : la grille se devine, puis se voit
faire kinesis.dsp.scale("out")
verifier recul 75
pause 2
faire kinesis.dsp.scale("out")
verifier recul 50
pause 2
faire kinesis.dsp.scale(100)
verifier recul 100
dire Dans l'atlas aussi
faire kinesis.dsp.atlas()
pause 3
faire kinesis.dsp.atlas()
verifier recul 100
```

- [ ] Conforme

### G25 · Plan libre : la vue reste où on la lâche (ESSAI-6)

**À voir :** en plan libre, `Alt` + glisser promène la vue, et elle reste là où
la main la laisse. Une fenêtre s'ouvre devant les yeux. Activer une fenêtre hors
champ la ramène dans la vue. Aller à l'écran où l'on est déjà recentre tout, et
les tuiles aussi. La scène finit en plan libre, pour essayer à la main ; avec
les tuiles, la vue revient toujours à sa case. Deux gestes : `Alt` + glisser
mène **la vue**, toutes les fenêtres avec elle ; `Alt` + `Maj` + glisser porte
**une fenêtre**. Deux fenêtres qui se touchent font une grappe (E3) : elles
partent ensemble, sauf si l'on éloigne l'une de l'autre. Kinesis en fenêtre ne
voit jamais `Super` + glisser : la session hôte le prend pour elle.

```demo
ouvrir a #12343b
faire hl.dsp.layout({ name = "free" })
retenir
verifier reponse eval error("x=" .. hl.get_window("class:a").at.x) => x=22
dire La vue part, et ne revient pas
promener -500 -300
promener -500 -300
promener -500 -300
pause 1.5
verifier places
verifier reponse eval error("x=" .. hl.get_window("class:a").at.x) => x=-
dire Une fenêtre s'ouvre là où l'on regarde
ouvrir b #3b1f2b
verifier active b
pause 1.5
dire Activer la première la ramène dans la vue
faire hl.dsp.focus({ window = "class:a" })
verifier active a
verifier reponse eval error("x=" .. hl.get_window("class:a").at.x) => !x=-
pause 1.5
dire Aller à l'écran 1 recentre la vue
faire hl.dsp.focus({ workspace = 1 })
verifier reponse eval error("x=" .. hl.get_window("class:a").at.x) => x=22
pause 1.5
dire Avec les tuiles, la vue revient à sa case
faire hl.dsp.layout({ name = "dwindle" })
verifier etat a tiled
verifier fenetres 2
pause 1.5
faire hl.dsp.layout({ name = "free" })
dire Écartées, une fenêtre se porte seule
faire hl.dsp.focus({ window = "class:b" })
faire hl.dsp.window.resize({ x = 320, y = 220 })
faire hl.dsp.window.move({ x = 90, y = 110 })
faire hl.dsp.focus({ window = "class:a" })
faire hl.dsp.window.resize({ x = 320, y = 220 })
faire hl.dsp.window.move({ x = 640, y = 320 })
glisser a 60 -80
verifier reponse eval error("a=" .. hl.get_window("class:a").at.x) => a=700
verifier reponse eval error("b=" .. hl.get_window("class:b").at.x) => b=90
pause 1
dire À toi : Alt glisse la vue, Alt + Maj une fenêtre
```

- [ ] Conforme

### G26 · Monocle : une fenêtre à la fois (ESSAI-8)

**À voir :** une seule fenêtre se montre, à la taille de la zone. `cyclenext` et
`cycleprev` passent à la suivante et à la précédente, en boucle. Fermer celle
qu'on voit rend celle d'avant. Le retour aux tuiles n'en perd aucune.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
dire Monocle : seule la dernière se voit
faire hl.dsp.layout({ name = "monocle" })
verifier active c
pause 1.5
dire La suivante, en boucle
faire hl.dsp.layout("cyclenext")
verifier active a
pause 1
dire Puis la précédente
faire hl.dsp.layout("cycleprev")
verifier active c
pause 1
dire Retour aux tuiles
faire hl.dsp.layout({ name = "dwindle" })
verifier etat a tiled
verifier fenetres 3
```

- [ ] Conforme

### G27 · Barres à la Windows et à la macOS, bords à tirer (ESSAI-12)

**À voir :** des signes à droite et le titre à gauche, puis des feux à gauche et
le titre au milieu ; la bande ne cache rien de la fenêtre. À la main : passer
sur un bord ou un coin d'une fenêtre, la flèche le dit, et le tirer change la
taille.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
retenir
dire Des signes à droite, le titre à gauche
regler kinesis.config({ windows = { resize_on_border = true }, decoration = { title_bar = { enabled = true, height = 34, button_style = "symbol", button_size = 32, title_align = "left", buttons = { "close", "maximize", "minimize" }, minimize_command = "true" } } })
verifier bouge a
pause 2
dire Des feux à gauche, le titre au milieu
regler kinesis.config({ decoration = { title_bar = { button_style = "lights", buttons_side = "left", button_size = 14, title_align = "center" } } })
pause 2
```

- [ ] Conforme

### G28 · Un univers par moniteur

**À voir :** six écrans en grille, trois par ligne : à droite de l'écran 1 vient
le 2, au-dessous du 2 le 5. Puis les mêmes sur un globe : à gauche du 4 on arrive
au 6. L'atlas montre alors une boule, l'écran actif devant.

À la main : `Alt + A` ouvre l'atlas ; un clic sur un écran de la boule y mène.

```demo
regler hl.workspace_rule({ workspace = "m[*]", universe = "grid", workspaces = 6, columns = 3 })
ouvrir a #12343b
dire À droite, puis au-dessous
faire kinesis.dsp.workspace.beside({ direction = "right" })
verifier ecran 2
pause 1
faire kinesis.dsp.workspace.beside({ direction = "down" })
verifier ecran 5
ouvrir b #3b1f2b
pause 1
dire Un globe : on en fait le tour
regler hl.workspace_rule({ workspace = "m[*]", universe = "globe", workspaces = 6, columns = 3 })
faire kinesis.dsp.workspace.beside({ direction = "left" })
verifier ecran 4
pause 1
faire kinesis.dsp.workspace.beside({ direction = "left" })
verifier ecran 6
pause 1
faire kinesis.dsp.atlas()
pause 4
faire kinesis.dsp.atlas()
verifier ecran 6
```

- [ ] Conforme

### G29 · Le plan infini (MLG-849)

**À voir :** plus d'écrans : un seul plan, que la vue parcourt comme une caméra.
Les fenêtres flottent, et la nouvelle se range à côté de celle qu'elle
couvrirait. `Alt + 2` mène à un lieu du plan, à droite du premier. Le clavier va
ensuite de fenêtre en fenêtre et la vue le suit ; l'atlas les montre toutes.

À la main : `Alt + Maj` et le bouton gauche portent une fenêtre ; tenue près d'un
bord de l'écran, elle emmène la vue. Agrandir une fenêtre collée à une autre
pousse sa voisine.

```demo
regler hl.workspace_rule({ workspace = "m[*]", universe = "pan", workspaces = 4 })
ouvrir a #12343b
ouvrir b #3b1f2b
pause 1
dire Un lieu plus à droite, sur le même plan
touches alt+2
verifier ecran 2
ouvrir c #2b3b1f
pause 1
dire Encore plus loin : le plan ne finit pas
faire kinesis.dsp.workspace.beside({ direction = "right" })
faire kinesis.dsp.workspace.beside({ direction = "right" })
pause 1
dire Tout voir, où que ce soit
faire kinesis.dsp.atlas()
pause 3
faire kinesis.dsp.atlas()
touches alt+1
verifier ecran 1
```

- [ ] Conforme

### G30 · Les doigts sur le plan infini (MLG-852)

**À voir :** sans rien écrire dans la configuration, trois doigts mènent la vue
en biais, et elle continue un peu quand ils se lèvent. Pincer à trois doigts
recule du plan, et ce qui est sous la souris y reste ; trois doigts mènent
encore la vue de loin. Écarter les doigts s'arrête à 100 %.

À la main, sur un vrai pavé : tenir les doigts immobiles avant de les lever, la
vue reste là. Pincer à deux doigts sur le fond recule du plan ; sur une page de
navigateur, la page seule grossit. Un geste de la configuration, comme trois
doigts vers le haut, garde son effet.

```demo
regler hl.workspace_rule({ workspace = "m[*]", universe = "pan", workspaces = 4 })
ouvrir a #12343b
ouvrir b #3b1f2b
pause 1
dire Trois doigts mènent la vue en biais, avec leur élan
doigts 3 -200 -120
pause 1
doigts 3 200 120
pause 1
dire Pincer recule du plan, autour de la souris
souris 0.7 0.4
doigts 3 0 0 0.4
pause 1
dire De loin aussi, trois doigts mènent la vue
doigts 3 -150 60
pause 1
dire Écarter les doigts s'arrête à 100 %
doigts 3 0 0 6
pause 1
touches alt+1
verifier ecran 1
```

- [ ] Conforme

### G31 · La vue va à la fenêtre demandée (MLG-858, MLG-859)

À la main, sur un plan infini, avec un second écran en tuiles : laisser une
fenêtre à moitié hors de la vue, puis l'appeler par un raccourci, par la barre
et par son numéro. **À voir :** elle vient au milieu, même si la souris est
dessus. Un clic sur elle ne fait rien bouger ; `SUPER + C` la met au milieu sans
déplacer ses voisines. Glisser une fenêtre depuis l'autre écran et la lâcher sur
une autre : elle se pose à côté, et la vue la montre.

- [ ] Conforme

### G32 · L'espace nu et ses repères (MLG-860, MLG-864)

**À voir :** de près comme de loin, ni cadre ni grille, seulement le fond et les
fenêtres ; de loin, une pastille par repère posé.

À la main, sur un plan infini, avec un second écran en tuiles. Glisser le vide
avec le raccourci qui porte les fenêtres : la vue suit la main, et continue un
peu. De loin, le bouton gauche seul suffit, et un simple clic y va. Poser le
repère 3 quelque part, aller au 1, revenir au 3 : la vue est au même endroit, après
une reconnexion aussi.

Porter ensuite une fenêtre du plan sur l'écran en tuiles : elle y prend une
tuile. Une fenêtre flottante par une règle y reste flottante.

- [ ] Conforme

### G33 · La main tourne le globe

**À voir :** `SUPER + ALT + A` sur un moniteur en globe montre la boule. Le fond,
à côté d'elle, se prend avec le bouton gauche ; le bouton droit ou celui du
milieu la prend de partout, fenêtres comprises. Elle suit la main, continue un
peu, et s'arrête avec un écran devant. Une seule rangée ne tourne que de gauche à
droite.

À la main : un simple clic sur un écran y mène toujours ; à côté de la boule, il
ne fait rien. Le bouton gauche sur une fenêtre la porte toujours vers un autre
écran. En rangée et en grille, le même geste déplace la vue, qui rejoint l'écran
le plus proche.

- [ ] Conforme

### G34 · Changer de layout sans rien perdre (DISP-2)

**À voir :** l'écran passe par les cinq layouts, puis retrouve chacun tel qu'il
était. Les autres écrans ne changent pas.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
ouvrir d #2a1f3b
dire Dwindle, une fenêtre redimensionnée
faire hl.dsp.window.resize({ relative = true, x = -90, y = 40 })
pause 1
dire Master sur cet écran seul, sa zone agrandie
faire kinesis.dsp.workspace.layout({ name = "master" })
faire hl.dsp.layout("mfact 0.7")
pause 1
dire Puis la bande, et une seule fenêtre à la fois
faire kinesis.dsp.workspace.layout({ name = "scrolling" })
pause 1
faire kinesis.dsp.workspace.layout({ name = "monocle" })
pause 1
dire Le plan libre, une fenêtre poussée
faire kinesis.dsp.workspace.layout({ name = "free" })
faire hl.dsp.window.move({ relative = true, x = -120, y = 60 })
pause 1
dire Master revient avec sa grande zone
faire kinesis.dsp.workspace.layout({ name = "master" })
verifier reponse activeworkspace => tiledLayout: master
pause 1
dire Le plan libre revient avec la fenêtre poussée
faire kinesis.dsp.workspace.layout({ name = "free" })
verifier etat a floating
pause 1
dire Dwindle revient comme au départ
faire kinesis.dsp.workspace.layout({ name = "default" })
verifier reponse activeworkspace => tiledLayout: dwindle
verifier etat a tiled
verifier fenetres 4
```

- [ ] Conforme

### G35 · Une tuile garde la taille minimale de sa fenêtre (DISP-3)

**À voir :** `b` demande 900 px par une règle. Elle les a dans chaque layout, et
les autres se serrent. Dans la bande, personne ne se serre : elle s'allonge.

```demo
regler hl.window_rule({ match = { class = "b" }, min_size = { 900, 200 } })
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
dire Dwindle : b garde 900 pixels
pause 1.5
dire Master
faire kinesis.dsp.workspace.layout({ name = "master" })
pause 1.5
dire La bande s'allonge
faire kinesis.dsp.workspace.layout({ name = "scrolling" })
pause 1.5
faire kinesis.dsp.workspace.layout({ name = "default" })
verifier fenetres 3
```

- [ ] Conforme

### G36 · Les tuiles changent ensemble (DISP-4)

**À voir :** à chaque changement, les fenêtres partent en même temps. Le fond ne
se montre pas entre elles, et aucune n'est coupée en chemin.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
dire Un bord va et vient
faire hl.dsp.window.resize({ relative = true, x = -300, y = 0 })
pause 1
faire hl.dsp.window.resize({ relative = true, x = 300, y = 0 })
pause 1
dire Un layout, puis l'autre
faire kinesis.dsp.workspace.layout({ name = "master" })
pause 1
faire kinesis.dsp.workspace.layout({ name = "default" })
verifier fenetres 3
```

À la main : la même chose avec un navigateur et un terminal côte à côte.

- [ ] Conforme

### G37 · Le même bureau, dessiné par wgpu (DISP-6)

**À voir :** rien ne distingue cette fenêtre des autres scènes : mêmes ombres,
mêmes bordures, mêmes coins, même flou sous la fenêtre flottante.

```demo
configurer kinesis.config({ render = { backend = "wgpu" } }) hl.config({ general = { border_size = 3, col = { active_border = { colors = { "rgba(33ccffee)", "rgba(ff5599ee)" }, angle = 45 } } }, decoration = { rounding = 14, active_opacity = 0.8, blur = { enabled = true, size = 6, passes = 3 }, shadow = { enabled = true, range = 24 } } })
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
faire hl.dsp.window.float()
dire Le zoom, puis l'atlas
faire kinesis.dsp.zoom_in()
pause 1
faire kinesis.dsp.zoom_out()
pause 1
faire kinesis.dsp.atlas()
pause 1
faire kinesis.dsp.atlas()
verifier fenetres 3
```

- [ ] Conforme

### G38 · Où s'ouvrira la prochaine fenêtre (DISP-7)

**À voir :** un rectangle voilé en haut de la fenêtre active : la prochaine
fenêtre s'ouvre exactement là. Puis l'arbre s'équilibre : quatre fenêtres de
même surface. Pour finir, l'aperçu se montre à gauche de la dernière.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
faire hl.dsp.layout("preselect up")
pause 2
ouvrir c #2b2f12
ouvrir d #241f3b
faire hl.dsp.layout("balance")
pause 1
faire hl.dsp.layout("preselect left")
verifier fenetres 4
```

- [ ] Conforme

### G39 · Les colonnes voisines dépassent au bord (DISP-7)

**À voir :** la colonne du milieu est centrée, large de 800 pixels ; ses deux
voisines se voient de chaque côté.

```demo
configurer kinesis.config({ scrolling = { column_width = "800px", fit_method = "smart", adjacent_preview = 40 } })
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
faire kinesis.dsp.workspace.layout({ name = "scrolling" })
faire hl.dsp.focus({ direction = "left" })
pause 1
verifier fenetres 3
```

- [ ] Conforme

### G40 · Monocle : où l'on est (DISP-8)

**À voir :** chaque fenêtre apparaît en fondu sur la précédente. Une étiquette
en bas de l'écran dit laquelle on voit, « 02 / 04 — Fenêtre b », et s'efface
seule.

```demo
configurer kinesis.config({ monocle = { indicator_timeout = 2500 } })
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b2f12
ouvrir d #241f3b
faire hl.dsp.layout({ name = "monocle" })
pause 1
faire hl.dsp.layout("cyclenext")
pause 1
faire hl.dsp.layout("focus last")
pause 1
faire hl.dsp.layout("focus 2")
verifier active b
```

- [ ] Conforme

### G41 · Plan libre : des guides montrent l'alignement (DISP-9)

**À voir :** A, amenée sous B, s'aimante à son bord gauche, et un trait montre
sur quoi elle s'aligne. À la main : `Alt + Maj + glisser` ; une fois prise,
elle ne lâche que si la souris s'éloigne vraiment ; `Ctrl` tenu fait taire
l'aimant et les traits.

```demo
configurer kinesis.config({ windows = { layout = "free" } })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 320, y = 200 })
ouvrir b #3b1f2b
faire hl.dsp.window.resize({ x = 420, y = 240 })
faire hl.dsp.window.move({ x = 700, y = 80 })
faire hl.dsp.focus({ window = "class:a" })
faire hl.dsp.window.move({ x = 60, y = 520 })
dire A vient sous B : un trait dit quand elles s'alignent
amener a 632 0
```

- [ ] Conforme

### G42 · Plan libre : la première place libre (DISP-9)

**À voir :** A est à droite ; B s'ouvre dans la première place libre, en haut à
gauche, à côté de A et sans la couvrir.

```demo
configurer kinesis.config({ windows = { layout = "free" }, free = { placement = "free" } })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 560, y = 330 })
faire hl.dsp.window.move({ x = 690, y = 240 })
pause 0.5
ouvrir b #3b1f2b
verifier fenetres 2
```

- [ ] Conforme

### G43 · Plan libre : un îlot se déplace en entier (DISP-10)

**À voir :** A et B, éloignées, sont de l'îlot « travail » : un cadre les
entoure et dit son nom. L'îlot glisse vers la gauche d'une pièce ; C, qui n'en
est pas, ne bouge pas. Le cadre s'efface un peu après.

```demo
configurer kinesis.config({ windows = { layout = "free" } })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 300, y = 200 })
ouvrir b #3b1f2b
faire hl.dsp.window.resize({ x = 260, y = 240 })
ouvrir c #2b3b1f
faire hl.dsp.window.resize({ x = 220, y = 160 })
pause 0.5
faire hl.dsp.focus({ window = "class:a" })
faire hl.dsp.window.move({ x = 340, y = 90 })
faire hl.dsp.focus({ window = "class:b" })
faire hl.dsp.window.move({ x = 700, y = 300 })
faire hl.dsp.focus({ window = "class:c" })
faire hl.dsp.window.move({ x = 1020, y = 600 })
faire kinesis.dsp.island.create({ name = "travail", window = "class:a" })
faire kinesis.dsp.island.join({ name = "travail", window = "class:b" })
pause 0.5
dire L'îlot « travail » part à gauche, C reste
faire kinesis.dsp.island.move({ name = "travail", x = -200, y = 0, relative = true })
pause 0.6
```

- [ ] Conforme

### G44 · Plan libre : un îlot range ses fenêtres (DISP-10)

**À voir :** A, B et C se partagent le cadre de l'îlot « travail » : une
maîtresse et deux à sa droite. D, qui n'en est pas, reste où elle est.

```demo
configurer kinesis.config({ windows = { layout = "free" } })
ouvrir d #3b3320
faire hl.dsp.window.resize({ x = 300, y = 200 })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 300, y = 200 })
ouvrir b #3b1f2b
faire hl.dsp.window.resize({ x = 260, y = 240 })
ouvrir c #2b3b1f
faire hl.dsp.window.resize({ x = 300, y = 160 })
pause 0.5
faire hl.dsp.focus({ window = "class:d" })
faire hl.dsp.window.move({ x = 900, y = 560 })
faire hl.dsp.focus({ window = "class:a" })
faire hl.dsp.window.move({ x = 100, y = 100 })
faire hl.dsp.focus({ window = "class:b" })
faire hl.dsp.window.move({ x = 520, y = 90 })
faire hl.dsp.focus({ window = "class:c" })
faire hl.dsp.window.move({ x = 480, y = 400 })
faire kinesis.dsp.island.create({ name = "travail", window = "class:a" })
faire kinesis.dsp.island.join({ name = "travail", window = "class:b" })
faire kinesis.dsp.island.join({ name = "travail", window = "class:c" })
pause 0.5
faire kinesis.dsp.island.layout({ name = "travail", layout = "master" })
pause 0.6
verifier fenetres 4
```

- [ ] Conforme

### G45 · Plan libre : la carte du plan (DISP-11)

**À voir :** en bas à droite, une petite carte montre les quatre fenêtres, même
les deux qui sont loin de la vue ; l'active y est en couleur, l'îlot « loin »
entouré, et un cadre clair dit ce que la vue montre. Un clic dans la carte mène
la vue au groupe du bas.

À la main : garder le bouton enfoncé dans la carte et glisser, la vue suit la
main. `show = "moving"` ne montre la carte que pendant qu'on se déplace.

```demo
configurer kinesis.config({ windows = { layout = "free" }, free = { minimap = { show = "always" } } })
ouvrir c #2b3b1f
faire hl.dsp.window.resize({ x = 420, y = 300 })
ouvrir d #3b3320
faire hl.dsp.window.resize({ x = 300, y = 300 })
ouvrir a #12343b
faire hl.dsp.window.resize({ x = 460, y = 320 })
ouvrir b #3b1f2b
faire hl.dsp.window.resize({ x = 300, y = 240 })
pause 0.5
faire hl.dsp.focus({ window = "class:c" })
faire hl.dsp.window.move({ x = 2300, y = 1300 })
faire hl.dsp.focus({ window = "class:d" })
faire hl.dsp.window.move({ x = 2760, y = 1300 })
faire kinesis.dsp.island.create({ name = "loin", window = "class:c" })
faire kinesis.dsp.island.join({ name = "loin", window = "class:d" })
faire hl.dsp.focus({ window = "class:b" })
faire hl.dsp.window.move({ x = 640, y = 360 })
faire hl.dsp.focus({ window = "class:a" })
faire hl.dsp.window.move({ x = 90, y = 80 })
pause 0.8
verifier fenetres 4
```

- [ ] Conforme

### G46 · Les dispositions par les raccourcis livrés (DISP-12)

**À voir :** trois fenêtres passent de dwindle à master, à la bande
défilante, à monocle (une étiquette dit laquelle), retrouvent leurs tuiles de
dwindle, puis passent au plan libre sans bouger d'un pixel. Un îlot « îlot 1 »
se fait alors de la fenêtre active, et la carte s'ouvre en bas à droite.

À la main : `Alt + Ctrl + L` change de disposition, `Alt + I` fait l'îlot,
`Alt + Ctrl + I` le range, `Alt + Maj + I` le défait, `Alt + N` ouvre la carte.

```demo
ouvrir a #12343b
ouvrir b #3b1f2b
ouvrir c #2b3b1f
pause 0.5
faire kinesis.dsp.workspace.layout({ name = "next" })
pause 0.6
faire kinesis.dsp.workspace.layout({ name = "next" })
pause 0.6
faire kinesis.dsp.workspace.layout({ name = "next" })
pause 0.6
faire kinesis.dsp.workspace.layout({ name = "dwindle" })
pause 0.6
faire kinesis.dsp.workspace.layout({ name = "free" })
pause 0.6
faire kinesis.dsp.island.create({})
faire kinesis.dsp.minimap()
pause 0.4
verifier fenetres 3
```

- [ ] Conforme

## H. Pas encore codé

La suite du lot 6 : repères, niveaux d'animation,
zoom sémantique et atlas. Chacun ajoute son test ici en arrivant.
