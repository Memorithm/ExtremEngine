# ExtremEngine · Choisir les passes d’une image

Une demande de profondeur et une image destinée à l’écran n’ont pas toujours besoin des mêmes calculs. Le graphe peut décrire les deux. La méthode `RenderGraph::required_passes` retourne la partie nécessaire à une demande, sans exécuter les passes.

## Cas du bassin

Le schéma représente un cas de test. Chaque flèche va du prérequis vers le travail qui en dépend.

```mermaid
flowchart TD
    D["Profondeur"] --> F["Reflet du bassin"]
    D --> V["Vue principale"]
    F --> V
    D --> C["Lecture de profondeur"]
```

| Demande | Passes retenues |
| --- | --- |
| Lecture de profondeur | Profondeur et lecture |
| Vue principale | Profondeur, reflet et vue |
| Les deux | Les quatre passes dans l’ordre compilé, avec une seule production de profondeur |
| Aucune | Aucune passe, après validation complète |

La fonction suit les dépendances explicites. Le demandeur doit inclure toutes les sorties à conserver, y compris les écritures d’historique, les mesures et les copies. Les identifiants sont locaux au graphe. Un indice valide provenant d’un autre graphe ne peut pas être distingué.

## Pourquoi un seul parcours suffit

Le plan compilé place chaque prérequis avant ses consommateurs. Parcouru à rebours, il visite tous les consommateurs d’une passe avant celle-ci. Une passe marquée propage alors sa marque à ses propres prérequis. À la fin du parcours, le résultat est inversé pour retrouver l’ordre initial.

La validation porte sur le graphe complet. Un cycle dans une branche inutilisée reste une erreur. La sélection conserve le plan partagé et ne modifie ni la simulation ni les commandes graphiques. Une sélection antérieure ne doit pas servir à valider un graphe modifié.

## Vérification

Les [tests de sélection](../crates/extrem_render/tests/required_passes.rs) couvrent les dépendances partagées, les demandes répétées, un indice absent, la modification du graphe et un cycle hors sélection. Un second calcul propage les dépendances jusqu’à stabilisation. Sur quatre passes dans un ordre fixé, les six arêtes possibles donnent 64 graphes. Les seize ensembles de sorties donnent 1 024 combinaisons à comparer.

## Étape suivante

Pour appliquer la sélection au bassin, décrire les textures produites et lues par chaque passe. Vérifier à caméra fixe que la profondeur seule coïncide avec celle de la vue complète. Compter les commandes effectivement envoyées et conserver le chemin actuel tant que les deux vérifications ne sont pas acquises.
