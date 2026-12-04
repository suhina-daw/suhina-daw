# Cab Loader panel artwork

The images the Cab Loader's compact panel draws (`devices/nam-cab-loader/panel.json`). The device
registry embeds them into the panel's canvas as image assets when it loads the layout
(`crates/device-registry`), so the files here are the only copy.

| File | Asset id | What it is | Size |
|---|---|---|---|
| `background-dark.jpg` | `background-dark` | The speaker cabinet face: black tolex, a dark woven grille and a brushed dark plate, with Suhina's wordmark over the grille's right end. Shown with a dark theme | 1284 × 504, three times the 428 × 168 canvas |
| `background-light.jpg` | `background-light` | The same cabinet in cream tolex with a light grille and a silver plate, its cream wordmark over the grille's right end. Shown when the theme variant in use declares a light color scheme (the panel sheet's `@media (prefers-color-scheme: light)`) | 1284 × 504 |
| `knob.png` | `knob` | A knob's face, the same one the Amp Modeler uses: a flat dark body with a gray rim, transparent around it | 128 × 128 |

The panel draws the pack and file boxes, the **Phase** and **HP** buttons and the knobs over it.
The boxes are the device's own dark or light drawings; the buttons and knobs follow the Amp
Modeler's sheet rules, a dark bezel with cream labels in a dark theme, light metal with dark labels
in a light one, and the theme's accent on a lit button and on the knobs' value arcs. The **Volume**
lane is a dark groove with the accent on its handle. The cabinet's own black and cream are the
device's, as the amp head's are. A panel's sheet is scoped to its device, so this one repeats the
Amp Modeler's shared rules; the two are kept in step.

## Provenance

- **Author:** The Suhina contributors, made with AI image-generation tools. Neither the images nor
  their textures come from another product's artwork or from a stock library. The wordmark is
  Suhina's own, taken from the Amp Modeler's panel artwork, which is also CC0-1.0.
- **License:** CC0-1.0, as Suhina's own content is
  ([CONTRIBUTING.md › Shipped content](../../../CONTRIBUTING.md#shipped-content)).
- **What changed:** the generated cabinet faces were 1632 × 640; they are scaled to 1284 × 504, at
  most 512 KiB and one million pixels an image ([sdk-custom-ui.md](../../../docs/spec/sdk-custom-ui.md)).
  The wordmark was cut from `devices/nam-amp-modeler/panel/background-dark.jpg`, cleaned to its
  letters, and laid over the grille in the same cream on both cabinets. The knob is the Amp
  Modeler's file, kept identical so the two panels share one face.
