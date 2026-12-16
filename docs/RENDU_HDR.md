# Linear radiance and photographic development

A renderer created with `MeshRenderer::headless_developed` or
`MeshRenderer::for_surface_developed` draws the scene as linear radiance and
develops it into the display target in separate passes. Renderers created with
`headless` or `for_surface` keep their existing direct display encoding, so
every previous pixel contract is unchanged.

## Scene target

The main, reflected and submerged colour passes, particles and discharge arcs
use `SCENE_FORMAT` (`Rgba16Float`). The scene shader keeps radiance unclamped:
negative values and NaN become zero, and values are capped at 65504, the
largest finite half-float. The built-in display shoulder of the direct path is
not applied. Mirror and pool-bed textures therefore also hold linear radiance.
`set_background` is a linear radiance in [0, 1] in both modes.

At 1440 × 900 the scene target holds 10,368,000 payload bytes and the glow
chain at most a third of that again. These are size calculations, not device
measurements.

## Development passes

Each submitted frame records, after the scene passes:

1. **Metering** (automatic exposure only). A compute pass builds a 256-bin
   histogram of log2 luminance over [-12, 12]; bin zero collects black and
   invalid samples and is ignored. A one-invocation pass takes the geometric
   mean of the pixels between the 10th and 90th percentiles, clamps it to
   `[min_log2, max_log2]` and adapts the stored value in log2 space by the
   `adaptation` fraction. The first frame, a call to `reset_exposure` and a
   switch from manual to automatic adopt the metered value directly.
   Adaptation is counted in developed frames, not seconds, so it stays
   deterministic for offscreen capture.
2. **Glow.** Up to `MAX_GLOW_LEVELS` successively halved levels are reduced
   with a 13-tap filter; the first reduction weights each group by
   `1 / (1 + luminance)` to keep isolated texels from flickering. The levels
   are then expanded with a 3 × 3 tent and added onto the next finer level.
3. **Display.** Radiance is mixed with the normalized glow by the `glow`
   fraction, so total energy is preserved. The exposure gain, white balance and
   saturation are applied, then a rational display curve with a linear toe and
   an asymptotic shoulder, then the exact piecewise sRGB transfer. Optional
   per-pixel noise of ±0.5 quantum is added in encoded space before 8-bit
   storage. Hardware sRGB targets receive the decoded value.

Automatic exposure maps the metered mean to 18 % reflectance, which the curve
displays near code value 125 of 255. `compensation` adds stops after
metering. Manual exposure applies a fixed gain of `2^stops`.

The physical sky (`set_physical_sky`) already delivers radiance pre-exposed
by its own photometric exposure. With `Metering::Manual { stops: 0.0 }` the
developed image keeps that exposure; automatic metering adapts on top of it.

When the Studio capture lens is active, development writes into the lens
input and the lens runs afterwards. The overlay is drawn after development, so
annotations are never exposed, spread or tone-shaped.

## Validation and errors

`PostProcess::validate` rejects non-finite or out-of-range settings with
`MeshError::InvalidColor`; `set_post_process` returns the same error on a
renderer created without development. `PostProcess::develop_reference` and
`PostProcess::metered_gain` are the CPU references.

```bash
cargo test -p extrem_gpu --lib develop
cargo run -p extrem_gpu --example develop_qualification --locked
```

The qualification renders on the selected adapter and checks: manual
development of every pixel against the CPU reference within one code value;
metered uniform scenes against the reference within the histogram bin width
and their independence from scene scale; monotonic convergence of gradual
adaptation; a glow halo that appears only with glow enabled, falls off with
distance and does not brighten the emitter; development at an odd extent after
resize; and rejection of invalid settings and of settings on a direct-encoding
renderer.

Software rasterizer evidence covers correctness for that environment only. It
is not a frame-time or throughput measurement.

## Not yet covered

Temporal anti-aliasing is delivered separately (see
[ANTICRENELAGE_TEMPOREL.md](ANTICRENELAGE_TEMPOREL.md)); motion blur, physically based camera units tied to
photometric lights, local tone mapping and colour grading tables are separate
increments listed in [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md).
