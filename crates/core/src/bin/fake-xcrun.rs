//! A stand-in for `xcrun simctl`, with one booted iPhone 17 Pro for any device
//! id. It answers `simctl list devices <udid> -j`, `simctl list devicetypes -j`
//! (with a bundle that doesn't exist, so there's no profile or chrome), and
//! `simctl io <udid> screenshot --type=jpeg -` (a 1206 × 2622 JPEG header, different each time).
//! A device id starting with `GONE` isn't there, and one starting with
//! `DEAD` is there but every screenshot of it fails.

use std::io::Write;

use serde_json::json;

const DEVICE_TYPE: &str = "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro";

/// The start of a baseline JPEG: what's needed to read its size.
fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]);
    bytes.extend([0xFF, 0xD9]);
    bytes
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut out = std::io::stdout().lock();
    match words.as_slice() {
        ["simctl", "list", "devices", udid, "-j"] => {
            let devices = if udid.starts_with("GONE") {
                json!([])
            } else {
                json!([{
                    "udid": udid,
                    "name": "iPhone 17 Pro",
                    "state": "Booted",
                    "isAvailable": true,
                    "deviceTypeIdentifier": DEVICE_TYPE,
                }])
            };
            writeln!(
                out,
                "{}",
                json!({"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-26-0": devices}})
            )?;
        }
        ["simctl", "list", "devicetypes", "-j"] => {
            writeln!(
                out,
                "{}",
                json!({"devicetypes": [{
                    "identifier": DEVICE_TYPE,
                    "name": "iPhone 17 Pro",
                    "productFamily": "iPhone",
                    "bundlePath": "/nonexistent/fake-xcrun/iPhone 17 Pro.simdevicetype",
                }]})
            )?;
        }
        ["simctl", "io", udid, "screenshot", "--type=jpeg", "-"]
            if !udid.starts_with("GONE") && !udid.starts_with("DEAD") =>
        {
            // Each screenshot differs, as a live screen's do.
            let mut shot = jpeg(1206, 2622);
            shot.extend(uuid::Uuid::new_v4().as_bytes());
            out.write_all(&shot)?;
        }
        _ => {
            writeln!(
                std::io::stderr(),
                "fake-xcrun: unsupported: {}",
                args.join(" ")
            )?;
            std::process::exit(64);
        }
    }
    Ok(())
}
