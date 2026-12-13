# Hôte WebGPU pour plusieurs produits

Le module `extrem_web` peut être compilé seul pour WebAssembly. Le moteur natif expose aussi `extrem_engine::web`. L’initialisation attend les promesses du navigateur dans `extrem_gpu::GpuContext::for_surface_async`. Le moteur conserve une seule implémentation de la sélection de l’adaptateur et de la configuration de surface.

## Portée

Le prototype de la branche `agent/feat-web-runtime` au commit `1190c2715bb87d07f10b3fcb6f5da0856c0c2940` a été adapté au moteur commun. La surface utilise le présentateur de validation de `extrem_gpu`. Les maillages indexés, les matériaux et les instances restent dans le chemin de rendu existant. Le présentateur Web affiche un triangle de validation. Le port du jeu Relay sur navigateur reste à réaliser.

Un contexte sécurisé et une fonction `navigator.gpu.requestAdapter` sont nécessaires. La sonde `webGl2Exposed()` indique uniquement la présence du constructeur. Elle ne crée aucun contexte WebGL et ne déclenche aucun basculement automatique.

## Construire le module

```sh
rustup target add wasm32-unknown-unknown
cargo test --locked -p extrem_web
cargo build --locked -p extrem_web --lib --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.128 --locked
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/debug/extrem_web.wasm
```

La version de l’outil doit suivre celle de `wasm-bindgen` dans Cargo.lock. L’artefact de CI est le module brut, avant génération des liaisons JavaScript.

## Utilisation

Le site hôte fournit un élément `<canvas id="viewport" style="width: 80vw; height: 60vh"></canvas>` avec des dimensions CSS positives et indépendantes du tampon interne.

```js
import init, { WebRuntime } from "./pkg/extrem_web.js"
await init()
const host = await WebRuntime.connect("viewport")
function draw() {
  const status = host.frame()
  if (status === "Validation" || status === "Lost") {
    console.error(status)
    return
  }
  requestAnimationFrame(draw)
}
requestAnimationFrame(draw)
```

Le navigateur pilote la cadence. Une page masquée, une pause explicite via `host.pause(true)` ou un canvas réduit à zéro suspend l’acquisition. Au retour, le module recalcule la taille physique à partir du ratio de pixels. Les limites sont de 4 096 pixels par axe et de 8 388 608 pixels au total. Un dépassement renvoie une erreur. La compilation et les tests natifs ne qualifient ni un navigateur précis ni un pilote graphique.
