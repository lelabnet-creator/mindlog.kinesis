# kinesis.db, vu par un programme

Kinesis et son bureau n'ont qu'une base : `~/.config/kinesis/kinesis.db`.
Kinesis y tient sa configuration ; un programme y range la sienne, dans un
**domaine** à son nom. Kinesis garde ces valeurs sans savoir ce qu'elles
veulent dire.

Pendant une session, Kinesis seul ouvre la base. Un programme lui parle par le
socket que nomme `KINESIS_SOCKET` : une demande par ligne, en JSON, et une
réponse par connexion.

## Un domaine

Un nom (`a-z`, `0-9`, `-`, `_`, `.`), une version de schéma, et des valeurs JSON
nommées. `kinesis` est réservé au compositeur.

| Demande | Réponse |
|---|---|
| `{"read-domain":{"domain":"desktop"}}` | `{"domain":{"version":3,"batch":118,"values":{"bar.height":32}}}` |
| `"list-domains"` | `{"domains":{"desktop":3}}` |

Jamais déclaré, un domaine est en version 0. Un nom absent veut dire que le
programme prend sa valeur par défaut. `batch` est le numéro du dernier
changement que cette lecture prend en compte ; `read-configuration` le donne
aussi.

## Écrire

```json
{"configure":{
  "reason":"thème sombre",
  "changes":[{"kind":"setting","name":"windows.border","value":4}],
  "domains":{"desktop":{"version":3,"values":{"bar.height":32,"dock.size":null}}}}}
```

Tout passe, ou rien. `changes` vise le compositeur, `domains` les programmes ;
l'un des deux suffit. `null` oublie une valeur.

- **Accepté :** `{"configured":{"batch":119,"remarks":[]}}`. C'est sur le disque.
- **Refusé :** `{"refused":[{"kind":"setting","name":"…","message":"…"},{"domain":"desktop","name":"…","message":"…"}]}`,
  avec toutes les fautes. Un `name` vide vise la version du domaine.
- **Impossible :** `{"error":"…"}`, quand la demande n'y est pour rien.

Redire une valeur déjà en place n'est pas un changement : pas de nouveau lot,
personne n'est prévenu.

Un nom tient en 256 octets, une valeur en 1 Mio, une demande en 8 Mio. Kinesis
attend le disque à chaque lot (1,5 ms en moyenne, 17 ms au pire sur un NVMe) :
pendant qu'un curseur glisse, écrire quand on le relâche.

## Un changement qui revient seul

Un écran mal réglé peut rester noir, et plus personne ne voit de quoi le
remettre. Avec `confirm_within`, en secondes (de 1 à 300), le lot attend une
confirmation :

```json
{"configure":{"confirm_within":15,
  "changes":[{"kind":"monitor","name":"DP-1","value":{"mode":"2560x1440@144"}}]}}
```

- **La réponse** répète `confirm_within` : `{"configured":{"batch":120,"remarks":[],"confirm_within":15}}`.
  S'il n'y est pas, tout était déjà ainsi et il n'y a rien à confirmer. Le
  `changed` du lot le porte aussi.
- **Garder :** `{"confirm":{"batch":120}}` répond `"done"`. Sans numéro
  (`{"confirm":{}}`), tout ce qui attend est gardé.
- **Revenir tout de suite :** `{"revert":{"batch":120}}`.
- **Se taire suffit pour revenir.** Kinesis compte lui-même : le programme peut
  avoir disparu. Si c'est Kinesis qui tombe, il reprend le lot à son retour, sans
  attendre la fin du délai. Un `changed` avec `undoes` le dit.

Pendant l'attente, un autre lot qui touche aux mêmes choses est refusé. Ce qu'un
outil change sur le moment par `hyprctl` reste ; tout le reste revient.

## Déclarer, faire évoluer

`from` dit de quelle version on vient. La version et les valeurs changent
ensemble ; c'est au programme de calculer les nouvelles valeurs.

```json
{"configure":{"domains":{"desktop":{"version":1,"from":0,"values":{"bar":28}}}}}
{"configure":{"domains":{"desktop":{"version":2,"from":1,"values":{"bar":null,"bar.height":28}}}}}
```

Sans `from`, la base doit déjà être à cette version. Sinon le lot est refusé :
un programme d'avant n'écrit pas dans un domaine qui a évolué.

## Être prévenu

`{"watch":{"domains":["desktop","kinesis"]}}` garde la connexion ouverte.
D'abord `"done"`, puis une ligne par lot qui touche un de ces domaines, quel
qu'en soit l'auteur :

```json
{"changed":{"batch":119,"at":1798400000,"pid":4242,"program":"kinesis-setting",
  "reason":"thème sombre",
  "changes":[{"kind":"setting","name":"windows.border","before":3,"after":4}],
  "domains":{"desktop":{"version":4,"from":3,
    "values":{"bar.height":{"before":28,"after":32}}}}}}
```

