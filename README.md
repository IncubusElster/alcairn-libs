# Alcairn shared Rust libraries

The root Cargo workspace provides Alcard input actions, localization, the lock recovery journal and shared Settings operations. The graphical crate has its own workspace and lockfile. Application-specific Hello state and the setup protocol live with Hello.

Run the source tests from the repository root. The UI additionally needs pkg-config and the xkbcommon development package. Its optional gamepad feature uses gilrs and needs the libudev development package on Linux. Its artwork feature enables PNG decoding.

```sh
cargo test --locked --workspace --all-features
cargo test --locked --manifest-path rust/crates/alcard-ui/Cargo.toml --all-features
```

Applications can pin this repository as a Git submodule and reference individual crates under `rust/crates/`. Cargo features enable pairing on Settings core and themed artwork on the UI. The UI embeds Alcard Pixel Regular and two battery masks. The other icons under `assets/icons/` support rendering from a development checkout. Installed applications also use the system and user icon directories.

Original software and artwork use GPL-3.0-or-later. Alcard Pixel Regular uses CC0-1.0. See [license notices](THIRD_PARTY_NOTICES.md).
