# Olivier · étude de contacts 01

## Rejeu

Les deux séries se calculent à 30 pas par seconde, sans tirage aléatoire.
Les valeurs décrivent une expérience numérique en indices entiers.
Le bois n'a pas de calibration thermodynamique ou mécanique.

```sh
cargo run --locked -p extrem_physics --example olive_replay > reference.csv
cargo run --locked -p extrem_physics --example olive_contacts > contacts.csv
cargo test --locked -p extrem_physics --all-targets
cargo test --locked -p extrem_engine --bin studio study_and_reference_publish_the_same_material_steps
cargo build --locked -p extrem_engine --bin studio
for mode in a b c; do
  target/debug/studio --studies "olive-$mode" > "$mode.rgba" 2> "$mode.log"
done
```

La référence contient six séries de 360 pas et une ligne de titres.
Son empreinte attendue est
`9f6b30eb5317547aacb19239ff0b9c73c7736c97a156d334ef2a1ae213f908cd`.
La référence a été enregistrée avant l'ajout du nouveau chemin de contact
sur la révision `9e0376c901b5a33dc3b257aa57470a8747394f57`.
La version classique conserve son ordre d'échange et son format OLV1.

| Capacité | Propriétaire | Contrat observé | Contrôle |
| --- | --- | --- | --- |
| Référence | extrem_physics | Six séries et bilans après frappe | controls_cover_all_six_traces_and_post_strike_budgets |
| Jonctions | extrem_physics | Flux simultanés et double attache | coincident_sites_need_contacts_and_use_one_snapshot |
| Réaction | extrem_physics | Quatre cas, 360 états par cas, égalité entière des deux chemins | separate_fracture_local_quench_and_contact_ignition |
| Transport longitudinal | extrem_kernels | 32 sites par bande | Comparaison des états complets à chaque pas |
| Scène | extrem_engine | Un seul arbre vivant par prise | study_and_reference_publish_the_same_material_steps |
| Image | Studio | Lecture des états validés, sans commande de combustion | 192 lignes identiques par vue, 16 images initiales communes hors panneau |

## Géométrie et entrées communes

L'identité locale est le couple (axe, indice entre 0 et 31). La position 3D
est celle de `Olive::position` dans le repère du tronc haut de 3100 unités.
La capacité de chaque site est uniforme, égale à une unité de stockage.
Le profil de chaleur n'est pas une température mesurée. Il n'y a pas de
maillage volumique général ni de résolution des contraintes dans les fibres.

La poche est centrée au site 12. L'humidité initiale est de 156, et de 6
sur la branche est. Le stock d'eau vaut l'indice multiplié par 257, divisé
par 24 dans la poche et les sites abrités du tronc. L'oxygène est de 24 aux
racines, 72 dans la poche et 255 ailleurs. Vent matière 20, immersion absente.
Le dépôt bref touche le tronc aux sites 0 à 21. Les sites 21 et 20 reçoivent
12500 et 5900, les vingt autres 1150 chacun, soit 41400 au total.
Le dépôt prolongé éventuel apporte 6000 au site 12 aux pas 1 à 80 inclus.

| Cas | Impulsion | Dépôt prolongé | Jonction est | Pluie |
| --- | ---: | --- | --- | --- |
| A · split | 255 | non | 32 | aucune |
| B · local | 80 | oui | absente | 255 dès le pas 91 |
| C · spread | 80 | oui | 32 | aucune |
| D · isolated | 80 | oui | absente | aucune |

Comparer C et D pour isoler l'effet du contact. Comparer B et D pour isoler
l'effet de la pluie. Les cas A et C diffèrent sur deux entrées. Le témoin
d'impulsion seule se trouve dans la série historique.

## Ordre et bilans d'un pas

