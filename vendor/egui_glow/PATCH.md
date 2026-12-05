# Vendored egui_glow 0.29.1 (shader precision patch)

`egui_glow` ships its GLES shaders with

```glsl
precision mediump float;
```

Half-precision interpolation of the glyph texture coordinates distorts text on
some mobile GPUs: at certain font sizes letters get stray vertical strokes,
clipped edges or shrunken glyphs. Which sizes are affected depends on the
rasterized font size, so the same UI looks fine at one zoom level and broken at
another.

Upstream fixed this in [emilk/egui#6893](https://github.com/emilk/egui/pull/6893)
by requesting `highp` when the device supports it:

```glsl
#if defined(GL_FRAGMENT_PRECISION_HIGH) && GL_FRAGMENT_PRECISION_HIGH == 1
    precision highp float;
#else
    precision mediump float;
#endif
```

This directory is the unmodified `egui_glow` 0.29.1 source from crates.io with
that change applied to `src/shader/fragment.glsl` and `src/shader/vertex.glsl`.
The workspace `Cargo.toml` redirects the crate here with `[patch.crates-io]`.

Remove the patch and the directory once the project upgrades to an eframe/egui
release that contains the fix.

Upstream license: MIT OR Apache-2.0 (https://github.com/emilk/egui).
