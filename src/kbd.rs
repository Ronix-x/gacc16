use std::fs;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

pub const VID: u16 = 0x0414;
pub const PIDS: [u16; 2] = [0x8104, 0x8105];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protocol {
    Vendor,
    LampArray,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub path: PathBuf,
    pub protocol: Protocol,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    Static,
    Breathing,
    Wave,
    Off,
}

impl Effect {
    pub fn parse(s: &str) -> Self {
        match s {
            "Breathing" => Self::Breathing,
            "Wave" => Self::Wave,
            "Off" => Self::Off,
            _ => Self::Static,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Breathing => "Breathing",
            Self::Wave => "Wave",
            Self::Off => "Off",
        }
    }

    fn effect_id(self) -> u8 {
        match self {
            Self::Static | Self::Off => 0x01,
            Self::Breathing => 0x02,
            Self::Wave => 0x03,
        }
    }
}

pub fn find_devices() -> Vec<Device> {
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return Vec::new();
    };
    let mut vendor: Option<Device> = None;
    let mut lamparray: Option<Device> = None;

    for entry in entries.flatten() {
        let hidraw_dir = entry.path();
        let hid_dev = hidraw_dir.join("device");

        let uevent = fs::read_to_string(hid_dev.join("uevent")).unwrap_or_default();
        let (mut vid, mut pid) = (None, None);
        for line in uevent.lines() {
            if let Some(v) = line.strip_prefix("HID_ID=") {
                let parts: Vec<&str> = v.split(':').collect();
                if parts.len() >= 3 {
                    vid = u16::from_str_radix(parts[1].trim(), 16).ok();
                    pid = u16::from_str_radix(parts[2].trim(), 16).ok();
                }
            }
        }
        if vid != Some(VID) || !PIDS.contains(&pid.unwrap_or(0)) {
            continue;
        }

        let descriptor = fs::read(hid_dev.join("report_descriptor")).unwrap_or_default();
        let Some(name) = hidraw_dir.file_name() else {
            continue;
        };
        let node = PathBuf::from("/dev").join(name);

        if vendor.is_none() && descriptor.windows(3).any(|w| w == [0x06, 0x01, 0xFF]) {
            vendor = Some(Device {
                path: node.clone(),
                protocol: Protocol::Vendor,
            });
        }
        if lamparray.is_none() && descriptor.windows(2).any(|w| w == [0x05, 0x59]) {
            lamparray = Some(Device {
                path: node,
                protocol: Protocol::LampArray,
            });
        }
    }

    let mut out = Vec::new();
    if let Some(d) = vendor {
        out.push(d);
    }
    if let Some(d) = lamparray {
        out.push(d);
    }
    out
}

