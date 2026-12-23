# Créer et tester un petit jeu dans Extrem Studio

1. Ouvrez **Fichier → Projets**, tapez un nom, et choisissez **Prairie**,
   **Cour**, **Île**, **Vallons**, **Montagne**, **Rivière**, **Labyrinthe**,
   **Grotte** ou **Conduites**. Le nouveau monde comprend un sol, des décors, un départ
   et une balise d’arrivée.
2. Placez les objets de la palette et déplacez-les avec les outils de la
   scène. La ligne de rôle dans l’inspecteur permet d’affecter un objet au départ
   ou à l’arrivée. Gardez un seul départ et une seule arrivée visibles.
3. Appuyez sur **F5**. Les flèches déplacent le personnage et **Espace**
   le fait sauter. Approchez de la balise : **Arrivée atteinte** apparaît.
   **Arrêter** revient à l’édition sans modifier le monde. **Ctrl+S** enregistre
   une version que vous pouvez rouvrir dans **Projets**.

**Vallons** génère 81 terrasses solides sur 36 × 36 mètres. Choisissez la
graine avec **− / +** et basculez le relief **Doux / Marqué**. Le couloir
central reste au niveau du départ et conduit à l’arrivée. Toutes les tuiles
sont des volumes éditables qui restent en place à la réouverture ; les réglages
du générateur ne remplacent pas les retouches faites dans un monde existant.
Le relief est en terrasses, pas une surface sculptable continue.

**Montagne** crée deux sommets en terrasses ; **Rivière** crée un lit solide
et un ruban d’eau décoratif continu. Ce ruban n’est ni un obstacle ni une
simulation d’écoulement. Dans ces deux modèles, des conifères, feuillus et
buissons composés de volumes natifs sont déjà en place.

**Labyrinthe**, **Grotte** et **Conduites** créent des volumes traversables
couverts. La graine détermine le tracé ; choisissez un passage **Étroit**,
**Moyen** ou **Large**. Les conduites ont une section rectangulaire et des
élargissements. Pour inspecter le souterrain depuis le haut, sélectionnez
**Terre Toit souterrain** dans la liste des objets, puis masquez ce volume ;
laissez-le visible pour jouer sous le toit. Le départ est devant l’entrée.

Le bouton **Parcours / Exploration** des modèles de jeu choisit entre une
balise d’arrivée atteignable et un niveau libre, sans victoire automatique.

Cette version est un parcours jouable dans Studio, pas un export autonome
ni un éditeur de règles générales.

## Pilotage par un client MCP local

Lancez l’exécutable Studio en transport stdio, avec l’argument explicite
`--mcp`, depuis un client auquel vous faites confiance. Aucun port n'est
ouvert, et aucun service ne démarre avec l’éditeur. Exemple de configuration
locale générique :

```json
{
  "mcpServers": {
    "extrem-studio": {
      "command": "/chemin/absolu/vers/studio",
      "args": ["--mcp"]
    }
  }
}
```

Sous Windows, spécifiez le chemin absolu de `studio.exe` et échappez les
barres obliques inversées dans le JSON. La même installation sert à l’éditeur
et au serveur. L'outil `world_templates` liste les neuf modèles.
`world_create` crée un **nouveau** projet ; il n’écrase jamais un projet
existant et ne change pas la scène ouverte. Après un appel réussi, utilisez
**Projets → Actualiser** dans Studio pour ouvrir la création et la tester.

Exemple de demande : « Crée *La Passe* sur l’île, avec deux arbres à
l’entrée et une plateforme à droite du pont. » Le client peut appeler
`world_create` avec :

```json
{
  "name": "La Passe",
  "template": "ile",
  "objects": [
    {"kind": "tree", "x": -2, "z": 6},
    {"kind": "tree", "x": 2, "z": 6},
    {"kind": "platform", "x": 3, "z": 3}
  ]
}
```

Types disponibles : `block`, `wall`, `platform`, `tree`, `start`.
Un `start` remplace le départ du modèle. Maximum 32 objets et 8 créations
réussies par processus. Le serveur ne fournit ni commande système, ni réseau,
ni accès aux chemins ou fichiers choisis par le client. Les projets sont
écrits dans le répertoire personnel habituel de Studio. Il ne pilote pas une
fenêtre déjà ouverte.

