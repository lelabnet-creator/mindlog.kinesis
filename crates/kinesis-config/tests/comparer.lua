-- Joue une configuration et écrit tout ce qu'elle donne, sans ordre laissé au
-- hasard. Passé à luna et au Lua officiel, le résultat doit être le même.
local prelude, noms, fichier, sortie = ...
local dossier = fichier:match("^(.*)/")
package.path = dossier .. "/?.lua;" .. dossier .. "/?/init.lua"
local ecrit <close> = assert(io.open(sortie, "w"))
-- L'hôte : il note, et répond comme `kinesis_config::au_repos`.
local appels = {}
local rejouer = assert(load(prelude, "=prelude"))(noms, function(appel)
  appels[#appels + 1] = appel
  if appel.nom == "hl.version" then return "0.57.2" end
  if appel.nom:find("^hl%.get_%w+s$") then return {} end
end)

local function texte(valeur)
  if type(valeur) ~= "table" then
    return type(valeur) == "string" and string.format("%q", valeur) or tostring(valeur)
  end
  local morceaux = {}
  for cle, contenu in pairs(valeur) do
    -- Les paires d'une table n'ont pas d'ordre : le rang ne compte pas.
    local rang = valeur.genre == "table" and type(cle) == "number"
    morceaux[#morceaux + 1] = (rang and "" or texte(cle) .. "=") .. texte(contenu)
  end
  table.sort(morceaux)
  return "{" .. table.concat(morceaux, ",") .. "}"
end

local bien, erreur = pcall(dofile, fichier)
ecrit:write(tostring(bien), " ", tostring(erreur), "\n")
local rappels = {}
local function chercher(valeur)
  if type(valeur) ~= "table" then return end
  if valeur.genre == "fonction" then rappels[valeur.numero] = true end
  for _, contenu in pairs(valeur) do chercher(contenu) end
end
for _, appel in ipairs(appels) do chercher(appel.arguments) end
local ordre = {}
for numero in pairs(rappels) do ordre[#ordre + 1] = numero end
table.sort(ordre)
local erreurs = {}
for _, numero in ipairs(ordre) do
  local joue, faute = pcall(rejouer, numero)
  if not joue then erreurs[#erreurs + 1] = tostring(faute) end
end
for _, appel in ipairs(appels) do ecrit:write(texte(appel), "\n") end
for _, rate in ipairs(erreurs) do ecrit:write(rate, "\n") end