pub fn apply_any(
    devices: &[Device],
    effect: Effect,
    rgb: [u8; 3],
    brightness_percent: u8,
    speed: u8,
) -> Result<Protocol, String> {
    if devices.is_empty() {
        return Err("Keyboard HID interface not found".to_string());
    }
    let mut last_err = String::new();
    for dev in devices {
        match apply(dev, effect, rgb, brightness_percent, speed) {
            Ok(()) => return Ok(dev.protocol),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub fn is_writable(dev: &Device) -> bool {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&dev.path)
        .map(drop)
        .is_ok()
}

pub fn checksum8(body: &[u8; 8]) -> u8 {
    let sum = body.iter().fold(0u8, |acc, b| acc.wrapping_add(*b));
    255u8.wrapping_sub(sum)
}

pub fn map_brightness(percent: u8) -> u8 {
    if percent <= 4 {
        percent.saturating_mul(25)
    } else {
        percent.min(100)
    }
}

pub fn palette_index(r: u8, g: u8, b: u8) -> u8 {
    const PALETTE: [(u8, u8, u8, u8); 8] = [
        (0, 0, 0, 0),
        (255, 0, 0, 1),
        (0, 255, 0, 2),
        (255, 255, 0, 3),
        (0, 0, 255, 4),
        (255, 128, 0, 5),
        (160, 0, 255, 6),
        (255, 255, 255, 7),
    ];
    PALETTE
        .iter()
        .min_by_key(|(pr, pg, pb, _)| {
            let dr = i32::from(r) - i32::from(*pr);
            let dg = i32::from(g) - i32::from(*pg);
            let db = i32::from(b) - i32::from(*pb);
            dr * dr + dg * dg + db * db
        })
        .map(|(_, _, _, idx)| *idx)
        .unwrap_or(7)
}

pub fn vendor_report(
    effect: Effect,
    r: u8,
    g: u8,
    b: u8,
    brightness_percent: u8,
    speed: u8,
) -> [u8; 9] {
    let brightness = if effect == Effect::Off {
        0
    } else {
        map_brightness(brightness_percent)
    };
    let color = if effect == Effect::Wave {
        8
    } else if effect == Effect::Off {
        0
    } else {
        palette_index(r, g, b)
    };
    let body: [u8; 8] = [
        0x00,
        0x08,
        0x00,
        effect.effect_id(),
        speed.clamp(1, 10),
        brightness,
        color,
        0x01,
    ];
    let mut report = [0u8; 9];
    report[..8].copy_from_slice(&body);
    report[8] = checksum8(&body);
    report
}

fn hid_ioc(dir_read_write: u32, nr: u32, len: usize) -> libc::c_ulong {
    let _ = dir_read_write;
    (0xC000_0000u64 | ((len as u64) << 16) | ((b'H' as u64) << 8) | nr as u64) as libc::c_ulong
}

fn sfeature(fd: i32, data: &[u8]) -> Result<(), String> {
    let req = hid_ioc(3, 0x06, data.len());
    let rc = unsafe { libc::ioctl(fd, req, data.as_ptr()) };
    if rc < 0 {
        Err(format!(
            "HIDIOCSFEATURE failed: {}",
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

fn gfeature(fd: i32, buf: &mut [u8]) -> Result<(), String> {
    let req = hid_ioc(3, 0x07, buf.len());
    let rc = unsafe { libc::ioctl(fd, req, buf.as_mut_ptr()) };
    if rc < 0 {
        Err(format!(
            "HIDIOCGFEATURE failed: {}",
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

fn open_rw(path: &Path) -> Result<std::fs::File, String> {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| {
            format!(
                "cannot open {} for writing: {e}. Install the udev rule and re-plug or re-login.",
                path.display()
            )
        })
}

fn send_vendor(
    path: &Path,
    effect: Effect,
    rgb: [u8; 3],
    brightness: u8,
    speed: u8,
) -> Result<(), String> {
    let file = open_rw(path)?;
    let report = vendor_report(effect, rgb[0], rgb[1], rgb[2], brightness, speed);
    sfeature(file.as_raw_fd(), &report)
}

fn send_lamparray(path: &Path, r: u8, g: u8, b: u8, brightness_percent: u8) -> Result<(), String> {
    let file = open_rw(path)?;
    let fd = file.as_raw_fd();

    let mut attrs = [0u8; 23];
    attrs[0] = 0x01;
    gfeature(fd, &mut attrs)?;
    let count = u16::from_le_bytes([attrs[1], attrs[2]]).max(1);
    let end = count - 1;

    sfeature(fd, &[0x06, 0x00])?;

    let scale = brightness_percent.clamp(0, 100) as f32 / 100.0;
    let sr = (f32::from(r) * scale).round().clamp(0.0, 255.0) as u8;
    let sg = (f32::from(g) * scale).round().clamp(0.0, 255.0) as u8;
    let sb = (f32::from(b) * scale).round().clamp(0.0, 255.0) as u8;

    let report = [
        0x05,
        0x01,
        0x00,
        0x00,
        (end & 0xFF) as u8,
        (end >> 8) as u8,
        sr,
        sg,
        sb,
        0xFF,
    ];
    sfeature(fd, &report)
}

pub fn apply(
    dev: &Device,
    effect: Effect,
    rgb: [u8; 3],
    brightness_percent: u8,
    speed: u8,
) -> Result<(), String> {
    match dev.protocol {
        Protocol::Vendor => send_vendor(&dev.path, effect, rgb, brightness_percent, speed),
        Protocol::LampArray => {
            if effect == Effect::Off {
                send_lamparray(&dev.path, 0, 0, 0, 0)
            } else {
                send_lamparray(&dev.path, rgb[0], rgb[1], rgb[2], brightness_percent)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_report_matches_reference_bytes() {
        let r = vendor_report(Effect::Static, 255, 0, 0, 100, 10);
        assert_eq!(&r[..8], &[0x00, 0x08, 0x00, 0x01, 0x0A, 0x64, 0x01, 0x01]);
        let sum: u8 = r[..8].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(r[8], 255u8.wrapping_sub(sum));
    }

    #[test]
    fn off_sets_zero_brightness() {
        let r = vendor_report(Effect::Off, 10, 20, 30, 90, 5);
        assert_eq!(r[5], 0);
        assert_eq!(r[3], 0x01);
        assert_eq!(r[8], checksum8(&r[..8].try_into().unwrap()));
    }

    #[test]
    fn wave_uses_palette_8() {
        let r = vendor_report(Effect::Wave, 10, 20, 30, 80, 5);
        assert_eq!(r[3], 0x03);
        assert_eq!(r[6], 8);
    }

    #[test]
    fn brightness_mapping() {
        assert_eq!(map_brightness(0), 0);
        assert_eq!(map_brightness(4), 100);
        assert_eq!(map_brightness(2), 50);
        assert_eq!(map_brightness(80), 80);
        assert_eq!(map_brightness(200), 100);
    }

    #[test]
    fn palette_picks_nearest() {
        assert_eq!(palette_index(0, 180, 255), 4);
        assert_eq!(palette_index(250, 250, 250), 7);
        assert_eq!(palette_index(255, 40, 40), 1);
    }

    #[test]
    fn effect_parsing() {
        assert_eq!(Effect::parse("Wave"), Effect::Wave);
        assert_eq!(Effect::parse("Off"), Effect::Off);
        assert_eq!(Effect::parse("anything"), Effect::Static);
    }
}
