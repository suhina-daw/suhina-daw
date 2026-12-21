// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The version information Windows shows for suhina.exe: the product name, what the program
//! is (Task Manager's name for it) and the version, which code signing checks too (#180). Also
//! Suhina's icon (`assets/brand/suhina.ico`, made by `scripts/make_icons.py`), which Explorer, the
//! taskbar, the installer's shortcuts and `.suhina` files show.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/suhina.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Loading another plug-in-heavy project from the window callback can exhaust
        // the default Windows main stack. Reserve 16 MiB, committed on demand.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=suhina=/STACK:16777216");
        }
        let icon = icon.to_str().ok_or("the icon's path is not UTF-8")?;
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "Suhina")
            .set("FileDescription", "Suhina")
            .set("CompanyName", "The Suhina contributors")
            .set("LegalCopyright", "Copyright (C) 2026 The Suhina contributors, GPL-3.0-or-later")
            .compile()?;
    }
    Ok(())
}
