# Adaptateur logiciel de Windows

Une machine Windows sans GPU, dont celles de la CI, dessine avec l'adaptateur
graphique logiciel du système. Son compilateur de shaders a deux limites que
le shader principal dépassait. Ce document explique comment rester en dessous.

## Les deux limites

Le compilateur réserve une entrée de table pour chaque valeur qui reste vivante
d'un bloc du shader à un autre.

| Entrées | Effet |
| --- | --- |
| au-delà de 8192 | la table déborde sans contrôle ; le processus s'arrête au premier tracé pour corruption du tas |
| au-delà d'environ 4100 | le tracé aboutit, mais les couleurs sont fausses et changent d'un pixel à l'autre |

La première limite a été lue dans le code du pilote à l'endroit du plantage. La
seconde est observée : le même shader était juste à 3842 entrées, irrégulier
vers 4280 et toujours faux à partir de 4737. Sa cause et sa
valeur exacte ne sont pas établies : un petit shader synthétique gardant jusqu'à
9000 valeurs ne la reproduit pas.

Au départ, la passe principale demandait 14 898 entrées. Elle en demande
désormais environ 3500, estimation tirée du même shader compilé hors ligne et
étalonnée sur le décompte réel du pilote.

Ces limites appartiennent au compilateur de l'adaptateur logiciel. Un GPU réel
utilise celui de son propre pilote, et n'est donc pas concerné. C'est une
déduction : le moteur n'a pas été essayé ici sur un GPU physique sous Windows.

## Écrire un shader qui reste petit

Chaque appel de fonction est recopié en entier là où il est écrit. Ce qui coûte
est le nombre de branches ainsi recopiées ; le calcul en ligne droite ne coûte
presque rien.

- Appeler chaque grosse fonction **une seule fois** : choisir d'abord ses
  arguments, puis l'appeler, plutôt que l'appeler dans chaque branche.
- Préférer `select` à `if` quand les deux côtés sont peu coûteux, et `&`, `|` à
  `&&`, `||` quand le second terme peut toujours être évalué.
- Remplacer une sortie anticipée par une boucle à zéro itération.
- Passer les tableaux par pointeur plutôt que les renvoyer par valeur.

Dans `pattern.wgsl`, `relief` garde ses branches et `relief_flat` s'en passe. Les
deux calculent la même chose, mais l'ordre des arrondis peut changer un pixel
d'un niveau ; les sites où cela se voyait gardent `relief`.

## Garde-fous

- `every_entry_point_stays_within_the_expansion_budget` compte les branches
  recopiées de chaque point d'entrée (258 pour la passe principale, budget
  280). L'image était encore irrégulière à 310. Si ce test échoue, regrouper des
  appels ou retirer des branches plutôt que relever le budget.
- `crates/extrem_gpu/tests/first_draw.rs` dessine un triangle et vérifie ses
  couleurs dans la passe principale et dans la passe à réflexions. La CI Windows
  l'exécute sur l'adaptateur logiciel, en mode debug puis release : les shaders
  y sont compilés différemment.

Le premier tracé peut demander plus d'une minute sur cet adaptateur, le temps
de compiler. La relecture d'image attend donc jusqu'à cinq minutes.
