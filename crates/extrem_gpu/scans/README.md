# Matériaux photogrammétriques

Ces fichiers proviennent des deux jeux de cartes PBR publiés par [ambientCG](https://ambientcg.com/) sous [CC0 1.0](https://docs.ambientcg.com/license/). Le catalogue indique « Surface Photogrammetry » pour les deux jeux. Le choix de Bark 016 pour l'olivier est artistique. L'espèce de l'arbre mesuré n'est pas établie.

| Source | Publication | Archive JPG 1K | SHA-256 de l'archive téléchargée |
| --- | --- | --- | --- |
| [Bark 016](https://ambientcg.com/view?id=Bark016) | 2 novembre 2026 | [Bark016_1K-JPG.zip](https://ambientcg.com/get?file=Bark016_1K-JPG.zip) | `68dd19eb9308feed22faf2eda041f62b04bc4b0e4de7113978682642f7286301` |
| [Wood 092](https://ambientcg.com/view?id=Wood092) | 20 mars 2024 | [Wood092_1K-JPG.zip](https://ambientcg.com/get?file=Wood092_1K-JPG.zip) | `a6b843f19ad944b7faff0a939e86ed58c8e8702d9050dc667bea572d42a709f4` |

Pour chaque archive, quatre cartes de 1 024 × 1 024 pixels sont conservées. Les images ont été réencodées avec la commande `convert SOURCE -strip -sampling-factor 4:4:4 -quality 92 DESTINATION`. Le nom `ID_1K-JPG_CARTE.jpg` devient `ID-CARTE.jpg`. Le moteur décode ces huit fichiers embarqués sans téléchargement à l'exécution.

Le tableau GPU comporte quatre couches, avec onze niveaux de détail. Les couches paires contiennent la couleur et la rugosité. Les couches impaires contiennent la normale en espace tangent (axe Y positif) et la hauteur. La hauteur module le relief apparent et l'assombrissement des pores. Le maillage de l'olivier reste procédural.
