# Atelier de matériaux procéduraux

Le premier lot fabrique des matériaux natifs à partir d’un graphe versionné.
Les graphes se modifient dans un panneau visuel. La peinture UV n’est pas encore livrée.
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
prochaines étapes sont un aperçu sur modèle 3D, plusieurs matériaux
par projet, puis un pinceau qui modifie les pixels.

## Édition visuelle dans Studio

Ouvrez **Fichier → Atelier matériaux**. L’atelier comporte une liste de
nœuds, leurs paramètres et un aperçu recalculé. Sélectionnez une carte parmi
**Albédo**, **Rug.**, **Métal**, **Hauteur** et **Normale**. Pour relier un
nœud, sélectionnez son entrée dans la colonne du milieu, puis cliquez sur
un nœud source à gauche. Un câble incompatible laisse le graphe et l’aperçu
précédents intacts. Le bouton au-dessous de l’aperçu relie le nœud sélectionné
à la carte affichée. **Annuler** restaure le graphe et les pixels précédents.

**Enregistrer nouvelle version** écrit le graphe et ses cartes 128 × 128 dans
`Assets/Materiaux/Version-001`, puis `Version-002`, etc. Les bitmaps actifs du
projet ne sont pas modifiés. **Rouvrir dernière version** restaure le graphe
dans le panneau. Le panneau peut être fermé avec **Échap** ; enregistrez avant
de fermer pour garder le brouillon.

**Appliquer à la sélection** fabrique les deux cartes actives à partir du
graphe affiché et attribue le motif **BMP** à l’objet sélectionné. Ouvrez
d’abord un projet nommé, sélectionnez un objet, puis cliquez sur ce bouton
dans l’atelier. Fermez l’atelier et sauvegardez la scène pour conserver le
motif, qui est aussi utilisé en jeu. L’annulation dans la scène annule
l’attribution du motif sans effacer les cartes du dossier **Assets**.

La première application crée `Assets/Albedo.bmp` et `Assets/Relief.bmp`.
Si l’une de ces cartes existe déjà, l’opération refuse de la remplacer :
les scènes déjà sauvegardées peuvent la référencer. Utilisez un nouveau
projet pour essayer un autre jeu de cartes. La commande de versionnement de
l’atelier reste indépendante et n’active aucune texture.

L’atelier ne propose pas encore de câbles déplaçables sur une toile, de
prévisualisation interactive sur modèle 3D ou de peinture pixel par pixel.

## Matériaux par primitive des GLB

Dans un projet nommé, déposez un GLB statique dans `Assets`, actualisez les
modèles 3D et placez-le à la souris. L'éditeur et le mode jeu conservent
les matériaux des primitives importées (facteurs et textures validés par
l'importeur). Les modèles GLB utilisent leurs propres matériaux, distincts
du jeu de cartes partagé de l'atelier ; modifier un aspect dans l'inspecteur
ne réécrit pas le GLB. La sélection conserve un maillage de repérage invisible
au rendu. Les références aux fichiers Assets restent vérifiées à la réouverture.

Les limites de l'import statique restent en vigueur : ni squelette, ni
animation, ni morphing. Ce raccord affiche les matériaux d'un GLB ;
il ne permet pas de modifier ses graphes PBR par primitive. Le chemin
`.gltf` historique n'est pas changé par ce raccord.
