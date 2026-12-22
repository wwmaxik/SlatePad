mod pad;
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use slatepad::{Config, Display};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Alternate TOML configuration file
    #[arg(long)]
    config: Option<PathBuf>,
    /// ADB serial (required when multiple devices are connected)
    #[arg(short, long)]
    serial: Option<String>,
    /// Select a specific input device, e.g. event3
    #[arg(long)]
    event: Option<String>,
    /// Clockwise rotation of raw coordinates
    #[arg(long,value_parser=["0","90","180","270"])]
    rotate: Option<String>,
    /// Turn off the panel via scrcpy while connected
    #[arg(long)]
    screen_off: bool,
    /// Keep the sensor awake behind a black, minimum-brightness Android window
    #[arg(long, conflicts_with = "screen_off")]
    black_panel: bool,
    /// Create an idle Linux touchpad for 15 seconds without ADB
    #[arg(long)]
    probe: bool,
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn main() -> Result<()> {
    let args = Args::parse();
    if args.probe {
        let _pad = pad::Pad::new([0, 1199, 0, 799, 9, 0], false)?;
        std::thread::sleep(Duration::from_secs(15));
        return Ok(());
    }
    let config = Config::load(args.config.as_deref())?;
    let display = match (args.black_panel, args.screen_off) {
        (true, _) => Display::BlackPanel,
        (_, true) => Display::ScreenOff,
        _ => config.display,
    };
    let rotation: u16 = args
        .rotate
        .or(config.rotate)
        .as_deref()
        .unwrap_or("0")
        .parse()?;
    ensure!(matches!(rotation, 0 | 90 | 180 | 270), "Invalid rotation");
    let mut adb = Command::new("adb");
    if let Some(serial) = args.serial.or(config.serial) {
        adb.args(["-s", &serial]);
    }
    let serial = adb.arg("get-serialno").output().context("Install adb")?;
    ensure!(
        serial.status.success(),
        "{}Check adb devices -l",
        String::from_utf8_lossy(&serial.stderr)
    );
    let serial = std::str::from_utf8(&serial.stdout)?.trim();
    ensure!(
        !serial.is_empty() && serial != "unknown",
        "No authorized tablet; check adb devices -l"
    );
    let adb = || {
        let mut cmd = Command::new("adb");
        cmd.args(["-s", serial]);
        cmd
    };
    let abi = adb()
        .args(["shell", "getprop", "ro.product.cpu.abi"])
        .output()?;
    let bytes: &[u8] = match std::str::from_utf8(&abi.stdout)?.trim() {
        "arm64-v8a" => include_bytes!(concat!(env!("OUT_DIR"), "/arm64-v8a")),
        "armeabi-v7a" => include_bytes!(concat!(env!("OUT_DIR"), "/armeabi-v7a")),
        other => bail!("Unsupported Android ABI: {other:?}; check ADB authorization"),
    };
    let event = args.event.or(config.event);
    let event = event.as_deref().unwrap_or("");
    ensure!(
        event.is_empty()
            || event
                .strip_prefix("event")
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())),
        "Expected --event eventN"
    );
    let path = format!("/data/local/tmp/slatepad-{}", std::process::id());
    let mut upload = adb()
        .args(["shell", "-T", &format!("cat > {path} && chmod 700 {path}")])
        .stdin(Stdio::piped())
        .spawn()?;
    upload.stdin.take().unwrap().write_all(bytes)?;
    ensure!(upload.wait()?.success(), "Could not upload Android helper");
    let panel = match (matches!(display, Display::BlackPanel), serial.contains(':')) {
        (true, true) => "wireless",
        (true, false) => "panel",
        _ => "",
    };
    let mut reader = Process(
        adb()
            .args([
                "shell",
                "-T",
                &format!("{path} {event} {panel}; rm -f {path}"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = reader.0.stdin.take().unwrap();
    std::thread::spawn(move || {
        while input.write_all(b".").is_ok() {
            std::thread::sleep(Duration::from_secs(1))
        }
    });
    let mut lines = BufReader::new(reader.0.stdout.take().unwrap()).lines();
    let header = lines
        .next()
        .context("No touch stream; check permissions and device selection")??;
    let mut pad = pad::Pad::new(numbers(&header)?, rotation % 180 != 0)?;
    let _display = if matches!(display, Display::ScreenOff) {
        let local = std::env::current_exe()?
            .parent()
            .unwrap()
            .join("../scrcpy-linux-x86_64-v5.1/scrcpy");
        let bin = if local.is_file() {
            local
        } else {
            "scrcpy".into()
        };
        Some(Process(
            Command::new(bin)
                .args([
                    "-s",
                    serial,
                    "--no-window",
                    "--no-video",
                    "--no-audio",
                    "--no-clipboard-autosync",
                    "--turn-screen-off",
                    "--stay-awake",
                ])
                .spawn()
                .context("Install scrcpy 3+ for --screen-off")?,
        ))
    } else {
        None
    };
    eprintln!("SlatePad active. Ctrl+C to disconnect.");
    for line in lines {
        pad.feed(numbers(&line?)?, rotation)?;
    }
    bail!("Android touch stream disconnected")
}
fn numbers<const N: usize>(line: &str) -> Result<[i32; N]> {
    let mut fields = line.split_whitespace();
    let mut result = [0; N];
    for value in &mut result {
        *value = fields.next().context("Incomplete Android event")?.parse()?;
    }
    Ok(result)
}