1. L'impulsion fixe une cible d'ouverture aux sites 1 à 12. Le chargement
   est la partie entière de l'impulsion multipliée par l'humidité locale
   puis divisée par 255. La résistance vaut 53 plus le combustible divisé
   par 2048 et dix fois la distance au site 6. La cible vaut quatre fois
   l'excès positif, borné à 255. L'ouverture avance de 100 au maximum par pas.
   Cette loi de séparation ne chauffe aucun site.
2. Appliquer le supplément éventuel avant l'échange. Lire tous les flux
   depuis le même état après ouverture. Les attaches sont tronc 12 vers est 0,
   tronc 10 vers ouest 0, tronc 0 vers racine 0, racine 5 vers litière 0
   et tronc 12 vers poche 0. Poids respectifs de 32 si présent, 4, 4, 8 et 1.
   Le flux signé vaut `(parent - enfant) * poids * (255 - ouverture) / 65280`
   avec troncature vers zéro. Le lien racine-litière garde toute son intégrité.
   Chaque flux est retiré du parent et ajouté à l'enfant. L'indice 255 coupe
   l'attache. Les doublons et les poids hors de 1 à 64 sont refusés.
   Deux attaches au plus par site déplacent ensemble au plus la moitié de
   l'écart maximal. Une position commune ne crée aucun flux.
3. Intégrer la pluie hors racines, puis l'évaporation bornée par l'eau et
   la chaleur divisée par 66. La perte demandée comprend quatre indices
   par indice évaporé. Le combustible ne réagit que si le stock est positif,
   l'eau sous 14500 et la chaleur au-dessus de 10500. La flamme exige aussi
   oxygène au moins 96, gaz au-dessus de 5100, chaleur au-dessus de 23000 et
   eau sous 6500. Le combustible peut donc décroître avant la première flamme.
4. Transporter longitudinalement un soixante-quatrième tronqué de chaque
   stock vers chaque voisin. Les extrémités perdent leur part sortante.
   Additionner la réaction avec saturation à 65535 puis retirer le refroidissement
   dans la limite du disponible. Les résidus de division restent chez le donneur.
5. Publier le candidat uniquement si les trois égalités entières tiennent.
   Au premier pas le bilan inclut le dépôt bref et part d'une chaleur nulle.

```text
chaleur avant + entrée + réaction = chaleur après + refroidissement + frontières + écrêtage
eau avant + apport admis = eau après + évaporation
combustible avant = combustible après + consommation
```

Le flux est signé et interne. Sa somme n'est pas une nouvelle entrée.
Le gaz est un indice de réaction. Aucun total de masse gazeuse n'est déduit.
Le profil dominant est choisi par ordre décroissant de flamme, fumée et
vapeur, puis dans l'ordre des axes en cas d'égalité. Le rendu reprend ce
foyer dominant. Les deux jauges de feu lisent séparément le tronc et l'est.

## Ordre des passes

La scène écrit la couleur intermédiaire et la profondeur. L’objectif relit
ces deux ressources et écrit la couleur finale. Les annotations sont dessinées
en dernier, avec chargement de la couleur et sans écriture de profondeur.
Le contrôle sur 67 × 51 pixels vérifie la lecture de la couleur, le maintien
de la profondeur et l’absence de diffusion d’un repère dans l’image voisine.

## Lecture du film

Chaque vue fournit 80 images brutes de 384 × 512 pixels, quatre octets par
pixel, à 10 images par seconde sur 8 secondes. L'horloge de scène avance à
120 Hz. L'impact intervient après 192 pas de scène (1,60 s), le gros plan
à partir de 2,30 s. La première image échantillonne à 0,05 s, la dernière à
7,95 s. L'état continue jusqu'à 8,00 s. Les 104 lignes du bandeau sont exclues
de la comparaison initiale. La consommation est un cumul en indices de
combustible, hors échelle des jauges. Les fichiers de preuve associent
révision, correspondance des images, mesures, vues décodées et film.
La qualification d'image sur processeur ne mesure pas un débit matériel.
