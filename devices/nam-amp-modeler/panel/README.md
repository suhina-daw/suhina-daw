# Amp Modeler panel artwork

The images the Amp Modeler's compact panel draws (`devices/nam-amp-modeler/panel.json`). The
device registry embeds them into the panel's canvas as image assets when it loads the layout
(`crates/device-registry`), so the files here are the only copy.

| File | Asset id | What it is | Size |
|---|---|---|---|
| `background-dark.jpg` | `background-dark` | The amp head behind the controls, in black tolex with a dark grille: the frame, the grille the dropdowns, steppers and buttons sit on, the logo and the brushed plate under the knobs. Shown with a dark theme | 1284 × 504, three times the 428 × 168 canvas |
| `background-light.jpg` | `background-light` | The same head in cream tolex with a light grille and a bright plate. Shown when the theme variant in use declares a light color scheme (the panel sheet's `@media (prefers-color-scheme: light)`) | 1284 × 504 |
| `knob.png` | `knob` | A knob's face, the same on either head: a flat dark body with a gray rim, transparent around it | 128 × 128 |

The panel draws the value's arc around a knob and its pointer over it, in the theme's text
color where that reads on the dark face and in a light ink where it does not (in
`knob-pointer`'s color where the theme gives one); no theme's knob artwork replaces the face.
The panel's own style sheet (`ui.style` in `panel.json`) gives the EQ, HQ and Mono buttons their
look, a dark bezel lit in the theme's accent while on, with `image: none` so no theme's button
artwork replaces it. The theme's accent (`var(--accent)`) also colors the knobs' value arcs; the
head's black and cream are the device's own. Because a panel's sheet is scoped to its device, the
Cab Loader's panel sheet repeats these shared rules; the two are kept in step. The originals' dark
slots marked where each control sits; they are filled with the grille here, and the panel draws the
other controls' boxes in the theme's colors.

## Provenance

- **Author:** juhamikael (the Suhina maintainer), made with AI image-generation tools. Neither
  the images nor their textures come from another product's artwork or from a stock library.
- **License:** CC0-1.0, as Suhina's own content is
  ([CONTRIBUTING.md › Shipped content](../../../CONTRIBUTING.md#shipped-content)).
- **What changed:** scaled down from the originals to fit the SDK's image limits
  ([sdk-custom-ui.md](../../../docs/spec/sdk-custom-ui.md)), at most 512 KiB and one million
  pixels an image: the backgrounds from 1712 × 672, their control slots filled with grille copied
  from beside them; the knobs cropped to their circles from 1024 × 1024.
