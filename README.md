# SlatePad

Android tablet → ADB → native Linux multitouch touchpad. The Rust bridge forwards touch contacts to a Linux `uinput` device. It does not interpret gestures, emit keyboard shortcuts, or control the desktop. libinput and the desktop handle tapping, scrolling and gestures.

## Requirements

* Linux x86-64 with `adb`, uinput and a libinput desktop (X11 or Wayland).
* Android ARM64 or ARMv7, API 21+, USB debugging enabled and computer authorized. The shell must be allowed to read and exclusively grab a Type B multitouch device. Some vendor builds restrict these operations.
* Optional: [scrcpy](https://github.com/Genymobile/scrcpy) on PATH for `--screen-off` (tested CLI: 5.1). SlatePad also looks for the extracted official Linux archive in `target/scrcpy-linux-x86_64-v5.1/`.

## Build

Install stable Rust with rustup and the Android NDK (tested with 27.2). Set `ANDROID_NDK_HOME` to the extracted NDK directory.

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi
ANDROID_NDK_HOME=/path/to/ndk cargo build --release --locked
```

Both Android executables are embedded in `target/release/slatepad`. The NDK is only needed at build time.

## Run

For interactive setup, run `./target/release/slatepad setup`. It selects an authorized ADB device and readable touch sensor, prompts for rotation, and confirms before replacing an existing configuration. Run SlatePad and move one finger horizontally and vertically to verify orientation. Enable autostart separately if desired (see below).

```bash
adb devices -l
install -Dm644 config.example.toml "${XDG_CONFIG_HOME:-$HOME/.config}/slatepad/config.toml"
./target/release/slatepad
```

Edit `config.toml` to set the ADB `serial`, optional input `event`, `rotate`, `display`, and optional `wifi_ssid`. If no file is present, SlatePad auto-selects the device and sensor and uses normal display mode and zero rotation. Use `--config PATH` for an alternate file. Explicit CLI values override the corresponding settings.

### Display modes

* `normal`: leave the Android display alone.
* `black-panel`: use the optional Android panel at minimum brightness while keeping the sensor awake. Install Android SDK Platform 35, Build Tools 34.0.0, a JDK and `zip`, then run `bash panel/build.sh` and `adb install -r target/panel/SlatePad.apk`. Set `ANDROID_HOME` to your SDK path if it is not `~/android-sdk`.
* `screen-off`: use scrcpy. If the device stops reporting touches with the display off (observed on SM-T295), use `black-panel` instead.

With `display = "black-panel"` and the matching Panel APK installed, set `haptic = true` to request Android haptic feedback for short taps. Taps are detected on the tablet for feedback only; libinput still decides whether they count as clicks. Feedback depends on Android settings and hardware. This option is off by default.

### Automatic connection

Set `serial` to your device’s USB serial in `config.toml`. Run `./target/release/slatepad-auto` in a terminal, or install the user service:

```bash
install -Dm755 target/release/slatepad "$HOME/.local/bin/slatepad"
install -Dm755 target/release/slatepad-auto "$HOME/.local/bin/slatepad-auto"
install -Dm644 slatepad@.service "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/slatepad@.service"
systemctl --user daemon-reload
systemctl --user enable --now slatepad@YOUR_USB_SERIAL.service
```

The service prefers USB. If `wifi_ssid` is set and matches the tablet’s current Wi-Fi network, it enables legacy ADB TCP on port 5555 and can fall back to Wi-Fi when the USB cable is removed. Use this only on a trusted LAN: legacy ADB TCP is not encrypted. After an Android reboot or IP change, reconnect USB if necessary. To turn legacy TCP off, remove `wifi_ssid`, restart the supervisor, then run `adb -s YOUR_USB_SERIAL usb` with the cable connected.

### Android Wireless Debugging (TLS)

On Android 11+, enable **Wireless debugging** in Developer options. Choose **Pair device with pairing code** and run `adb pair TABLET_IP:PAIRING_PORT`; enter the code locally. Configure the tablet's USB `serial` and set `wireless_debugging = true` instead of `wifi_ssid`. With ADB mDNS discovery working (`adb mdns services`), the supervisor uses an already connected `._adb-tls-connect._tcp` transport after verifying the Android serial. If mDNS is unavailable, manually connect using the address and **connection** port shown on the main Wireless debugging screen (`adb connect TABLET_IP:CONNECT_PORT`) and run `slatepad --serial TABLET_IP:CONNECT_PORT`. Pairing and connection ports are different.

### Damaged screen calibration

Use `adb shell getevent -lp` to find the raw axis limits. Set `crop = [left, top, right, bottom]` in `config.toml`, in Android sensor coordinates **before** rotation. For example, `crop = [20, 0, 780, 1280]` ignores the outer strips of an 800×1280 sensor. Contacts outside the rectangle are released and the remaining area maps to the full virtual touchpad. Restart SlatePad after changing the config.

Start with all fingers lifted. Use **Ctrl+C** to stop. If the axes are reversed try `--rotate 90`, `180` or `270`. Select a tablet with `-s SERIAL` and a sensor with `--event event3` if autodetection is ambiguous. `adb shell getevent -lp` lists the available devices.

Enable tap-to-click and two-finger scrolling in the desktop's touchpad settings for **SlatePad Touchpad**. Click mapping, pointer acceleration and gestures are handled by libinput and the desktop. There is no physical click switch.

The helper runs from `/data/local/tmp`, grabs the sensor with `EVIOCGRAB` and releases it on exit or after five seconds without a host heartbeat. While grabbed, touches do not operate Android. `--screen-off` asks scrcpy to turn off the panel and keep Android awake while plugged in. Some digitizers stop sending events when the panel powers down. If that happens, stop SlatePad, wake the tablet with its power button and run without the flag.

## Diagnostics

```bash
./target/release/slatepad doctor
./target/release/slatepad doctor --report
./target/release/slatepad status --json
./target/release/slatepad --serial YOUR_USB_SERIAL latency --samples 20
./target/release/slatepad --serial TABLET_IP:5555 latency --samples 20
./target/release/slatepad --measure
```

`doctor` checks ADB authorization, uinput write access, Android ABI and readable Type B multitouch capabilities without grabbing the sensor. `status --json` reports `target`, `adb_state`, `connection` (`usb` or `wifi`), `supervisor_selected`, `battery_percent`, `battery_status` and `power_source`. Unavailable fields are `null`; `supervisor_selected` means the target matches the supervisor's runtime file, not that input delivery was verified. Both commands follow the active supervisor target unless you pass `--serial` explicitly.

`latency` reports min, mean, p95 and max ADB shell round-trip time in milliseconds. It includes process and Android shell overhead; compare USB and Wi-Fi under similar conditions. `--measure` reports average host parsing, processing and uinput write time per 256 touch frames to stderr. The touchscreen can only be grabbed by one process. If you use the user service, set `measure = true` in `config.toml`, restart `slatepad@YOUR_USB_SERIAL.service`, and read the measurements with `journalctl --user -fu slatepad@YOUR_USB_SERIAL.service` instead of launching a second instance. Neither measurement is physical touch-to-cursor latency.

### Compatibility

Use `slatepad doctor --report` for a shareable JSON report with ADB state, transport, Android API level, sensor slot counts and uinput access. It omits the ADB target, IP, Wi-Fi name, paths and raw device logs.

| Device | USB | Wi-Fi | Black panel | Full screen off |
| --- | --- | --- | --- | --- |
| Samsung Galaxy Tab A 8.0 LTE (2019), SM-T295, Android 11 | Verified | Verified; latency varies | Verified | Touch input stops when the display powers down |

For other models, run `doctor`, then test cursor movement and two-finger scrolling over USB before trying wireless or display modes. Report the model, Android version, transport and results in an issue.

Want the tablet's battery level and USB/Wi-Fi status in your panel? See the optional [Waybar and other panels guide](docs/battery-indicator.md).

* `./target/release/slatepad --probe` creates an idle device for 15 seconds without ADB. Run `udevadm info -q property -n /dev/input/eventN` with the printed node and look for `ID_INPUT_TOUCHPAD=1`.
* If `/dev/uinput` is missing, load the kernel module with `sudo modprobe uinput`. The current user needs write permission to this node.
* `ANDROID_NDK_HOME=/path/to/ndk cargo test -- --ignored` exercises rotation, two contacts and release through a real virtual input node. Requires read access to that node.

## Contributing and license

See [CONTRIBUTING.md](CONTRIBUTING.md) for pull request rules and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community expectations. Licensed under [GNU GPL v3.0 only](LICENSE).
