# Atelier de matériaux procéduraux

Le premier lot fabrique des matériaux natifs à partir d’un graphe versionné.
Il ne s’agit pas encore d’un éditeur de nœuds visuel, ni d’un pinceau UV.
Vous pouvez modifier le graphe en JSON, reproduire une texture et sortir un
jeu de cartes sans utiliser un service externe.

```text
studio --materiau-exemple
studio --materiau Roche.json Roche-Export
```

Enregistrez la sortie de la première commande dans `Roche.json`. La seconde
crée un **nouveau dossier** et n’écrase jamais un dossier existant. Les limites
sont de 64 nœuds, 256 pixels par axe et 64 Kio pour le document.

## Graphe

Les nœuds sont numérotés à partir de zéro, dans l’ordre du tableau. Une entrée
ne peut référencer qu’un nœud précédent. Les types des entrées et sorties sont
vérifiés avant le calcul.

- **Scalar** / **Color** : constante scalaire ou couleur linéaire.
- **Checker** : motif régulier.
- **Noise** : bruit périodique pour des bords raccordables, réglable par graine.
- **Mix** : mélange entre deux entrées du même type.
- **Ramp** : gradient entre deux couleurs piloté par un scalaire.
- **Normal** : conversion d’une hauteur en normale tangentielle.

Le graphe exporte l’albédo, la rugosité, le métal, la hauteur, la normale,
et un fichier Relief adapté au rendu actuel. Pour le voir dans Studio,
copiez **Albedo.bmp** et **Relief.bmp** dans **Assets** d’un nouveau projet
sans remplacer les cartes d’un projet existant, puis sélectionnez le motif
**BMP** dans l’inspecteur. La rugosité de la carte se multiplie avec celle
de l’inspecteur ; mettez l’inspecteur à **100** pour lire directement la
carte. La normalisation du relief utilise les deux composantes tangentielles.

La carte de métal et la hauteur restent disponibles à l’export ; ce chemin
ne les branche pas encore individuellement dans le rendu de Studio.
Le jeu de bitmaps actif est encore partagé à l’échelle du projet. Les
prochaines étapes sont un éditeur de graphe avec aperçu, plusieurs matériaux
par projet, puis un pinceau qui modifie les pixels.