`version` et `from` n'y sont que si la version bouge. `program` est le nom que
donne le noyau, coupé à 15 caractères.

**Ne rien manquer :** se brancher, lire, puis ignorer tout lot dont le numéro ne
dépasse pas celui de la lecture. Un numéro ne sert qu'une fois, même annulé. Si
la connexion se ferme, se rebrancher et relire : Kinesis se sépare d'un
programme qui ne lit plus.

## L'historique

- `{"history":{"domain":"desktop","limit":50,"before":119}}` rend
  `{"history":[…]}` : les mêmes lots, du plus récent au plus ancien. Sans
  `before`, les derniers ; `limit` vaut 50, et 1000 au plus. Chaque domaine garde
  au moins ses 1000 derniers lots.
- `{"undo-domain":{"domain":"desktop"}}` reprend le dernier lot du domaine,
  **tout entier** : ce qu'il changeait ailleurs et la version reviennent avec.
  La réponse est un `changed`, avec `undoes`, le numéro du lot repris. C'est
  refusé si un lot plus récent d'un autre domaine a touché aux mêmes choses, ou
  a changé de version entre-temps.

## Des procédures

Une procédure est une fonction Lua, seule sur sa ligne, qu'on appelle par son
nom. C'est une déclaration comme les autres, de sorte `procedure` : mêmes lots,
même historique, même annulation.

```json
{"configure":{"domains":{"desktop":{"version":3,"values":{}}},
  "changes":[
    {"kind":"procedure","name":"desktop.open","value":{
      "description":"Va à un écran",
      "lua":"return function(n) hl.dispatch(hl.dsp.focus({ workspace = n })) end"}},
    {"kind":"bind","name":"SUPER + F2","value":{"action":{"proc.desktop.open":2}}}]}}
```

- **`lua`** rend une fonction. Rien n'agit avant qu'on l'appelle : un `hl.*` hors
  de la fonction est refusé.
- **`description`** est obligatoire.
- **`on`**, une liste d'événements qui l'appellent : `hyprland.start`,
  `hyprland.shutdown`, `config.reloaded`, `keybinds.submap`. Kinesis n'annonce pas
  encore les autres au Lua, et les refuse. Pour un même événement, l'ordre est
  celui de `kinesis proc list`.
- **`replaces`** prend la place d'une procédure d'un autre domaine. L'originale
  reste dessous, joignable par son nom depuis celle qui la remplace, et revient
  quand celle-ci s'en va.

**Le nom.** `open` est à l'utilisateur, `desktop.open` au domaine `desktop`, qui
doit exister. En Lua, `proc.open` cherche dans le domaine de qui l'écrit ;
`proc.desktop.open` et `proc.kinesis.open` vont ailleurs. Le nom se cherche à
chaque appel : l'ordre d'écriture ne compte pas, et une procédure changée l'est
pour tous.

**Ce qui est refusé :**

- écrire sur une procédure qui dit autre chose, sans `"overwrite":true` à côté de
  `changes` ; la faute montre l'écart. Un programme qui met à jour les siennes le
  donne toujours ;
- retirer une procédure que quelque chose appelle encore, y compris le Lua
  injecté ou un raccourci, sauf si le même lot change aussi qui l'appelle ;
- appeler un nom qui n'existe pas.

Un nom calculé (`proc[nom]`) échappe à cette vérification : la faute se dit à
l'appel. Un lot jamais confirmé revient quoi qu'il arrive, même si on s'est servi
entre-temps de ce qu'il apportait.

Les 50 ms d'un rappel valent pour toute la chaîne. Une erreur dit le chemin :
`mode → open:3: …`.

## Un Lua à soi

`inject-lua`, `read-lua` et `undo-lua` prennent aussi le nom d'un domaine. Kinesis
range ce Lua sans l'exécuter ni le juger, et prévient par
`{"lua-changed":{"domain":"desktop"}}`.

```json
{"inject-lua":{"domain":"desktop","reason":"reprise","obsolete":[],
  "program":{"folder":"/home/…/bureau","entry":"bureau.lua","sources":{"bureau.lua":"…"}}}}
```

## Hors session

`kinesis domain` fait la même chose en ligne de commande, avec ou sans session :

```sh
kinesis domain read desktop                       # version, lot et valeurs, en JSON
kinesis domain read desktop --database FICHIER    # la base d'un autre compte
kinesis domain history desktop 10
kinesis domain apply depot.json                   # {"desktop": {"version", "from", "values"}}
kinesis domain undo desktop
kinesis domain watch desktop                      # une ligne par changement
```

`--database` ne crée ni ne modifie rien : c'est ce qu'il faut à un écran de
connexion. Une base écrite par un Kinesis d'avant y est refusée tant que ce
Kinesis-ci ne l'a pas ouverte une fois.
