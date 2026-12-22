//! Standalone Android/Linux evdev reader. Built with rustc and the NDK.
use std::{
    fs::{File, read_dir},
    io::{self, Write},
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Tap {
    contacts: [bool; 64],
    origin: [[Option<i32>; 2]; 64],
    start: Option<Instant>,
    moved: bool,
    child: Option<Child>,
}

impl Tap {
    fn new() -> Self {
        Self {
            contacts: [false; 64],
            origin: [[None; 2]; 64],
            start: None,
            moved: false,
            child: None,
        }
    }
    fn feed(&mut self, event: &Event, slot: &mut usize, limits: [i64; 2]) {
        match (event.kind, event.code) {
            (3, 47) => *slot = event.value as usize,
            (3, 57) if *slot < self.contacts.len() => {
                if event.value >= 0 {
                    self.start.get_or_insert_with(Instant::now);
                    self.origin[*slot] = [None; 2];
                }
                self.contacts[*slot] = event.value >= 0;
                self.moved |= self.contacts.iter().filter(|&&active| active).count() > 3;
            }
            (3, 53 | 54) if self.contacts.get(*slot) == Some(&true) => {
                let axis = usize::from(event.code - 53);
                let origin = *self.origin[*slot][axis].get_or_insert(event.value);
                self.moved |= (i64::from(event.value) - i64::from(origin)).abs() > limits[axis];
            }
            (0, 3) => self.moved = true,
            (0, 0) if !self.contacts.contains(&true) => {
                let tap = self
                    .start
                    .take()
                    .is_some_and(|start| start.elapsed() <= Duration::from_millis(220))
                    && !self.moved;
                self.moved = false;
                if tap
                    && !self
                        .child
                        .as_mut()
                        .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
                {
                    self.child = Command::new("/system/bin/am")
                        .args([
                            "broadcast",
                            "-a",
                            "io.slatepad.panel.HAPTIC",
                            "-p",
                            "io.slatepad.panel",
                            "--receiver-registered-only",
                        ])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .ok();
                }
            }
            _ => {}
        }
    }
}
struct Panel;
impl Panel {
    fn open(wireless: bool) -> io::Result<Self> {
        let output = Command::new("/system/bin/am")
            .args(["start", "-W", "-n", "io.slatepad.panel/.Panel"])
            .args(["--ez", "wireless", if wireless { "true" } else { "false" }])
            .stdin(Stdio::null())
            .output()?;
        if !output.status.success() || String::from_utf8_lossy(&output.stderr).contains("Error") {
            return Err(io::Error::other(
                "Install panel/SlatePad.apk before using --black-panel",
            ));
        }
        Ok(Self)
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        let _ = Command::new("/system/bin/am")
            .args(["force-stop", "io.slatepad.panel"])
            .stdin(Stdio::null())
            .output();
    }
}
#[repr(C)]
#[derive(Default)]
struct Event {
    time: [isize; 2],
    kind: u16,
    code: u16,
    value: i32,
}
#[repr(C)]
struct Poll {
    fd: i32,
    events: i16,
    ready: i16,
}
unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, ...) -> i32;
    fn poll(fds: *mut Poll, n: u32, timeout: i32) -> i32;
    fn read(fd: i32, buf: *mut Event, size: usize) -> isize;
}
fn axis(fd: i32, code: usize) -> Option<[i32; 6]> {
    let mut info = [0; 6];
    // EVIOCGABS: input_absinfo contains six signed 32-bit integers.
    (unsafe { ioctl(fd, 0x80184540 + code, info.as_mut_ptr()) } >= 0 && info[2] > info[1])
        .then_some(info)
}
fn main() -> io::Result<()> {
    let choice = std::env::args().skip(1).find(|s| s.starts_with("event"));
    let panel = std::env::args()
        .skip(1)
        .find(|s| s == "panel" || s == "wireless");
    let mut devices = vec![];
    for entry in read_dir("/dev/input")? {
        let path = entry?.path();
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let fd = file.as_raw_fd();
        if let (Some(x), Some(y), Some(slot), Some(_)) =
            (axis(fd, 53), axis(fd, 54), axis(fd, 47), axis(fd, 57))
        {
            eprintln!(
                "{}: {} x {}, {} slots",
                path.display(),
                x[2] - x[1] + 1,
                y[2] - y[1] + 1,
                slot[2] + 1
            );
            if choice.as_ref().is_none_or(|s| path.ends_with(s)) {
                devices.push((file, x, y, slot));
            }
        }
    }
    if devices.len() != 1 {
        return Err(io::Error::other(
            "Expected one readable Type B touchscreen; see --event and adb shell getevent -lp",
        ));
    }
    let (file, x, y, slot) = devices.pop().unwrap();
    let fd = file.as_raw_fd();
    // EVIOCGRAB is released automatically on close, including process death.
    if unsafe { ioctl(fd, 0x40044590, 1i32) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::ResourceBusy {
            return Err(io::Error::new(
                error.kind(),
                "Touchscreen already grabbed by another process",
            ));
        }
        return Err(error);
    }
    let _panel = panel.map(|s| Panel::open(s == "wireless")).transpose()?;
    let mut out = io::BufWriter::with_capacity(4096, io::stdout().lock());
    writeln!(
        out,
        "{} {} {} {} {} {}",
        x[1], x[2], y[1], y[2], slot[2], slot[0]
    )?;
    out.flush()?;
    let mut fds = [
        Poll {
            fd: 0,
            events: 1,
            ready: 0,
        },
        Poll {
            fd,
            events: 1,
            ready: 0,
        },
    ];
    let mut event = Event::default();
    let mut tap = std::env::args().any(|arg| arg == "haptic").then(Tap::new);
    let mut tap_slot = slot[0] as usize;
    let tap_limits = [
        (i64::from(x[2]) - i64::from(x[1])) / 40,
        (i64::from(y[2]) - i64::from(y[1])) / 40,
    ];
    let mut heartbeat = std::time::Instant::now();
    while heartbeat.elapsed().as_secs() < 5 {
        if unsafe { poll(fds.as_mut_ptr(), 2, 1000) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if fds[0].ready != 0 {
            if unsafe { read(0, &mut event, 1) } != 1 {
                break;
            }
            heartbeat = std::time::Instant::now();
        }
        if fds[1].ready != 0 {
            let size = size_of::<Event>();
            if unsafe { read(fd, &mut event, size) } != size as isize {
                break;
            }
            if (event.kind == 3 && matches!(event.code, 47 | 53 | 54 | 57)) || event.kind == 0 {
                writeln!(out, "{} {} {}", event.kind, event.code, event.value)?;
                if event.kind == 0 && matches!(event.code, 0 | 3) {
                    out.flush()?;
                }
            }
            if let Some(tap) = &mut tap {
                tap.feed(&event, &mut tap_slot, tap_limits);
            }
        }
    }
    Ok(())
}