Pour les **Vallons**, envoyez par exemple
`{"name":"Haut Vallon","template":"vallons","terrain":{"seed":73,"relief":"marque"}}`.
La graine va de 0 à 9999 ; le relief est `doux` ou `marque`. Sans réglage,
Studio et MCP utilisent la graine 42 et le relief doux. Les objets des Vallons
se posent à la hauteur de leur tuile, dans l’intervalle de coordonnées
[−18, 18[. Les réglages de terrain ne sont acceptés que pour ce modèle.

Pour les modèles couverts, exemple :
`{"name":"Ancien Tunnel","template":"conduites","souterrain":{"seed":73,"largeur":"etroit"},"scenario":"exploration"}`.
Les types d’objet `conifere`, `feuillu` et `buisson` s’ajoutent aux types
existants. Chaque plante occupe plusieurs volumes dans le budget de la scène.

### Retoucher le relief des tuiles

Dans **Monde**, choisissez **Terrain : monter une tuile** ou **Terrain :
creuser une tuile**, puis cliquez sur une tuile d’un terrain généré. Chaque
clic déplace le dessus de 25 cm en conservant la base et le quadrillage.
Les objets posés et le niveau de l’eau ne se déplacent pas. Échap quitte
l’outil. Les coups sont annulables et rétablissables, et une sauvegarde de la
scène conserve les nouvelles hauteurs pour l’éditeur et la simulation.

L’outil agit sur les terrasses de Studio, pas sur un terrain voxel, une
surface continue ou une carte de hauteurs importée.

Le même serveur fabrique aussi des objets animés à la demande :
[OBJETS_A_LA_DEMANDE.md](OBJETS_A_LA_DEMANDE.md).

## Brouillon local IA / MCP

Un modèle ou un outil peut produire un JSON de plan respectant le contrat du
générateur natif. Enregistrez-le dans `ExtremStudio/Plan-IA.json` sous votre
dossier personnel, puis ouvrez **IA / MCP → Prévisualiser Plan-IA.json**.
Le plan est validé en mémoire et ne modifie aucun fichier. **Créer le
projet** utilise exactement le brouillon affiché, même si le fichier a changé
entre-temps, et refuse d’écraser un projet existant. **Annuler** ferme le
brouillon sans créer de projet. Le projet se rouvre dans **Monde → Projets**.
Vous pouvez par exemple commencer avec ce plan :

```json
{"name":"Grotte IA","template":"grotte","scenario":"exploration"}
```

Le serveur local `studio --mcp` expose aussi `world_preview` : mêmes
arguments que `world_create`, mais aucune écriture. Son résultat est un
résumé, pas une scène déjà publiée. Cet écran n’envoie pas d’images ou de
prompts à un fournisseur et ne retouche pas le projet actuellement ouvert.

### Interroger un modèle local à la demande

Avant de lancer Studio, définissez dans son environnement :
`EXTREM_STUDIO_MODEL_ADDR` (par exemple `127.0.0.1:8080`),
`EXTREM_STUDIO_MODEL_ID` (identifiant du modèle chargé) et
`EXTREM_STUDIO_MODEL_BRIEF` (description du monde, 4 Kio maximum).
Lancez votre service de modèle séparément. Il doit exposer
`POST /v1/chat/completions` sans authentification, sur une adresse de
bouclage littérale, et répondre sans streaming ni compression.

**IA / MCP → Proposer via modèle local** envoie uniquement le brief et
le format attendu. Aucun fichier, contenu de la scène, identifiant
d’accès ou image n’est transmis. Studio ne contacte pas le modèle en
arrière-plan, ne suit pas les redirections et ne conserve ni le brief ni
la réponse dans le projet. Un seul appel est possible à la fois, limité
à 45 secondes et à 96 Kio de réponse. Un proxy ou service local qui
relaie les appels ailleurs n’est pas requis : utilisez un serveur
d’inférence local de confiance.

Une réponse valide ouvre le même aperçu qu’un plan importé. **Créer le
projet** reste nécessaire pour écrire sur le disque. Les réponses libres,
les requêtes d’outils et les plans hors limites sont refusés.

### Proposer un déplacement dans la scène ouverte

Dans un projet nommé, déposez un fichier `Assets/Modification-IA.json` :

```json
{"version":1,"project":"Grotte IA","object":"Bois 01","translation_delta":[1,0,0]}
```

**IA / MCP → Prévisualiser un déplacement** montre la destination d’un objet
existant au nom unique. **Appliquer** réalise uniquement ce déplacement,
via l’historique de l’éditeur ; une scène changée ou une proposition visant
un autre projet est refusée. Vous pouvez annuler comme pour tout autre
déplacement. Le fichier ne peut pas ajouter, supprimer ni exécuter des actions.

### Échanger un relief de tuiles

Dans un projet **Vallons**, **Montagne** ou **Rivière** dont les 81 tuiles
sont à leur place, **Monde → Exporter le relief PGM** crée
`Assets/Terrain.pgm` (9 × 9, PGM binaire 16 bits). Déplacez le fichier
existant avant de réexporter : il n'est jamais écrasé par Studio.

**Monde → Importer le relief PGM** lit ce même fichier. Sélectionnez
l'action une seconde fois pour confirmer et remplacer la hauteur des
81 tuiles. Sauvegardez avec Ctrl+S pour conserver le nouveau relief.
Un import qui change le relief vide l'historique d'annulation ; une
image invalide ne modifie rien. Les scènes enregistrées auparavant
restent disponibles. Les objets, la végétation et l'eau ne sont pas
déplacés.

Un fichier binaire P5 en 8 ou 16 bits de 4 Kio maximum convient. Les
colonnes suivent X croissant et les rangées Z croissant. Le noir indique
−0,75 m et le blanc +15 m ; les gris sont arrondis au quart de mètre le
plus proche. Le relief exporté se réimporte à l'identique sur cette
grille. Ce format n'importe ni voxels, ni texture, ni maillage lissé.

### Sculpter un petit volume voxel

Dans **Monde**, choisissez **Voxel : créer un bloc 3 × 3 × 3** puis
cliquez sur un sol. Le bloc contient 27 cubes de 1 m alignés sur la
grille mondiale. **Voxel : ajouter à une face** remplit la cellule
voisine dans la direction de la face cliquée (dessus, dessous ou côté).
**Voxel : creuser un cube** retire la cellule cliquée sans toucher aux
autres. Tournez autour du volume pour accéder aux côtés, et creusez
une rangée pour former un passage sous les cellules du dessus.
Échap termine l'outil. Ctrl+S enregistre les cellules avec la scène,
et F5 utilise les collisions propres à chaque cellule restante.

**Édition → Annuler / Rétablir** restaure le dernier geste voxel.
La création des 27 cellules s’annule en une seule fois. L’historique
est celui de la session ; les versions sauvegardées restent accessibles. Les autres
terrains ne se convertissent pas automatiquement. Studio accepte
jusqu'à 96 cellules par scène, dans la limite totale de ses objets.
L'outil crée du terrain cubique, pas un maillage lissé ou un terrain
chargé par morceaux.
