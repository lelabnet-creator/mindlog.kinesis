-- Donne `hl` et `kinesis` à une configuration. Chaque appel est remis à `agir`,
-- qui répond. Reçoit aussi les noms valides, de quoi savoir si l'heure est
-- passée, et si la configuration peut agir sur la machine. Rend de quoi rejouer
-- une fonction, l'oublier, et lister les fichiers lus.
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

-- Ce qu'un appel rend : un objet dont les méthodes sont notées à leur tour.
local function objet(appel)
  local rendu = setmetatable({}, {
    __index = function(_, methode)
      return function(_, ...)
        return (noter(appel.nom .. ":" .. tostring(methode), appel.numero, ...))
      end
    end,
  })
  rendus[rendu] = appel
  return rendu
end

local espaces = { hl = {}, kinesis = {} }
for nom in noms:gmatch("%S+") do
  local espace = espaces
  local chemin, dernier = nom:match("^(.-)%.([%w_]+)$")
  for partie in chemin:gmatch("[%w_]+") do
    espace[partie] = espace[partie] or {}
    espace = espace[partie]
  end
  local lecture = nom:find("%.get_") or nom:find("%.is_") or nom == "hl.version"
    or nom == "hl.notification.get"
  espace[dernier] = function(...)
    local reponse, appel = noter(nom, nil, ...)
    if lecture then return reponse end
    return objet(appel)
  end
end
hl, kinesis = espaces.hl, espaces.kinesis
-- `kinesis` offre aussi tout ce qu'offre `hl`.
setmetatable(kinesis, { __index = hl })
setmetatable(kinesis.dsp, { __index = hl.dsp })

if vivant then
  -- Une fonction se joue tout de suite : ses appels suivent celui-ci.
  local lancer, sous_mode = hl.dispatch, hl.define_submap
  hl.dispatch = function(action, ...)
    if type(action) == "function" then return action(...) end
    return lancer(action, ...)
  end
  hl.define_submap = function(nom, retour, corps)
    if type(retour) == "function" then retour, corps = nil, retour end
    sous_mode(nom, retour)
    corps()
    noter("hl.define_submap:fin", nil, nom)
  end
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
print = function(...) noter("print", nil, ...) end

-- Les fichiers lus, notés avant de l'être : une faute n'en cache aucun.
local lus, deja = {}, {}
local function lire(fichier)
  if type(fichier) == "string" and not deja[fichier] then
    deja[fichier] = true
    lus[#lus + 1] = fichier
  end
end
local chercher, trouver = package.searchers[2], package.searchpath
package.searchers[2] = function(nom)
  lire((trouver(nom, package.path)))
  return chercher(nom)
end
for _, cle in ipairs({ "dofile", "loadfile" }) do
  local origine = _G[cle]
  _G[cle] = function(fichier, ...)
    lire(fichier)
    return origine(fichier, ...)
  end
end

-- Une fois l'heure passée, chaque instruction échoue, où qu'elle soit : un
-- `pcall` ne suffit pas à continuer.
local sethook, getinfo = debug.sethook, debug.getinfo
local serree, message = false, nil
local function veiller()
  if depassee() then
    if not serree then
      serree = true
      -- Le lieu de la première coupure : les suivantes sont où elles peuvent.
      local ou = getinfo(2, "Sl")
      local connu = ou and ou.currentline > 0
      message = (connu and ou.short_src .. ":" .. ou.currentline .. ": " or "") .. "configuration trop longue"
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

return function(numero, ...)
  local rendu = fonctions[numero](...)
  return figer(rendu, {})
end, function(numero)
  fonctions[numero] = nil
end, function()
  return lus
end
