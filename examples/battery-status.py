#!/usr/bin/env python3
"""Print one Waybar-compatible JSON object, or plain text with --text."""
import argparse
import html
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib


def status(args):
    target = args.target
    wireless = bool(target and ':' in target)
    if not target:
        serial = args.serial
        if not serial:
            config = Path(os.environ.get('XDG_CONFIG_HOME') or Path.home() / '.config')
            serial = tomllib.loads((config / 'slatepad/config.toml').read_text())['serial']
        runtime = os.environ.get('XDG_RUNTIME_DIR')
        active = Path(runtime) / f'slatepad-{serial}.active' if runtime else None
        target = active.read_text().strip() if active and active.is_file() else serial
        wireless = target != serial
    data = subprocess.check_output(
        ['adb', '-s', target, 'shell', "dumpsys battery; dumpsys batterystats | grep -i 'time remaining' || true"],
        text=True, timeout=5, stderr=subprocess.DEVNULL,
    )
    fields = dict(line.strip().split(': ', 1) for line in data.splitlines() if ': ' in line.strip())
    level = round(int(fields['level']) * 100 / int(fields['scale']))
    if not 0 <= level <= 100:
        raise ValueError('Invalid battery level')
    state = fields['status']
    label = {'2': 'Charging', '3': 'Discharging', '4': 'Not charging', '5': 'Full'}.get(state, 'Connected')
    power = next((name for key, name in [('AC', 'Wall charger'), ('USB', 'USB'), ('Wireless', 'Wireless charger')]
                  if fields.get(f'{key} powered') == 'true'), 'Battery')
    link = f'Wi-Fi · {target}' if wireless else 'USB'
    lines = ['SlatePad', f'Connection: {link}', f'Power: {power}', f'{label} · {level}%']
    if state in ('2', '3'):
        charging = state == '2'
        kind = 'charge' if charging else 'battery'
        match = re.search(rf'(?im)^\s*(?:estimated )?{kind} time remaining:\s*\+?([^\r\n]+)', data)
        seconds = sum(int(n) * {'d': 86400, 'h': 3600, 'm': 60, 's': 1}[unit]
                      for n, unit in re.findall(r'(\d+)([dhms])\b', match[1])) if match else 0
        current = int(fields.get('current now', 0))
        counter = int(fields.get('Charge counter', 0))
        if not seconds and level and counter > 0 and abs(current) >= 50000 and (current > 0) == charging:
            remaining = counter * (100 - level) / level if charging else counter
            seconds = remaining * 3600 / abs(current)
        if seconds > 0:
            hours, minutes = divmod(max(1, round(seconds / 60)), 60)
            lines.append(f'{"Until full" if charging else "Remaining"}: ≈ {hours} h {minutes:02} min')
    for key, divisor, unit in [('temperature', 10, '°C'), ('current now', 1000, 'mA'), ('voltage', 1000, 'V')]:
        if re.fullmatch(r'-?\d+', fields.get(key, '')):
            lines.append(f'{key.capitalize()}: {int(fields[key]) / divisor:g} {unit}')
    return {'text': f'{level}%', 'tooltip': html.escape('\n'.join(lines)), 'class': 'low' if level <= 15 else 'normal'}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    devices = parser.add_mutually_exclusive_group()
    devices.add_argument('--serial', help='USB serial for supervisor-based selection')
    devices.add_argument('--target', help='Explicit ADB serial or host:port')
    parser.add_argument('--text', action='store_true', help='Print only the percentage')
    args = parser.parse_args()
    try:
        result = status(args)
    except (OSError, ValueError, KeyError, ZeroDivisionError, subprocess.SubprocessError):
        result = {'text': ''}
    print(result['text'] if args.text else json.dumps(result, ensure_ascii=False))


if __name__ == '__main__':
    main()
