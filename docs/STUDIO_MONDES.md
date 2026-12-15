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
