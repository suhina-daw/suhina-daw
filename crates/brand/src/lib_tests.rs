// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The pixel at `index` of a drawing, as RGBA.
fn pixel(image: &[u8], index: usize) -> [u8; 4] {
    let at = index * 4;
    [image[at], image[at + 1], image[at + 2], image[at + 3]]
}

#[test]
fn the_logo_file_is_read_whole() {
    let logo = parse(SVG).unwrap();
    assert_eq!(logo.size, [12525.0, 3663.0]);
    // Six letters with the dot of the i, and the wave in its own color.
    assert_eq!(logo.shapes.len(), 8);
    assert_eq!(logo.shapes.iter().filter(|(_, c)| *c == Some([255, 217, 125])).count(), 1);
    assert!((aspect() - 12525.0 / 3663.0).abs() < 1e-3);
}

#[test]
fn it_draws_the_name_in_the_color_asked_for_and_the_wave_in_its_own() {
    let image = render(400, 117, [10, 20, 30, 255], None).unwrap();
    assert_eq!(image.len(), 400 * 117 * 4);
    let drawn: Vec<[u8; 4]> = (0..400 * 117).map(|i| pixel(&image, i)).filter(|p| p[3] == 255).collect();
    assert!(drawn.contains(&[10, 20, 30, 255]), "the name");
    assert!(drawn.contains(&[255, 217, 125, 255]), "the wave");
    // Most of the box is empty: letters, not a filled rectangle.
    assert!(drawn.len() < 400 * 117 / 2);
}

/// Over a background every pixel is opaque, the background's color where nothing is drawn, so a
/// window can copy it without blending.
#[test]
fn over_a_background_every_pixel_is_opaque() {
    let image = render(120, 35, [240, 240, 240, 255], Some([20, 30, 40])).unwrap();
    assert!((0..120 * 35).all(|i| pixel(&image, i)[3] == 255));
    assert_eq!(pixel(&image, 0), [20, 30, 40, 255], "the corner is the background");
}

#[test]
fn numbers_and_paths_are_read_and_bad_input_is_refused() {
    assert_eq!(numbers("1,2 -3.5-4e1 5"), vec![1.0, 2.0, -3.5, -40.0, 5.0]);
    assert!(path("M0,0L10,0 10,10Z").is_some());
    assert!(path("M0,0C1,1 2,2 3,3Z").is_some());
    assert!(path("M0,0Q1,1 2,2Z").is_none(), "commands it does not read");
    assert!(path("").is_none());
    for bad in ["", "<svg>", "<svg viewBox=\"0 0 0 10\"><path d=\"M0,0L1,1Z\"/></svg>"] {
        assert!(parse(bad).is_none(), "{bad}");
    }
    assert!(parse("<svg viewBox=\"0 0 10 10\"><path d=\"M0,0L10,0 10,10Z\" fill=\"#ff0000\"/></svg>").is_some());
    assert_eq!(color("tomato"), None);
    assert_eq!(color("#FFD97D"), Some(Some([255, 217, 125])));
    assert!(render(0, 10, [255; 4], None).is_none());
    assert!(render(MAX_SIDE + 1, 10, [255; 4], None).is_none());
}
