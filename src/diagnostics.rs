use crate::Action;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use slatepad::Config;
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::Command,
    time::Instant,
};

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

fn sensors(id: &str) -> Result<Vec<(String, Option<u32>)>> {
    let data = adb(&["-s", id, "shell", "LC_ALL=C getevent -lp 2>/dev/null"])?;
    let sensors: Vec<_> = data
        .split("add device ")
        .skip(1)
        .filter_map(|block| {
            if ![
                "ABS_MT_POSITION_X",
                "ABS_MT_POSITION_Y",
                "ABS_MT_TRACKING_ID",
                "ABS_MT_SLOT",
            ]
            .iter()
            .all(|axis| block.contains(axis))
            {
                return None;
            }
            let (_, path) = block.lines().next()?.split_once(": ")?;
            let event = path.trim().strip_prefix("/dev/input/event")?;
            if event.is_empty() || !event.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let slots = block
                .lines()
                .find(|line| line.contains("ABS_MT_SLOT"))
                .and_then(|line| line.split_once(", max "))
                .and_then(|(_, n)| n.split(',').next())
                .and_then(|n| n.trim().parse::<u32>().ok())
                .and_then(|n| n.checked_add(1));
            Some((format!("event{event}"), slots))
        })
        .collect();
    ensure!(!sensors.is_empty(), "No readable Type B multitouch sensor");
    Ok(sensors)
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}: ");
    io::stdout().flush()?;
    let mut line = String::new();
    ensure!(io::stdin().read_line(&mut line)? > 0, "Setup cancelled");
    Ok(line.trim().to_owned())
}

fn setup(explicit: Option<&str>, mut config: Config, path: Option<PathBuf>) -> Result<()> {
    let devices = adb(&["devices", "-l"])?;
    let mut ids = Vec::new();
    for line in devices.lines().skip(1) {
        let mut words = line.split_whitespace();
        if let (Some(id), Some("device")) = (words.next(), words.next()) {
            ids.push(id);
        }
    }
    ensure!(
        !ids.is_empty(),
        "Connect a tablet and authorize USB debugging first"
    );
    let id = match explicit {
        Some(id) => id.to_owned(),
        None if ids.len() == 1 => ids[0].to_owned(),
        None => prompt(&format!("ADB device ({})", ids.join(", ")))?,
    };
    ensure!(
        ids.contains(&id.as_str()),
        "Choose an authorized ADB device from the list"
    );
    let found = sensors(&id)?;
    let event = if found.len() == 1 {
        found[0].0.clone()
    } else {
        let names = found
            .iter()
            .map(|(event, _)| event.as_str())
            .collect::<Vec<_>>();
        let event = prompt(&format!("Touchscreen ({})", names.join(", ")))?;
        ensure!(
            names.contains(&event.as_str()),
            "Choose an event from the list"
        );
        event
    };
    let default = config.rotate.as_deref().unwrap_or("0");
    let rotation = prompt(&format!("Clockwise rotation: 0/90/180/270 [{default}]"))?;
    let rotation = if rotation.is_empty() {
        default.to_owned()
    } else {
        rotation
    };
    ensure!(
        matches!(rotation.as_str(), "0" | "90" | "180" | "270"),
        "Invalid rotation"
    );
    if config.serial.as_deref() != Some(&id) {
        config.crop = None;
    }
    config.serial = Some(id);
    config.event = (found.len() > 1).then_some(event);
    config.rotate = Some(rotation);
    let path = path
        .or_else(Config::path)
        .context("No configuration path")?;
    if path.exists() && prompt(&format!("Replace {} [y/N]", path.display()))? != "y" {
        return Ok(());
    }
    let text = toml::to_string_pretty(&config)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, text)?;
    println!(
        "Saved {}. Run slatepad to check cursor direction; adjust rotate if needed.",
        path.display()
    );
    Ok(())
}

pub fn run(
    action: Action,
    explicit: Option<&str>,
    config: Config,
    path: Option<PathBuf>,
) -> Result<()> {
    if matches!(action, Action::Setup) {
        return setup(explicit, config, path);
    }
    if matches!(action, Action::Doctor { report: true }) {
        let status = status(explicit, &config).ok();
        let id = status
            .as_ref()
            .filter(|s| s.adb_state == "device")
            .and_then(|s| s.target.as_deref());
        let sdk = id
            .and_then(|id| adb(&["-s", id, "shell", "getprop ro.build.version.sdk"]).ok())
            .and_then(|s| s.trim().parse::<u32>().ok());
        let slots = id
            .and_then(|id| sensors(id).ok())
            .map(|s| s.into_iter().map(|(_, slots)| slots).collect::<Vec<_>>());
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "slatepad_version": env!("CARGO_PKG_VERSION"),
                "uinput_writable": fs::OpenOptions::new().write(true).open("/dev/uinput").is_ok(),
                "adb_state": status.as_ref().map(|s| s.adb_state.as_str()),
                "connection": status.as_ref().and_then(|s| s.connection),
                "android_sdk": sdk, "sensor_slots": slots,
            }))?
        );
        return Ok(());
    }
    if matches!(action, Action::Doctor { .. }) {
        match fs::OpenOptions::new().write(true).open("/dev/uinput") {
            Ok(_) => println!("/dev/uinput: writable"),
            Err(error) => {
                println!("/dev/uinput: {error}. Check device permissions and the uinput module.")
            }
        }
    }
    let status = status(explicit, &config)?;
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
        Action::Doctor { .. } => {
            let abi = adb(&["-s", id, "shell", "getprop ro.product.cpu.abi"])?;
            println!("Android ABI: {}", abi.trim());
            let found = sensors(id)?;
            for (event, slots) in &found {
                println!(
                    "Type B sensor: /dev/input/{event} ({} slots)",
                    slots.map_or("unknown".to_owned(), |n| n.to_string())
                );
            }
            if found.len() > 1 {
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
        Action::Status { .. } | Action::Setup => unreachable!(),
    }
    Ok(())
}
