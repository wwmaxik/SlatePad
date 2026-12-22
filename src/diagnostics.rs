use crate::Action;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use slatepad::Config;
use std::{collections::HashMap, env, fs, process::Command, time::Instant};

fn adb(args: &[&str]) -> Result<String> {
    let output = Command::new("timeout")
        .args(["-k", "1", "5", "adb"])
        .args(args)
        .output()
        .context("Need adb and coreutils timeout")?;
    ensure!(
        output.status.success(),
        "ADB {:?} failed ({}): {}",
        args,
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Serialize)]
struct Status {
    target: Option<String>,
    adb_state: String,
    connection: Option<&'static str>,
    supervisor_selected: bool,
    battery_percent: Option<u16>,
    battery_status: Option<&'static str>,
    power_source: Option<&'static str>,
}

fn status(explicit: Option<&str>, config: &Config) -> Result<Status> {
    let active = config
        .serial
        .as_deref()
        .filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        })
        .and_then(|serial| {
            env::var_os("XDG_RUNTIME_DIR")
                .map(|dir| std::path::PathBuf::from(dir).join(format!("slatepad-{serial}.active")))
        })
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let devices = adb(&["devices", "-l"])?;
    let entries: Vec<_> = devices
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.next()?))
        })
        .collect();
    let target = explicit
        .or(active.as_deref())
        .or(config.serial.as_deref())
        .or_else(|| {
            if entries.len() == 1 {
                Some(entries[0].0)
            } else {
                None
            }
        });
    let state = match target {
        Some(id) => entries
            .iter()
            .find(|(serial, _)| *serial == id)
            .map_or("disconnected", |entry| entry.1),
        None if entries.len() > 1 => "ambiguous",
        None => "disconnected",
    };
    let mut result = Status {
        target: target.map(str::to_owned),
        adb_state: state.to_owned(),
        connection: target.filter(|_| state == "device").map(|id| {
            if id.contains(':') || id.ends_with("._adb-tls-connect._tcp") {
                "wifi"
            } else {
                "usb"
            }
        }),
        supervisor_selected: target.is_some() && target == active.as_deref(),
        battery_percent: None,
        battery_status: None,
        power_source: None,
    };
    if let Some(id) = target.filter(|_| state == "device") {
        if let Ok(data) = adb(&["-s", id, "shell", "dumpsys battery"]) {
            let fields: HashMap<_, _> = data
                .lines()
                .filter_map(|line| line.trim().split_once(": "))
                .collect();
            let level = fields.get("level").and_then(|s| s.parse::<f64>().ok());
            let scale = fields.get("scale").and_then(|s| s.parse::<f64>().ok());
            result.battery_percent = level
                .zip(scale)
                .map(|(l, s)| 100. * l / s)
                .filter(|p| (0. ..=100.).contains(p))
                .map(|p| p.round() as u16);
            result.battery_status = match fields.get("status").copied() {
                Some("2") => Some("charging"),
                Some("3") => Some("discharging"),
                Some("4") => Some("not_charging"),
                Some("5") => Some("full"),
                _ => None,
            };
            result.power_source = [
                ("AC powered", "ac"),
                ("USB powered", "usb"),
                ("Wireless powered", "wireless"),
            ]
            .into_iter()
            .find_map(|(key, name)| (fields.get(key) == Some(&"true")).then_some(name))
            .or_else(|| (fields.get("USB powered") == Some(&"false")).then_some("battery"));
        }
    }
    Ok(result)
}

pub fn run(action: Action, explicit: Option<&str>, config: &Config) -> Result<()> {
    if matches!(action, Action::Doctor) {
        match fs::OpenOptions::new().write(true).open("/dev/uinput") {
            Ok(_) => println!("/dev/uinput: writable"),
            Err(error) => {
                println!("/dev/uinput: {error}. Check device permissions and the uinput module.")
            }
        }
    }
    let status = status(explicit, config)?;
    if let Action::Status { json: true } = action {
        println!("{}", serde_json::to_string(&status)?);
        return Ok(());
    }
    println!(
        "ADB: {} ({})",
        status.adb_state,
        status.target.as_deref().unwrap_or("no selected device")
    );
    match action {
        Action::Status { .. } => {
            println!(
                "Connection: {} · Battery: {}{}",
                status.connection.unwrap_or("—"),
                status
                    .battery_percent
                    .map_or("—".to_owned(), |p| format!("{p}%")),
                status
                    .battery_status
                    .map_or(String::new(), |s| format!(" ({s})"))
            );
            return Ok(());
        }
        _ => ensure!(
            status.adb_state == "device",
            "{}",
            match status.adb_state.as_str() {
                "unauthorized" => "Unlock the tablet and accept the USB debugging prompt.",
                "ambiguous" => "Multiple ADB devices: use --serial or set serial in config.toml.",
                _ => "Check the cable, USB debugging and adb devices -l.",
            }
        ),
    }
    let id = status.target.as_deref().context("No ADB target")?;
    match action {
        Action::Doctor => {
            let abi = adb(&["-s", id, "shell", "getprop ro.product.cpu.abi"])?;
            println!("Android ABI: {}", abi.trim());
            let data = adb(&["-s", id, "shell", "getevent -lp 2>/dev/null"])?;
            let mut found = 0;
            for block in data.split("add device ").skip(1) {
                if ![
                    "ABS_MT_POSITION_X",
                    "ABS_MT_POSITION_Y",
                    "ABS_MT_TRACKING_ID",
                    "ABS_MT_SLOT",
                ]
                .iter()
                .all(|axis| block.contains(axis))
                {
                    continue;
                }
                let path = block
                    .lines()
                    .next()
                    .and_then(|s| s.split_once(": "))
                    .map_or("?", |(_, p)| p.trim());
                let slots = block
                    .lines()
                    .find(|s| s.contains("ABS_MT_SLOT"))
                    .and_then(|s| s.split_once(", max "))
                    .and_then(|(_, s)| s.split(',').next())
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .and_then(|n| n.checked_add(1));
                println!(
                    "Type B sensor: {path} ({} slots)",
                    slots.map_or("unknown".to_owned(), |n| n.to_string())
                );
                found += 1;
            }
            ensure!(
                found > 0,
                "No readable Type B multitouch sensor. Check Android shell permissions and device support."
            );
            if found > 1 {
                println!("Multiple sensors: select the touchscreen with event = \"eventN\".");
            }
            println!("Sensor capabilities read without grabbing the device.");
        }
        Action::Latency { samples } => {
            adb(&["-s", id, "shell", "true"])?;
            let mut times = Vec::new();
            for _ in 0..samples {
                let start = Instant::now();
                adb(&["-s", id, "shell", "true"])?;
                times.push(start.elapsed().as_secs_f64() * 1000.);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            times.sort_by(f64::total_cmp);
            let average = times.iter().sum::<f64>() / f64::from(samples);
            println!(
                "ADB shell RTT over {} (ms, {samples} samples): min {:.1}, mean {average:.1}, p95 {:.1}, max {:.1}",
                status.connection.unwrap_or("ADB"),
                times[0],
                times[(times.len() * 95).div_ceil(100) - 1],
                times[times.len() - 1]
            );
            println!("Includes process and Android shell overhead; not touch-to-cursor latency.");
        }
        Action::Status { .. } => unreachable!(),
    }
    Ok(())
}
