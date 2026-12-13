# Alcairn shared Rust libraries

The root Cargo workspace provides Alcard input actions, localization, the lock recovery journal, shared Settings operations, Bluetooth and outgoing transfers. The graphical crate has its own workspace and lockfile. Application-specific Hello state and the setup protocol live with Hello.

Run the source tests from the repository root. The UI additionally needs pkg-config and the xkbcommon development package. Its optional gamepad feature uses gilrs and needs the libudev development package on Linux. Its artwork feature enables PNG decoding.

```sh
cargo test --locked --workspace --all-features
cargo test --locked --manifest-path rust/crates/alcard-ui/Cargo.toml --all-features
```

Applications can pin this repository as a Git submodule and reference individual crates under `rust/crates/`. Cargo features enable pairing on Settings core and themed artwork on the UI. The UI embeds Alcard Pixel Regular and two battery masks. The other icons under `assets/icons/` support rendering from a development checkout. Installed applications also use the system and user icon directories.

Original software and artwork use GPL-3.0-or-later. Alcard Pixel Regular uses CC0-1.0. See [license notices](THIRD_PARTY_NOTICES.md).

## Bluetooth and outgoing transfers

`alcard-bluetooth` shares the scoped BlueZ pairing agent with Settings and Files. It discovers recipients on the system bus and sends through the session's BlueZ OBEX Object Push service. `alcard-share` prepares attachments, stores folders as temporary ZIP files and manages sequential sends, progress, retry, skip and cancellation. Run these blocking operations on a worker. Drop the batch on cancellation to remove its private archives.

For Cardputer, build `rust/crates/alcard-bluetooth/tools/opp-channel.c` with BlueZ development headers and `-lbluetooth`. The Files package installs it as `/usr/libexec/alcard/opp-channel`. This unprivileged helper queries the selected adapter and remote Object Push service over SDP, with a six-second limit. When available, the returned RFCOMM channel takes precedence over automatic transport selection. An absent helper, missing channel or explicit BlueZ connection failure falls back to default negotiation before sending. Only the caller can request another attempt after `SendFile`.

Use `cargo test --locked -p alcard-bluetooth -- --include-ignored` with dbus-daemon for the isolated pairing and Object Push protocol tests. They use simulated peers. Physical interoperability requires a separate device check.
