-- Donne `hl` et `kinesis` à une configuration. Chaque appel est remis à `agir`,
-- qui répond. Reçoit aussi les noms valides, de quoi savoir si l'heure est
-- passée, et si la configuration peut agir sur la machine. Rend de quoi rejouer
-- une fonction, l'oublier, lister les fichiers lus, évaluer un texte, ranger un
-- texte de la base, et nommer, poser et appeler les procédures.
local noms, agir, depassee, vivant = ...
package.cpath = ""

local info, rang, type, pairs = debug.getinfo, table.pack, type, pairs
local fonctions, connues = {}, setmetatable({}, { __mode = "k" })
local rendus, compte = setmetatable({}, { __mode = "k" }), 0

-- Une valeur figée au moment de l'appel : la configuration peut la modifier
-- ensuite.
local function figer(valeur, ouvertes)
  local genre = type(valeur)
  if genre == "function" then
    if not connues[valeur] or not fonctions[connues[valeur]] then
      compte = compte + 1
      connues[valeur], fonctions[compte] = compte, valeur
    end
    return { genre = "fonction", numero = connues[valeur] }
  elseif genre ~= "table" then
    return valeur
  elseif rendus[valeur] then
    return { genre = "appel", appel = rendus[valeur] }
  elseif ouvertes[valeur] then
    error("table qui se contient elle-même", 0)
  end
  ouvertes[valeur] = true
  local figee = { genre = "table" }
  for cle, contenu in pairs(valeur) do
    figee[#figee + 1] = { figer(cle, ouvertes), figer(contenu, ouvertes) }
  end
  ouvertes[valeur] = nil
  return figee
end

-- Rend la réponse, et l'appel lui-même.
local function noter(nom, sur, ...)
  -- L'endroit de la configuration qui appelle, pas ce prélude.
  local niveau, lieu = 2, nil
  repeat
    niveau = niveau + 1
    lieu = info(niveau, "Sl")
  until not lieu or lieu.source:sub(1, 1) == "@"
  local recus = rang(...)
  local arguments = { n = recus.n }
  for i = 1, recus.n do
    arguments[i] = figer(recus[i], {})
  end
  compte = compte + 1
  local appel = {
    numero = compte,
    nom = nom,
    sur = sur,
    arguments = arguments,
    fichier = lieu and lieu.source:sub(2),
    ligne = lieu and lieu.currentline,
  }
  return agir(appel), appel
end

-- Les objets que rendent les appels, et leurs méthodes. Les autres appels ne
-- rendent rien.
local regle = "set_enabled is_enabled"
local methodes = {
  ["hl.bind"] = "set_enabled is_enabled remove unbind",
  ["hl.on"] = "is_active remove",
  ["hl.timer"] = "set_enabled is_enabled set_timeout",
  ["hl.window_rule"] = regle, ["hl.workspace_rule"] = regle, ["hl.layer_rule"] = regle,
  ["hl.dispatch"] = "",
  ["hl.notification.create"] = "dismiss get_color get_elapsed get_elapsed_since_creation "
    .. "get_font_size get_icon get_text get_timeout is_alive is_paused pause resume set_color "
    .. "set_font_size set_icon set_paused set_text set_timeout",
}

-- Ce que dit `tostring` d'un objet d'Hyprland.
local titres = {
  ["hl.bind"] = "HL.Keybind", ["hl.on"] = "HL.EventSubscription", ["hl.timer"] = "HL.Timer",
  ["hl.window_rule"] = "HL.WindowRule", ["hl.workspace_rule"] = "HL.WorkspaceRule",
  ["hl.layer_rule"] = "HL.LayerRule", ["hl.notification.create"] = "HL.Notification",
}

local function objet(appel)
  local rendu, meta = {}, {}
  rendus[rendu] = appel
  local titre = titres[appel.nom]
  if titre then
    meta.__name = titre
    meta.__tostring = function() return ("%s(0x%x)"):format(titre, appel.numero) end
  end
  if appel.nom:find("%.dsp%.") then
    meta.__name = "HL.Dispatcher"
    meta.__tostring = function() return ("HL.Dispatcher(%s)"):format(appel.nom:match("[^.]+$")) end
    meta.__index = function() error("une action n'a pas de champ", 2) end
    meta.__call = function()
      noter("faute", nil, "une action se lance avec hl.dispatch")
    end
    return setmetatable(rendu, meta)
  end
  local permises = methodes[appel.nom]
  -- Rien, plutôt que `nil` : c'est ce qu'en voit `hyprctl repl`.
  if not permises then return end
  meta.__index = {}
  for methode in permises:gmatch("%S+") do
    meta.__index[methode] = function(_, ...)
      return (noter(appel.nom .. ":" .. methode, appel.numero, ...))
    end
  end
  meta.__newindex = function() noter("faute", nil, "un objet de hl ne se modifie pas") end
  return setmetatable(rendu, meta)
end

-- Les fenêtres, les espaces et les écrans se nomment et se comparent comme les
-- objets d'Hyprland, où deux lectures donnent le même.
local genres = {
  Window = { cle = "address", dire = function(t) return t.address end },
  Workspace = {
    cle = "addressable_name",
    dire = function(t) return ("%s:%s"):format(t.id or "?", t.name) end,
  },
  Monitor = { cle = "name", dire = function(t) return ("%s:%s"):format(t.id, t.name) end },
}
local metas = {}
for nom, genre in pairs(genres) do
  metas[nom] = {
    __name = "HL." .. nom,
    __tostring = function(t) return ("HL.%s(%s)"):format(nom, genre.dire(t)) end,
    __eq = function(a, b) return a[genre.cle] == b[genre.cle] end,
  }
end
local champs = {
  Window = { workspace = "Workspace", monitor = "Monitor" },
  Workspace = { monitor = "Monitor", last_window = "Window", fullscreen_window = "Window" },
  Monitor = { active_workspace = "Workspace" },
}
local function habiller(genre, valeur)
  if type(valeur) ~= "table" then return valeur end
  for champ, sien in pairs(champs[genre]) do habiller(sien, valeur[champ]) end
  return setmetatable(valeur, metas[genre])
end
local function genre_rendu(nom)
  if nom == "hl.get_workspace_windows" then return "Window", true end
  local quoi = nom:match("^hl%.get_.-([%l]+)$")
  if nom:find("^hl%.get_monitor_at") then quoi = "monitor" end
  for genre in pairs(genres) do
    if quoi == genre:lower() then return genre, false end
    if quoi == genre:lower() .. "s" then return genre, true end
  end
end

local espaces, usines = { hl = {}, kinesis = {} }, {}
for nom in noms:gmatch("%S+") do
  local espace = espaces
  local chemin, dernier = nom:match("^(.-)%.([%w_]+)$")
  for partie in chemin:gmatch("[%w_]+") do
    espace[partie] = espace[partie] or {}
    espace = espace[partie]
  end
  local lecture = nom:find("%.get_") or nom:find("%.is_") or nom == "hl.version"
    or nom == "hl.notification.get"
  local genre, plusieurs = genre_rendu(nom)
  espace[dernier] = function(...)
    if usines[select(2, ...)] or nom == "hl.dispatch" and usines[(...)] then
      noter("faute", nil, nom .. " : il manque les parenthèses de l'action")
      return nil
    end
    local reponse, appel = noter(nom, nil, ...)
    if nom == "hl.get_config" and reponse == nil then
      return nil, "unknown config key '" .. tostring((...)) .. "'"
    end
    if genre and plusieurs then
      for _, une in ipairs(reponse or {}) do habiller(genre, une) end
    elseif genre then
      habiller(genre, reponse)
    end
    if lecture then return reponse end
    -- L'hôte refuse l'appel : pas d'objet.
    if reponse == false then return nil end
    return objet(appel)
  end
  if nom:find("%.dsp%.") then usines[espace[dernier]] = true end
end
hl, kinesis = espaces.hl, espaces.kinesis
-- `kinesis` offre aussi tout ce qu'offre `hl`.
setmetatable(kinesis, { __index = hl })
setmetatable(kinesis.dsp, { __index = hl.dsp })
setmetatable(kinesis.dsp.window, { __index = hl.dsp.window })
setmetatable(kinesis.dsp.workspace, { __index = hl.dsp.workspace })

-- Une fonction se joue tout de suite : ses appels suivent celui-ci. Son erreur
-- n'arrête pas la configuration.
local function jouer(nom, fonction, ...)
  local bien, erreur = pcall(fonction, ...)
  if not bien then noter("faute", nil, nom .. " : " .. tostring(erreur)) end
end
local lancer, sous_mode = hl.dispatch, hl.define_submap
hl.dispatch = function(action, ...)
  if type(action) == "function" and not usines[action] then
    return jouer("hl.dispatch", action, ...)
  end
  return lancer(action, ...)
end
hl.define_submap = function(nom, retour, corps)
  if type(retour) == "function" then retour, corps = nil, retour end
  local texte = { string = true, number = true }
  local bien = type(corps) == "function" and (retour == nil or texte[type(retour)])
  if texte[type(nom)] and not bien then
    error("hl.define_submap : une fonction est attendue", 2)
  end
  sous_mode(nom, retour)
  if type(corps) == "function" then jouer("hl.define_submap " .. tostring(nom), corps) end
  noter("hl.define_submap:fin", nil, nom)
end

if vivant then
  os.exit = function() error("os.exit arrêterait le compositeur : voir hl.dsp.exit", 2) end
else
  -- Vérifier une configuration n'agit pas sur la machine.
  local function refuser(espace, nom, cle)
    espace[cle] = function(...)
      noter(nom .. "." .. cle, nil, ...)
      return nil, "refusé pendant la vérification"
    end
  end
  for _, cle in ipairs({ "execute", "exit", "remove", "rename", "tmpname" }) do
    refuser(os, "os", cle)
  end
  for _, cle in ipairs({ "popen", "output", "tmpfile" }) do
    refuser(io, "io", cle)
  end
  local ouvrir = io.open
  io.open = function(fichier, mode)
    if mode and mode:find("[wa+]") then
      noter("io.open", nil, fichier, mode)
      return nil, "refusé pendant la vérification"
    end
    return ouvrir(fichier, mode)
  end
end
local ecrire = tostring
local function ligne(...)
  local mots = rang(...)
  for i = 1, mots.n do mots[i] = ecrire(mots[i]) end
  return table.concat(mots, "\t")
end
print = function(...) noter("print", nil, ligne(...)) end

-- Les fichiers lus, notés avant de l'être : une faute n'en cache aucun.
local lus, deja = {}, {}
local function lire(fichier)
  if type(fichier) == "string" and not deja[fichier] then
    deja[fichier] = true
    lus[#lus + 1] = fichier
  end
end
-- Une configuration rangée dans la base : ses textes, par le chemin qu'ils
-- avaient, et leur dossier. Aucun fichier n'est alors lu à leur place.
local rangees, maison_des_rangees
local compiler = load
local function compiler_rangee(chemin, ...)
  local une = rangees[chemin]
  lire(chemin)
  return compiler(une.texte, "@" .. une.nom, "t", ...)
end
local chercher, trouver = package.searchers[2], package.searchpath
package.searchers[2] = function(nom)
  if rangees then
    local voulu = nom:gsub("%.", "/")
    for modele in package.path:gmatch("[^;]+") do
      local chemin = modele:gsub("%?", function() return voulu end)
      if rangees[chemin] then
        local morceau, erreur = compiler_rangee(chemin)
        if not morceau then error(erreur, 0) end
        return morceau, chemin
      end
    end
    return "\n\tpas de module '" .. nom .. "' dans kinesis.db"
  end
  lire((trouver(nom, package.path)))
  return chercher(nom)
end
for _, cle in ipairs({ "dofile", "loadfile" }) do
  local origine = _G[cle]
  _G[cle] = function(fichier, ...)
    if rangees then
      local chemin = tostring(fichier)
      if chemin:sub(1, 1) ~= "/" then chemin = maison_des_rangees .. "/" .. chemin:gsub("^%./", "") end
      local morceau, erreur
      if rangees[chemin] then
        -- `loadfile(fichier, mode, env)` : le mode est toujours du texte.
        if cle == "loadfile" and select("#", ...) > 1 then
          morceau, erreur = compiler_rangee(chemin, (select(2, ...)))
        else
          morceau, erreur = compiler_rangee(chemin)
        end
      else
        erreur = "kinesis.db n'a pas de fichier " .. tostring(fichier)
      end
      if cle == "loadfile" then return morceau, erreur end
      if not morceau then error(erreur, 0) end
      return morceau()
    end
    lire(fichier)
    return origine(fichier, ...)
  end
end

-- Une autre configuration, celle d'Hyprland d'ordinaire : ses modules se
-- cherchent d'abord à côté d'elle, puis, une fois lue, après les nôtres. Ses
-- fonctions rejouées plus tard les trouvent encore.
function kinesis.include(fichier)
  if type(fichier) ~= "string" then error("kinesis.include : un fichier est attendu", 2) end
  local maison = os.getenv("HOME")
  if maison and fichier:sub(1, 2) == "~/" then fichier = maison .. fichier:sub(2) end
  local dossier = fichier:match("^(.*)/[^/]*$") or "."
  local siens = dossier .. "/?.lua;" .. dossier .. "/?/init.lua"
  local notres = package.path
  package.path = siens .. ";" .. notres
  local bien, erreur = pcall(dofile, fichier)
  package.path = notres .. ";" .. siens
  if not bien then error(erreur, 0) end
end

-- Une fois l'heure passée, chaque instruction échoue, où qu'elle soit : un
-- `pcall` ne suffit pas à continuer.
local sethook, getinfo = debug.sethook, debug.getinfo
local serree, message = false, nil
local function veiller()
  if depassee() then
    if not serree then
      -- Le lieu de la première coupure : les suivantes sont où elles peuvent.
      -- Celui de la configuration, pas de ce prélude qu'elle appelait.
      local niveau, ou = 1, nil
      repeat
        niveau = niveau + 1
        ou = getinfo(niveau, "Sl")
      until not ou or (ou.source ~= "=prelude" and ou.currentline > 0)
      local connu = ou ~= nil
      message = (connu and ou.short_src .. ":" .. ou.currentline .. ": " or "") .. "configuration trop longue"
      -- En dernier : le plafond de mémoire peut tomber pendant ces lignes, et
      -- le message manquerait à toutes les coupures suivantes.
      serree = true
    end
    sethook(veiller, "", 1)
    error(message, 0)
  elseif serree then
    -- Un autre appel, plus tard : la veille redevient légère.
    serree = false
    sethook(veiller, "", 1000)
  end
end

-- Trois écarts de luna 4.0.3 avec le Lua officiel : une coroutine n'hérite pas
-- de la veille, la perd quand elle en lance une autre (`resume_coro` ne garde
-- pas `hook`), et rien ne borne leur imbrication.
if depassee then
  local function armer() sethook(veiller, "", depassee() and 1 or 1000) end
  armer()
  local creer, reprendre, en_cours = coroutine.create, coroutine.resume, coroutine.running
  local profondeurs = setmetatable({}, { __mode = "k" })

  coroutine.create = function(corps)
    if type(corps) ~= "function" then return creer(corps) end
    local profondeur = (profondeurs[en_cours()] or 0) + 1
    if profondeur > 100 then error("coroutines trop imbriquées", 2) end
    local fil = creer(function(...)
      armer()
      return corps(...)
    end)
    profondeurs[fil] = profondeur
    return fil
  end

  local function rendre(...)
    armer()
    return ...
  end
  coroutine.resume = function(...) return rendre(reprendre(...)) end

  local function livrer(bien, ...)
    armer()
    if bien then return ... end
    error((...), 2)
  end
  local fabriquer = coroutine.create
  coroutine.wrap = function(corps)
    local fil = fabriquer(corps)
    return function(...) return livrer(reprendre(fil, ...)) end
  end
end

-- Une seule instruction ne se coupe pas : on refuse d'avance la plus facile à
-- rendre énorme par erreur, et l'on regarde l'heure après elle.
local repeter = string.rep
string.rep = function(texte, fois, entre)
  local taille = #tostring(texte) + #tostring(entre or "")
  if math.type(fois) == "integer" and fois > 0 and taille > (1 << 20) // fois then
    error("texte de plus de 1 Mio", 2)
  end
  local long = repeter(texte, fois, entre)
  if #long > 10000 and depassee then veiller() end
  return long
end

-- `debug` permettrait de retrouver les fonctions d'origine.
debug = { traceback = debug.traceback, getinfo = debug.getinfo }
package.loaded.debug = debug

-- Les procédures de la base, par leur nom entier : `ouvrir` pour celles de
-- l'utilisateur, `desktop.ouvrir` pour celles d'un autre programme.
local procedures, appelantes, connus = {}, {}, {}
-- Celle qui tient la place de chacune, quand une autre le demande.
local tenues = {}
local essayer, echouer, attacher = pcall, error, setmetatable

-- Le chemin des appels, devant l'erreur : « mode → ouvrir:3: … ».
local function livrer(nom, bien, ...)
  if bien then return ... end
  local erreur = ...
  if type(erreur) == "string" and #erreur < 300 and erreur:sub(1, #nom + 1) ~= nom .. ":" then
    erreur = nom .. " → " .. erreur
  end
  echouer(erreur, 0)
end

-- La fonction se cherche à chaque appel : changée, elle l'est pour tous.
-- `originale` ignore celle qui tient sa place.
local function appelante(nom, originale)
  local cle = originale and nom .. "!" or nom
  if not appelantes[cle] then
    appelantes[cle] = function(...)
      local une = procedures[not originale and tenues[nom] or nom]
      if not une then echouer("proc." .. nom .. " : procédure inconnue", 2) end
      if not une.fonction then echouer(une.faute or "proc." .. nom .. " : pas encore lue", 0) end
      return livrer(une.nom, essayer(une.fonction, ...))
    end
  end
  return appelantes[cle]
end

-- `proc`, tel que le voit un domaine : les siennes par leur nom court, celles
-- des autres derrière le nom de leur domaine.
local function vue(domaine, tenue)
  return attacher({}, {
    __index = function(_, nom)
      if type(nom) == "string" then
        local entier = domaine and domaine .. "." .. nom or nom
        if procedures[entier] then return appelante(entier, entier == tenue) end
        if nom == "kinesis" then return vue(nil, tenue) end
        if connus[nom] then return vue(nom, tenue) end
      end
      echouer("proc." .. tostring(nom) .. " : procédure inconnue", 2)
    end,
    __newindex = function() echouer("une procédure s'écrit avec « kinesis proc »", 2) end,
  })
end
proc = vue()

local anciennes = {}
local function nommer(debut, nom, domaine, court, remplace)
  if debut then
    anciennes, procedures, connus, tenues = procedures, {}, {}, {}
    return
  end
  procedures[nom] = { nom = nom, domaine = domaine, remplace = remplace }
  if domaine then connus[domaine] = true end
  if remplace then tenues[remplace] = nom end
end

local compiler_procedure, globales = load, _G
local function poser(nom, texte)
  local une, ancienne = procedures[nom], anciennes[nom]
  une.texte = texte
  if ancienne and ancienne.fonction and ancienne.texte == texte and ancienne.remplace == une.remplace then
    une.fonction = ancienne.fonction
    return
  end
  -- Ce qu'elle nomme sans `local` reste à elle.
  local siennes = attacher({ proc = vue(une.domaine, une.remplace) }, { __index = globales })
  local morceau, erreur = compiler_procedure(texte, "@" .. nom, "t", siennes)
  local bien, fonction = morceau ~= nil, erreur
  if bien then bien, fonction = essayer(morceau) end
  if bien and type(fonction) ~= "function" then
    bien, fonction = false, nom .. ":1: « return function(…) … end » est attendu"
  end
  if not bien then
    une.faute = fonction
    echouer(fonction, 0)
  end
  une.fonction = fonction
end

local traduire, assembler, nombre = load, ligne, select
return function(numero, ...)
  local rendu = fonctions[numero](...)
  return figer(rendu, {})
end, function(numero)
  fonctions[numero] = nil
end, function()
  return lus
end, function(texte)
  -- Un programme peut nommer ce qu'il envoie, en première ligne : ses fautes
  -- disent alors d'où elles viennent, et non « eval ».
  local source = "@" .. (texte:match("^%-%- @source ([^\r\n]+)") or "eval")
  -- Une valeur, sinon des instructions.
  local fonction, erreur = traduire("return " .. texte .. ";", source, "t"), nil
  if not fonction then fonction, erreur = traduire(texte, source, "t") end
  if not fonction then error(erreur, 0) end
  local function rendre(...)
    if nombre("#", ...) > 0 then return assembler(...) end
  end
  return rendre(fonction())
end, function(dossier, chemin, nom, texte)
  rangees, maison_des_rangees = rangees or {}, dossier
  rangees[chemin] = { nom = nom, texte = texte }
end, nommer, poser, function(nom, ...)
  return figer(appelante(nom)(...), {})
end, function(numero)
  -- Où une fonction gardée est écrite.
  local ou = fonctions[numero] and getinfo(fonctions[numero], "S")
  if ou and ou.source:sub(1, 1) == "@" then return ou.source:sub(2) .. ", ligne " .. ou.linedefined end
end
