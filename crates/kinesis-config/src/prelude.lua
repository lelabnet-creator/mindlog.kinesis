-- Donne `hl` à une configuration Hyprland et note chaque appel, sans agir.
-- Reçoit les noms valides, le dossier de la configuration et, pour la borner, de
-- quoi savoir si l'heure est passée. Rend la fonction qui joue les rappels puis
-- livre tout.
local noms, dossier, depassee = ...
package.path = dossier .. "/?.lua;" .. dossier .. "/?/init.lua"
package.cpath = ""

local info, rang, type, pairs, pcall = debug.getinfo, table.pack, type, pairs, pcall
local appels, rappels, numeros = {}, {}, setmetatable({}, { __mode = "k" })

-- Une valeur figée au moment de l'appel : la configuration peut la modifier
-- ensuite.
local function figer(valeur, ouvertes)
  local genre = type(valeur)
  if genre == "function" then
    rappels[#rappels + 1] = valeur
    return { genre = "fonction" }
  elseif genre ~= "table" then
    return valeur
  elseif numeros[valeur] then
    return { genre = "appel", numero = numeros[valeur] }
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

local function noter(nom, ...)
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
  appels[#appels + 1] = {
    nom = nom,
    arguments = arguments,
    fichier = lieu and lieu.source:sub(2),
    ligne = lieu and lieu.currentline,
  }
  return #appels
end

-- Ce qu'un appel rend : un objet dont les méthodes sont notées à leur tour.
local function objet(numero, nom)
  local rendu = setmetatable({}, {
    __index = function(_, methode)
      return function(_, ...)
        noter(nom .. ":" .. tostring(methode), ...)
      end
    end,
  })
  numeros[rendu] = numero
  return rendu
end

hl = {}
for nom in noms:gmatch("%S+") do
  local espace = hl
  local chemin, dernier = nom:match("^hl%.(.-)%.?([%w_]+)$")
  for partie in chemin:gmatch("[%w_]+") do
    espace[partie] = espace[partie] or {}
    espace = espace[partie]
  end
  -- Au démarrage il n'y a encore ni fenêtre ni écran à décrire.
  local liste = nom:match("^hl%.get_%w+s$") or nom == "hl.get_workspace_windows"
    or nom == "hl.get_loaded_plugins" or nom == "hl.notification.get"
  local rien = nom:match("^hl%.get_") or nom:match("^hl%.is_")
  espace[dernier] = function(...)
    local numero = noter(nom, ...)
    if liste then return {} end
    if rien then return nil end
    if nom == "hl.version" then return "0.57.2" end
    return objet(numero, nom)
  end
end

-- Vérifier une configuration n'agit pas sur la machine.
local function refuser(espace, nom, cle)
  espace[cle] = function(...)
    noter(nom .. "." .. cle, ...)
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
    noter("io.open", fichier, mode)
    return nil, "refusé pendant la vérification"
  end
  return ouvrir(fichier, mode)
end
print = function(...) noter("print", ...) end
-- Une fois l'heure passée, chaque instruction échoue, où qu'elle soit : un
-- `pcall` ne suffit pas à continuer.
local sethook = debug.sethook
local function veiller()
  if depassee() then
    sethook(veiller, "", 1)
    error("configuration trop longue", 0)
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

-- `debug` permettrait de retrouver les fonctions d'origine.
debug = { traceback = debug.traceback, getinfo = debug.getinfo }
package.loaded.debug = debug

return function()
  local erreurs, joues = {}, #rappels
  for i = 1, joues do
    local bien, erreur = pcall(rappels[i])
    if not bien then erreurs[#erreurs + 1] = tostring(erreur) end
  end
  return appels, erreurs
end
