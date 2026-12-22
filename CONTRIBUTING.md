# Pull request guidelines

* Keep each PR focused. Describe the problem, your change, and how you verified it.
* Keep the bridge desktop-independent: forward multitouch events without recognizing gestures, synthesizing shortcuts, or adding compositor-specific dependencies.
* Preserve existing configuration and USB-only behavior. Document changes to configuration, dependencies or device support.
* Run `cargo fmt --check`, `rustfmt --check --edition 2024 android.rs`, and `cargo test --locked` with `ANDROID_NDK_HOME` set. For changes to touch handling, run `cargo test --locked -- --ignored` on a host with uinput access.
* For hardware changes, report the Android model/version, connection type, Linux environment, and observed results. Remove personal identifiers, Wi-Fi names, keys, and private logs. Do not include APKs, toolchains, or build outputs.
* Contributions are made under the project's GPL-3.0-only license. Follow the [Code of Conduct](CODE_OF_CONDUCT.md).
