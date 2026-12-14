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

## Export de profondeur du bassin

Depuis la racine du projet, choisir un nom de sortie libre et lancer le calcul.

```sh
cargo run --locked --release -p extrem_engine --bin studio -- --depth bassin.pgm
```

La commande reproduit le cadrage de `--inspect-yard` au pas 104 dans l’atelier. Elle lit la profondeur de la vue principale hors écran. La carte PGM binaire (P5) mesure 1 440 × 900 pixels. Chaque échantillon de deux octets, poids fort en premier, représente une distance le long de l’axe optique, en millimètres. Zéro indique le fond à la valeur de profondeur 1. Les distances positives sont arrondies et limitées à l’intervalle de 1 à 65 535. La dernière valeur peut donc représenter une distance supérieure à 65,535 m. Il ne s’agit pas de la longueur d’un rayon oblique.

`MeshRenderer::read_depth` renvoie les valeurs projetées brutes dans [0, 1], ligne supérieure en premier. Pour une projection en perspective de plans proche n et lointain f, la distance axiale d’un échantillon z avant arrondi vaut `n × f / (n + (1 − z) × (f − n))`. La précision diminue avec la distance. Seules les surfaces qui écrivent dans la profondeur sont représentées. Les effets optiques de sortie ne déplacent pas les échantillons.

La lecture partage le transfert par lignes de la couleur et ne demande aucun nouveau dessin. La commande dédiée évite de relire la couleur sur le processeur. Le moteur produit encore une image complète. Une trame rejetée avant soumission conserve le dernier résultat valide. Une cible redimensionnée doit recevoir une nouvelle image avant lecture.

Les contrôles hors écran produisent également `studio.impact-depth.pgm` avec la vue correspondante. Ils vérifient les dimensions, le contenu, le pas de simulation et l’identité des couleurs après la lecture. Des plans de distances connues vérifient le tampon brut, le chevauchement, l’ordre de dessin et les lignes alignées.

## Étape suivante

Pour appliquer la sélection au bassin, décrire les textures produites et lues par chaque passe. Vérifier à caméra fixe que la profondeur seule coïncide avec celle de la vue complète. Compter les commandes effectivement envoyées et conserver le chemin actuel tant que les deux vérifications ne sont pas acquises.
