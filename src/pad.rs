use anyhow::{Context, Result, bail, ensure};
use evdev::{
    AbsInfo, AbsoluteAxisCode as A, AttributeSet, InputEvent, KeyCode as K, PropType,
    UinputAbsSetup, uinput::VirtualDevice,
};

const TOOLS: [K; 5] = [
    K::BTN_TOOL_FINGER,
    K::BTN_TOOL_DOUBLETAP,
    K::BTN_TOOL_TRIPLETAP,
    K::BTN_TOOL_QUADTAP,
    K::BTN_TOOL_QUINTTAP,
];
#[cfg(test)]
#[test]
#[ignore = "requires /dev/uinput and read access to the resulting event node"]
fn multitouch_roundtrip() -> Result<()> {
    let mut pad = Pad::new([0, 1000, 0, 500, 4, 0], true)?;
    let path = pad.device.enumerate_dev_nodes_blocking()?.next().unwrap()?;
    // Let udev apply the input group's permissions before opening the node.
    std::process::Command::new("udevadm")
        .arg("settle")
        .status()?;
    let mut dev = evdev::Device::open(path)?;
    dev.grab()?;
    dev.set_nonblocking(true)?;
    for event in [
        [3, 57, 7],
        [3, 53, 250],
        [3, 54, 100],
        [3, 47, 1],
        [3, 57, 8],
        [3, 53, 500],
        [3, 54, 250],
        [0, 0, 0],
    ] {
        pad.feed(event, 90)?;
    }
    let events: Vec<_> = dev
        .fetch_events()?
        .map(|e| (e.event_type().0, e.code(), e.value()))
        .collect();
    for expected in [
        (1, K::BTN_TOOL_DOUBLETAP.0, 1),
        (3, 53, 2160),
        (3, 54, 1350),
        (3, 57, 8),
        (3, 54, 2700),
    ] {
        assert!(events.contains(&expected), "{events:?}");
    }
    for event in [[3, 57, -1], [3, 47, 0], [3, 57, -1], [0, 0, 0]] {
        pad.feed(event, 90)?;
    }
    assert!(
        dev.fetch_events()?
            .any(|e| e.code() == K::BTN_TOUCH.0 && e.value() == 0)
    );
    assert!(pad.set_crop(Some([100, 50, 1100, 450])).is_err());
    pad.set_crop(Some([100, 50, 900, 450]))?;
    for event in [[3, 57, 9], [3, 53, 500], [3, 54, 250], [0, 0, 0]] {
        pad.feed(event, 0)?;
    }
    let events: Vec<_> = dev.fetch_events()?.collect();
    assert!(events.iter().any(|e| e.code() == 53 && e.value() == 1350));
    assert!(events.iter().any(|e| e.code() == 54 && e.value() == 2700));
    pad.feed([3, 53, 950], 0)?;
    pad.feed([0, 0, 0], 0)?;
    assert!(
        dev.fetch_events()?
            .any(|e| e.code() == 57 && e.value() == -1)
    );
    pad.feed([3, 53, 500], 0)?;
    pad.feed([0, 0, 0], 0)?;
    assert!(
        dev.fetch_events()?
            .any(|e| e.code() == 57 && e.value() == 9)
    );
    Ok(())
}
#[derive(Clone, Copy, Default)]
struct Contact {
    id: Option<i32>,
    x: i32,
    y: i32,
}
pub struct Pad {
    crop: Option<[i32; 4]>,
    device: VirtualDevice,
    bounds: [i32; 6],
    size: (i32, i32),
    contacts: Vec<Contact>,
    current: usize,
    previous: Vec<Contact>,
}
fn coords(
    c: Contact,
    [left, right, top, bottom, _, _]: [i32; 6],
    (w, h): (i32, i32),
    rotation: u16,
) -> (i32, i32) {
    let scale = |v: i32, min: i32, max: i32| {
        (v.clamp(min, max) as f64 - min as f64) / (max as f64 - min as f64)
    };
    let x = scale(c.x, left, right);
    let y = scale(c.y, top, bottom);
    let (x, y) = match rotation {
        90 => (1. - y, x),
        180 => (1. - x, 1. - y),
        270 => (y, 1. - x),
        _ => (x, y),
    };
    ((x * w as f64).round() as i32, (y * h as f64).round() as i32)
}
impl Pad {
    pub fn new(bounds: [i32; 6], swap: bool) -> Result<Self> {
        let [l, r, t, b, max, slot] = bounds;
        ensure!(
            l < r && t < b && (1..=63).contains(&max) && (0..=max).contains(&slot),
            "Invalid touch axes"
        );
        let ratio = (r as f64 - l as f64) / (b as f64 - t as f64);
        let ratio = if swap { 1. / ratio } else { ratio };
        // Model the longer side as 135 mm, with 40 units/mm.
        let w = (5400. * ratio.min(1.)) as i32;
        let h = (5400. * (1. / ratio).min(1.)) as i32;
        let keys = AttributeSet::from_iter(
            [K::BTN_LEFT, K::BTN_TOUCH]
                .into_iter()
                .chain(TOOLS.into_iter().take(max as usize + 1)),
        );
        let mut builder = VirtualDevice::builder()
            .context("Need write access to /dev/uinput")?
            .name("SlatePad Touchpad")
            .with_keys(&keys)?
            .with_properties(&AttributeSet::from_iter([
                PropType::POINTER,
                PropType::BUTTONPAD,
            ]))?;
        for (code, end, res) in [
            (A::ABS_X, w, 40),
            (A::ABS_Y, h, 40),
            (A::ABS_MT_POSITION_X, w, 40),
            (A::ABS_MT_POSITION_Y, h, 40),
            (A::ABS_MT_SLOT, max, 0),
            (A::ABS_MT_TRACKING_ID, 65535, 0),
        ] {
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(
                code,
                AbsInfo::new(0, 0, end, 0, 0, res),
            ))?;
        }
        let mut device = builder.build()?;
        for node in device.enumerate_dev_nodes_blocking()? {
            eprintln!("SlatePad Touchpad: {}", node?.display());
        }
        let contacts = vec![Contact::default(); max as usize + 1];
        Ok(Self {
            crop: None,
            device,
            bounds,
            size: (w, h),
            current: slot as usize,
            previous: contacts.clone(),
            contacts,
        })
    }
    pub fn set_crop(&mut self, crop: Option<[i32; 4]>) -> Result<()> {
        if let Some([l, t, r, b]) = crop {
            let [min_x, max_x, min_y, max_y, _, _] = self.bounds;
            ensure!(
                min_x <= l && l < r && r <= max_x && min_y <= t && t < b && b <= max_y,
                "crop must be an ordered rectangle within Android sensor bounds"
            );
        }
        self.crop = crop;
        Ok(())
    }

    pub fn feed(&mut self, [kind, code, value]: [i32; 3], rotation: u16) -> Result<()> {
        match (kind, code) {
            (0, 3) => bail!("Input buffer overflow; reconnect to resynchronize"),
            (0, 0) => self.frame(rotation)?,
            (3, 47) => {
                ensure!((value as usize) < self.contacts.len(), "Invalid slot");
                self.current = value as usize;
            }
            (3, 57) => self.contacts[self.current].id = (value >= 0).then_some(value),
            (3, 53) => self.contacts[self.current].x = value,
            (3, 54) => self.contacts[self.current].y = value,
            _ => {}
        }
        Ok(())
    }
    fn frame(&mut self, rotation: u16) -> Result<()> {
        let mut contacts = self.contacts.clone();
        let mut bounds = self.bounds;
        if let Some([l, t, r, b]) = self.crop {
            bounds[..4].copy_from_slice(&[l, r, t, b]);
            for contact in &mut contacts {
                if !(l..=r).contains(&contact.x) || !(t..=b).contains(&contact.y) {
                    contact.id = None;
                }
            }
        }
        let mut events = Vec::with_capacity(24);
        let count = |cs: &[Contact]| cs.iter().filter(|c| c.id.is_some()).count().min(5);
        let n = count(&contacts);
        let old = count(&self.previous);
        let key = |k: K, on: bool| InputEvent::new(1, k.0, on as i32);
        let abs = |a: A, v| InputEvent::new(3, a.0, v);
        if n != old {
            events.push(key(K::BTN_TOUCH, n > 0));
            if old > 0 {
                events.push(key(TOOLS[old - 1], false))
            }
            if n > 0 {
                events.push(key(TOOLS[n - 1], true))
            }
        }
        let mut primary = None;
        for (i, (&c, prev)) in contacts.iter().zip(&self.previous).enumerate() {
            if c.id.is_none() && prev.id.is_none() {
                continue;
            }
            events.push(abs(A::ABS_MT_SLOT, i as i32));
            if c.id != prev.id {
                events.push(abs(A::ABS_MT_TRACKING_ID, c.id.unwrap_or(-1)))
            }
            if c.id.is_some() {
                let (x, y) = coords(c, bounds, self.size, rotation);
                primary.get_or_insert((x, y));
                events.extend([abs(A::ABS_MT_POSITION_X, x), abs(A::ABS_MT_POSITION_Y, y)]);
            }
        }
        if let Some((x, y)) = primary {
            events.extend([abs(A::ABS_X, x), abs(A::ABS_Y, y)]);
        }
        self.device.emit(&events)?;
        self.previous.copy_from_slice(&contacts);
        Ok(())
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        if self.previous.iter().any(|contact| contact.id.is_some()) {
            self.contacts.fill(Contact::default());
            let _ = self.frame(0);
        }
    }
}
