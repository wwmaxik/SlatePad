//! Standalone Android/Linux evdev reader. Built with rustc and the NDK.
use std::{
    fs::{File, read_dir},
    io::{self, Write},
    os::fd::AsRawFd,
    process::{Command, Stdio},
};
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
        }
    }
    Ok(())
}
