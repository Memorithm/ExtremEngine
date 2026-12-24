# Objets créés et animés à la demande

Un modèle d’IA relié à Extrem Studio peut fabriquer un objet à partir d’une
demande comme « crée une porte en bois qui s’ouvre quand on approche ». Il
décrit l’objet, un modeleur 3D installé sur la machine le construit, et le
résultat arrive dans le projet avec ses matières, son animation, ses
collisions et son déclencheur.

## Installation

1. Installez le modeleur 3D. `object_guide` donne son nom, son adresse de
   téléchargement et la version minimale tant qu’il est absent. Studio ne
   l’embarque pas et ne le télécharge pas. L’intégration continue vérifie la
   chaîne complète sous Windows.
2. Déclarez `studio --mcp` dans votre client MCP, comme indiqué dans
   [STUDIO_MONDES.md](STUDIO_MONDES.md). Tout client compatible convient,
   quel que soit le fournisseur du modèle.
3. Demandez un objet, en nommant le projet qui doit le recevoir.

Studio cherche le modeleur dans ses dossiers d’installation habituels puis
dans `PATH`. S’il est ailleurs, donnez le chemin complet de l’exécutable dans
la variable `EXTREM_BLENDER`. Sans modeleur, `object_guide` et
`object_preview` répondent quand même, et `object_create` explique quoi
installer sans rien écrire.

## Outils

| Outil | Effet |
|---|---|
| `object_guide` | État du modeleur, projets existants, conventions et deux plans complets. Aucune écriture. |
| `object_preview` | Vérifie un plan. L’erreur nomme le champ à corriger. Aucune écriture. |
| `object_create` | Construit l’objet, l’ajoute au projet et, avec `place`, le pose dans la scène. Renvoie des vues de l’objet au repos et en mouvement pour que le modèle juge son travail. |

L’objet est écrit dans `Assets/Objet-<nom>.glb`, et sa source modifiable au
format du modeleur est gardée dans `Sources`. Un fichier existant n’est
jamais remplacé. Avec `place`, une **nouvelle version** de la scène est
enregistrée ; les précédentes restent dans l’historique. Si le projet est
ouvert dans Studio, rechargez-le pour voir l’objet, après avoir enregistré vos
modifications en cours : la version enregistrée en dernier est celle qui
s’ouvre.

## Plan

Un plan contient jusqu’à 8 matières, 64 pièces, leurs animations et un
comportement. Les exemples
[`porte.json`](../crates/extrem_engine/forge/exemples/porte.json) et
[`moulin.json`](../crates/extrem_engine/forge/exemples/moulin.json) sont ceux
que `object_guide` transmet au modèle.

- **Pièces** : pavé, cylindre ou cône, sphère, tore, contour extrudé, profil
  tourné et tube suivant un chemin, avec découpes, biseaux, répétitions et
  symétries. Une pièce peut en porter d’autres.
- **Matières** : couleur unie, bois, planches, pierre, briques, métal,
  rouille, tissu ou marbre, avec rugosité, métal, émission et transparence.
- **Animations** : clés de position, de rotation et d’échelle par pièce.
- **Comportement** : `proximity` ouvre à l’approche du joueur ou d’un
  personnage puis referme, `loop` joue en boucle, `manual` reste au repos.

## En jeu

Les pièces fixes arrêtent les corps. Une pièce mobile les arrête quand elle
est au repos, ouverte ou fermée, et les laisse passer pendant son mouvement.
Les pièces d’un objet en boucle, comme les ailes d’un moulin, n’ont pas de
collision. La pause, le pas à pas et le point de reprise s’appliquent aussi à
ces animations.

Hors du Studio, `extrem_engine::animated_object` importe le même fichier :
`ObjectModel::from_glb`, `spawn_object`, `animate_objects`, puis
`object_draws` vers `MeshRenderer::set_imported_draws`.

Le comportement est stocké dans l’extra `extrem.object` de la scène du GLB.
Un fichier animé fait à la main, sans cet extra, joue son premier clip en
boucle et garde une boîte de collision unique.

## Sécurité

Le modèle n’envoie que des données. Aucun champ n’accepte de code, et chaque
valeur est bornée et vérifiée avant le lancement du modeleur. Le script de
construction est livré avec Studio, qui contrôle son empreinte avant chaque
usage. Le modeleur tourne sans interface, sans les réglages ni les extensions
de l’utilisateur, dans un dossier temporaire et pendant cinq minutes au plus.
Le fichier produit repasse par les importateurs du moteur et doit contenir les
animations demandées. L’exécution de scripts écrits par le modèle n’existe
pas, même en option.

## Limites

- Un projet accepte 12 modèles dans `Assets`, et une session 64 créations.
- Un objet de plus de 60 000 triangles est refusé.
- Les formes conviennent aux objets, meubles, machines et décors. Les
  créatures et les personnages passent par la création de personnages.
- Un parent à l’échelle non uniforme déforme ses enfants en rotation.
- Le bouton **Proposer via modèle local** de Studio crée des mondes, pas
  encore des objets.

## Licence

`forge/atelier_objet.py` utilise l’interface de script du modeleur et suit sa
licence, `GPL-3.0-or-later`. Il est livré à côté de Studio avec son texte de
licence. Studio lance le modeleur comme un programme séparé et garde sa propre
licence. Les objets produits appartiennent à leur auteur.
