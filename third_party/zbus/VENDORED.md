# zbus 5.19.0

The MIT-licensed library from [crates.io](https://crates.io/crates/zbus/5.19.0)
at [upstream commit 7518d73](https://github.com/z-galaxy/zbus/tree/7518d73db4dbf830ec1c9c43865bf8aeae9a8ffd/zbus).
The archive's SHA-256 is `5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.

The import keeps `src/`, the README included by the library, the MIT license and the
published Cargo manifest with the example, integration test and benchmark targets removed.

## D-Bus header extensions

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html) affects the
D-Bus connections used by both Linux real-time scheduling (rtkit) and screen readers
(AccessKit and AT-SPI). The upstream fix shipped in [zbus 6.9.0](https://github.com/z-galaxy/zbus/pull/2251).
The published Unix adapter and AT-SPI crates still require zbus 5.

The workspace patches crates.io to `5.19.0+suhina.1`. The changes under `src/message/`
adapt the upstream behavior to the version 5 decoder.

- `field_code.rs` and `fields.rs` distinguish reserved code zero from extension codes.
  For an extension, the decoder consumes the variant with Serde's `IgnoredAny` and continues
  with the next field. Known fields retain their type checks.
- `header.rs` reads the flags byte and keeps the bits that version 5 understands.
  Unknown bits used to make the primary header fail before any fields could be decoded.

On Linux, `cargo test --locked -p suhina-realtime --test dbus` exercises the shared decoder
without a running bus. Check all consumers with
`cargo tree --locked --workspace --all-features --target all -i zbus`.

Cargo-deny matches crates.io advisories by source. While this copy is local, check new
[zbus advisories](https://rustsec.org/packages/zbus.html) against it manually. Remove the
patch, the workspace exclusion and this directory when both consumers can use a fixed
release from crates.io (see [#616](https://github.com/suhina-daw/suhina-daw/issues/616)).
