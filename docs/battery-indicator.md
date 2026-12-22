# Battery indicator for Waybar

![Cropped Waybar screenshot showing the SlatePad icon and 88% charge](waybar-battery.png)

The module shows the percentage in the bar. Hover over it for the connection (USB or Wi-Fi), power source, charging status, and temperature, current, voltage and approximate time remaining when Android provides enough data.

## Install

Requires Python 3.11+ and `adb`. From the repository directory:

```bash
install -Dm755 examples/battery-status.py "$HOME/.local/bin/slatepad-battery"
"$HOME/.local/bin/slatepad-battery"
```

With `slatepad-auto`, set the USB `serial` in your SlatePad TOML config. The script follows the supervisor's active transport. Without the supervisor, pass `--target YOUR_USB_SERIAL` or `--target TABLET_IP:5555` to select an already-connected ADB device explicitly.

## Configure Waybar

Edit the config your Waybar instance actually loads (normally `~/.config/waybar/config` or `config.jsonc`; see `waybar -c` if overridden). Add `"custom/slatepad"` to `modules-right` and merge this entry into the top-level config object:

```json
{
  "custom/slatepad": {
    "format": "<span font_family=\"JetBrainsMono Nerd Font\">󰟸</span>  {}",
    "exec": "$HOME/.local/bin/slatepad-battery",
    "return-type": "json",
    "interval": 15,
    "hide-empty-text": true,
    "tooltip": true
  }
}
```

Without a Nerd Font, use `"format": "Touchpad {}"`. Add the following to the stylesheet loaded by Waybar (normally `~/.config/waybar/style.css`):

```css
#custom-slatepad {
    background: #dbd5cd;
    color: #242228;
    border-radius: 6px;
    margin: 4px 3px;
    padding: 0 9px;
}
#custom-slatepad.low { color: #85483c; font-weight: bold; }
```

Reload with `pkill -USR2 -x waybar`. The indicator hides when no battery reading is available.

## Other panels

For a panel or widget with a command module, run `slatepad-battery --text` every 15 seconds to display just the percentage. Panels that accept JSON can use the default output: `text`, `tooltip`, and `class`. No Waybar integration is required by SlatePad itself.
