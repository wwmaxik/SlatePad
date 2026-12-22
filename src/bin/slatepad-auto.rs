//! USB-first supervisor. Only learn a wireless endpoint from a trusted USB serial.
use anyhow::{Context, Result, ensure};
use slatepad::Config;
use std::{
    env, fs,
    net::Ipv4Addr,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

fn adb(args: &[&str]) -> Option<String> {
    let out = Command::new("timeout")
        .args(["-k", "1", "5", "adb"])
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
fn ready(id: &str) -> bool {
    adb(&["-s", id, "get-state"]).as_deref() == Some("device")
}
fn wifi_ip(usb: &str, ssid: &str) -> Option<Ipv4Addr> {
    let status = adb(&["-s", usb, "shell", "cmd wifi status"])?;
    if !status
        .lines()
        .any(|l| l.trim() == format!("Wifi is connected to \"{ssid}\""))
    {
        return None;
    }
    let addresses = adb(&["-s", usb, "shell", "ip -4 addr show wlan0"])?;
    let ip: Ipv4Addr = addresses
        .split_once("inet ")?
        .1
        .split_once('/')?
        .0
        .parse()
        .ok()?;
    ip.is_private().then_some(ip)
}
fn connected(endpoint: &str, usb: &str) -> bool {
    if !ready(endpoint) {
        adb(&["connect", endpoint]);
    }
    let id = adb(&["-s", endpoint, "shell", "getprop ro.serialno"]);
    if id.as_deref() == Some(usb) {
        return true;
    }
    if id.is_some() {
        adb(&["disconnect", endpoint]);
    }
    false
}
fn paired_target(usb: &str) -> Option<String> {
    let devices = adb(&["devices", "-l"])?;
    for line in devices.lines().skip(1) {
        let mut words = line.split_whitespace();
        if let (Some(id), Some("device")) = (words.next(), words.next()) {
            if id.ends_with("._adb-tls-connect._tcp")
                && adb(&["-s", id, "shell", "getprop ro.serialno"]).as_deref() == Some(usb)
            {
                return Some(id.to_owned());
            }
        }
    }
    None
}
fn stop(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}
fn main() -> Result<()> {
    let config = Config::load(None)?;
    let usb = env::args()
        .nth(1)
        .or(config.serial)
        .context("Set serial in config.toml")?;
    ensure!(
        !usb.is_empty()
            && usb
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')),
        "Expected a USB serial"
    );
    let ssid = config.wifi_ssid;
    let tls = config.wireless_debugging;
    ensure!(
        !tls || ssid.is_none(),
        "Choose wireless_debugging or wifi_ssid, not both"
    );
    let dir = env::var_os("XDG_RUNTIME_DIR").expect("Run as a user service");
    let cache = Path::new(&dir).join(format!("slatepad-{usb}.ip"));
    let active = cache.with_extension("active");
    let exe = env::current_exe()?.with_file_name("slatepad");
    let mut ip = ssid
        .as_ref()
        .and_then(|_| fs::read_to_string(&cache).ok())
        .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
        .filter(Ipv4Addr::is_private);
    let mut child: Option<Child> = None;
    let mut current = String::new();
    let mut tick = 0u32;
    let mut armed = false;
    loop {
        let wired = ready(&usb);
        if wired && (tick % 10 == 0 || current != usb) {
            if let Some(found) = ssid.as_deref().and_then(|ssid| wifi_ip(&usb, ssid)) {
                if ip != Some(found) {
                    ip = Some(found);
                    fs::write(&cache, found.to_string())?;
                }
                let port = adb(&["-s", &usb, "shell", "getprop service.adb.tcp.port"]);
                if port.as_deref() != Some("5555") && (!armed || tick % 10 == 0) {
                    armed = true;
                    eprintln!("Enabling ADB TCP on the configured Wi-Fi network");
                    adb(&["-s", &usb, "tcpip", "5555"]);
                    tick = tick.wrapping_add(1);
                    thread::sleep(Duration::from_secs(3));
                    continue;
                }
                if port.as_deref() == Some("5555") {
                    armed = false;
                    connected(&format!("{found}:5555"), &usb);
                }
            } else {
                ip = None;
                let _ = fs::remove_file(&cache);
            }
        }
        let target = if wired {
            usb.clone()
        } else if tls {
            if current.ends_with("._adb-tls-connect._tcp") && ready(&current) {
                current.clone()
            } else {
                paired_target(&usb).unwrap_or_default()
            }
        } else if let Some(addr) = ip {
            let endpoint = format!("{addr}:5555");
            if (current == endpoint && ready(&endpoint)) || connected(&endpoint, &usb) {
                endpoint
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if let Some(c) = child.as_mut() {
            if c.try_wait()?.is_some() {
                child = None;
            }
        }
        if target != current || child.is_none() {
            stop(&mut child);
            let _ = fs::remove_file(&active);
            if !current.is_empty() && !target.is_empty() {
                thread::sleep(Duration::from_secs(1));
            }
            current = target;
            if !current.is_empty() {
                eprintln!(
                    "Starting SlatePad via {}",
                    if wired { "USB" } else { "Wi-Fi" }
                );
                child = Some(Command::new(&exe).args(["-s", &current]).spawn()?);
                fs::write(&active, &current)?;
            }
        }
        tick = tick.wrapping_add(1);
        thread::sleep(Duration::from_secs(2));
    }
}
