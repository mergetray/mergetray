//! iOS Simulator previews: a stream's server that runs an app in a simulator
//! (it printed `MERGETRAY_PREVIEW_SIMULATOR=<udid>`), shown and driven in Design.
//!
//! - Frames: `xcrun simctl io <udid> screenshot`, polled while someone watches
//!   (`attach_simulator`), sent to the viewer's sink.
//! - Device chrome: the device type's `profile.plist` names its screen and its
//!   bezel, which comes from the person's own Xcode
//!   (`/Library/Developer/DeviceKit/Chrome`), rasterized with `sips`. Nothing
//!   of Apple's is shipped with MergeTray.
//! - Input: `AXe` (`brew install cameroncooke/axe/axe`), a tool the person
//!   installs, like `gh`. `simctl` has no way to tap. Each input is an
//!   `Action::SimulatorInput`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{ActionId, ServerId, StreamId};
use crate::sessions::ViewerGone;
use crate::tools::process::Invocation;

/// How a person installs `AXe`.
pub const AXE_INSTALL: &str = "brew install cameroncooke/axe/axe";
/// Where Xcode keeps device bezels.
const CHROME_DIR: &str = "/Library/Developer/DeviceKit/Chrome";
const PLUTIL: &str = "/usr/bin/plutil";
const SIPS: &str = "/usr/bin/sips";
/// About eight frames a second, at most.
const FRAME_INTERVAL: Duration = Duration::from_millis(125);
/// Screenshots taken at once for one viewer.
const FRAME_WORKERS: u32 = 4;
/// A viewer stops after this many screenshots in a row fail.
const MAX_FAILURES: u32 = 8;
/// More than any simulator's screenshot.
const MAX_SCREENSHOT: usize = 32 * 1024 * 1024;
/// Bezels are drawn at twice their size in points, for Retina displays.
const CHROME_SCALE: u32 = 2;
/// The longest a long press holds. Longer ones hold this long.
pub const MAX_LONG_PRESS_MS: u32 = 10_000;
/// How long one `AXe` call may take, besides any hold.
const AXE_TIMEOUT: Duration = Duration::from_secs(20);

/// Something a person or agent does on a simulator's screen. Positions are
/// in the device's points, from its top left, in its current orientation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SimulatorInput {
    Tap {
        x: u32,
        y: u32,
    },
    Swipe {
        from_x: u32,
        from_y: u32,
        to_x: u32,
        to_y: u32,
    },
    /// Touch and hold.
    LongPress {
        x: u32,
        y: u32,
        millis: u32,
    },
    /// Types text with the hardware keyboard.
    Type {
        text: String,
    },
    /// One key, as a USB HID keyboard usage (40 is Return, 42 Delete).
    Key {
        keycode: u16,
    },
    Button {
        button: SimulatorButton,
    },
}

/// A hardware button `AXe` can press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SimulatorButton {
    Home,
    Lock,
    SideButton,
    Siri,
    ApplePay,
}

impl SimulatorButton {
    const fn axe_name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Lock => "lock",
            Self::SideButton => "side-button",
            Self::Siri => "siri",
            Self::ApplePay => "apple-pay",
        }
    }
}

/// A simulator's screen, in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SimulatorScreen {
    pub width: u32,
    pub height: u32,
    /// Pixels per point.
    pub scale: u32,
}

/// The simulator a server runs in, as Design draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SimulatorDevice {
    pub udid: String,
    /// The device type, such as iPhone 17 Pro.
    pub name: String,
    pub screen: SimulatorScreen,
    /// The bezel from Xcode, or none to draw a plain frame.
    pub chrome: Option<DeviceChrome>,
    /// Whether `AXe` is installed, so the screen takes taps and typing.
    pub input_available: bool,
    /// The command that installs `AXe`.
    pub input_install: String,
}

/// A device's bezel from Xcode, in points. The screen sits at its center.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceChrome {
    /// The bezel, as a PNG data URL.
    pub composite: String,
    pub width: f64,
    pub height: f64,
    /// The screen's shape (opaque where it shows), as a PNG data URL.
    pub mask: Option<String>,
    pub buttons: Vec<ChromeButton>,
}

/// A hardware button drawn on a bezel's edge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChromeButton {
    pub name: String,
    pub title: String,
    /// The bezel edge it's on: `left`, `right`, `top`, or `bottom`.
    pub anchor: String,
    /// Where its offset is measured from along that edge: `leading`
    /// (the top or left end), `trailing`, or `center`.
    pub align: String,
    /// Its offset at rest, as `chrome.json` gives it. On the left and right
    /// edges, `x` runs across the edge (from the bezel's edge to the button's
    /// inner side on the left, its outer side on the right) and `y` along
    /// it; on the top and bottom, the other way round.
    pub normal: ChromeOffset,
    /// Its offset while the pointer is over it.
    pub rollover: ChromeOffset,
    pub image: String,
    pub image_down: Option<String>,
    pub width: f64,
    pub height: f64,
    /// Drawn over the bezel rather than under it.
    pub on_top: bool,
    /// What pressing it does, when `AXe` can press it.
    pub press: Option<SimulatorButton>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChromeOffset {
    pub x: f64,
    pub y: f64,
}

/// One screenshot of a simulator's screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SimulatorFrame {
    /// The JPEG, base64-encoded.
    pub jpeg: String,
    /// In pixels.
    pub width: u32,
    pub height: u32,
}

/// What a viewer receives: frames, then `Stopped` if the viewer stops on its
/// own (the simulator stopped answering), after which no more come; attach
/// again to watch. Detaching sends nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SimulatorFeed {
    Frame { frame: SimulatorFrame },
    Stopped { reason: String },
}

/// Receives a viewer's frames. Must not block. Returns `ViewerGone` once
/// nobody is watching, which stops the frames.
pub type FrameSink = Arc<dyn Fn(SimulatorFeed) -> Result<(), ViewerGone> + Send + Sync>;

type Viewers = Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>;

/// Who watches which simulator, and the devices looked up this run.
#[derive(Debug, Default)]
pub(crate) struct Simulators {
    next: AtomicU64,
    viewers: Viewers,
    /// By device id. A device keeps its type, so this never goes stale.
    devices: Mutex<HashMap<String, SimulatorDevice>>,
    /// By device id: held while `AXe` runs, so inputs reach a device one at a
    /// time, in the order they came, whether from a person or an agent.
    inputs: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Simulators {
    /// The lock that orders a device's inputs.
    fn input_lane(&self, udid: &str) -> Arc<Mutex<()>> {
        let mut lanes = self
            .inputs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(lanes.entry(udid.to_owned()).or_default())
    }

    /// Stops every viewer, as quitting does.
    pub(crate) fn stop_all(&self) {
        if let Ok(mut viewers) = self.viewers.lock() {
            for (_token, stop) in viewers.drain() {
                stop.store(true, Ordering::SeqCst);
            }
        }
    }
}

impl Core {
    /// Taps, swipes, types, or presses a button in the simulator a stream's
    /// server runs in, through `AXe`.
    pub(crate) fn simulator_input(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server_id: ServerId,
        input: &SimulatorInput,
    ) -> Result<ActionOutcome, CoreError> {
        let udid = self.preview_simulator(stream_id, server_id)?;
        let axe = self.deps.tools.axe().map_err(|_missing| {
            CoreError::invalid(format!(
                "Tapping and typing in the simulator need AXe. Install it with `{AXE_INSTALL}`."
            ))
        })?;
        // One `AXe` at a time per device, so a later input can't overtake an
        // earlier one that's still starting up.
        let lane = self.simulators.input_lane(&udid);
        let _turn = lane
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _output = Invocation::new(&axe, &self.deps.tools.path_env)
            .args(axe_args(input, &udid))
            .timeout(AXE_TIMEOUT.saturating_add(hold(input)))
            .run()?;
        self.commit(id, |_tx| {
            Ok(ActionOutcome::SimulatorInputSent { stream_id })
        })
    }

    /// The simulator a stream's server runs in: its device, screen, and bezel.
    pub fn simulator_device(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
    ) -> Result<SimulatorDevice, CoreError> {
        let udid = self.preview_simulator(stream_id, server_id)?;
        let cached = self
            .simulators
            .devices
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(&udid)
            .cloned();
        let mut device = if let Some(device) = cached {
            device
        } else {
            let device = self.look_up_device(&udid)?;
            let _previous = self
                .simulators
                .devices
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?
                .insert(udid, device.clone());
            device
        };
        device.input_available = self.deps.tools.axe().is_ok();
        Ok(device)
    }

    /// A screenshot of a stream's simulator, as a JPEG.
    pub fn simulator_screenshot(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
    ) -> Result<Vec<u8>, CoreError> {
        let udid = self.preview_simulator(stream_id, server_id)?;
        Ok(screenshot(
            &self.deps.tools.xcrun()?,
            &self.deps.tools.path_env,
            &udid,
        )?)
    }

    /// Sends a stream's simulator's screen to `sink`, up to eight times a
    /// second, until `detach_simulator` or the sink says nobody is watching.
    /// A frame is sent only when the screen changed.
    pub fn attach_simulator(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
        sink: FrameSink,
    ) -> Result<u64, CoreError> {
        let udid = self.preview_simulator(stream_id, server_id)?;
        let xcrun = self.deps.tools.xcrun()?;
        let path_env = self.deps.tools.path_env.clone();
        let token = self.simulators.next.fetch_add(1, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        let _previous = self
            .simulators
            .viewers
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .insert(token, Arc::clone(&stop));
        let viewer = Arc::new(Viewer {
            xcrun,
            path_env,
            udid,
            sink,
            stop,
            token,
            viewers: Arc::clone(&self.simulators.viewers),
            sent: Mutex::new((None, Vec::new())),
            failures: AtomicU32::new(0),
        });
        for worker in 0..FRAME_WORKERS {
            let viewer = Arc::clone(&viewer);
            let _thread = std::thread::Builder::new()
                .name("simulator-frames".to_owned())
                .spawn(move || {
                    // Staggered, so screenshots land evenly.
                    std::thread::sleep(FRAME_INTERVAL.saturating_mul(worker));
                    viewer.work();
                })
                .map_err(|error| {
                    CoreError::invalid(format!("Couldn't watch the simulator: {error}"))
                })?;
        }
        Ok(token)
    }

    pub fn detach_simulator(&self, token: u64) -> Result<(), CoreError> {
        if let Some(stop) = self
            .simulators
            .viewers
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .remove(&token)
        {
            stop.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn look_up_device(&self, udid: &str) -> Result<SimulatorDevice, CoreError> {
        let xcrun = self.deps.tools.xcrun()?;
        let path = &self.deps.tools.path_env;
        let simctl = |args: &[&str]| -> Result<Value, CoreError> {
            let output = Invocation::new(&xcrun, path)
                .arg("simctl")
                .args(args.iter().copied())
                .timeout(Duration::from_secs(20))
                .run()?;
            serde_json::from_str(&output.stdout).map_err(|error| {
                CoreError::invalid(format!("simctl printed something unexpected: {error}"))
            })
        };
        let devices = simctl(&["list", "devices", udid, "-j"])?;
        let device = devices
            .get("devices")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|runtimes| runtimes.values())
            .filter_map(Value::as_array)
            .flatten()
            .find(|device| {
                device
                    .get("udid")
                    .and_then(Value::as_str)
                    .is_some_and(|found| found.eq_ignore_ascii_case(udid))
            })
            .ok_or_else(|| {
                CoreError::invalid(format!(
                    "Simulator {udid} isn't there anymore. Stop the server and start it again."
                ))
            })?;
        let type_id = text(device, "deviceTypeIdentifier");
        let types = simctl(&["list", "devicetypes", "-j"])?;
        let device_type = types
            .get("devicetypes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|candidate| text(candidate, "identifier") == type_id);
        let name = device_type
            .map(|found| text(found, "name"))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| text(device, "name"));
        let bundle = device_type.map(|found| PathBuf::from(text(found, "bundlePath")));
        let profile = bundle
            .as_deref()
            .and_then(|bundle| read_plist(&bundle.join("Contents/Resources/profile.plist"), path));
        let screen = if let Some(screen) = profile.as_ref().and_then(profile_screen) {
            screen
        } else {
            // No profile to read: the screenshot's size, at the family's usual scale.
            let shot = screenshot(&xcrun, path, udid)?;
            let (width, height) = jpeg_size(&shot)
                .ok_or_else(|| CoreError::invalid("The simulator's screenshot isn't a JPEG."))?;
            let family = device_type.map(|found| text(found, "productFamily"));
            let scale = if family.as_deref() == Some("iPad") {
                2
            } else {
                3
            };
            SimulatorScreen {
                width: width / scale,
                height: height / scale,
                scale,
            }
        };
        let chrome = match (&profile, &bundle) {
            (Some(profile), Some(bundle)) => load_chrome(profile, bundle, path)
                .inspect_err(|error| tracing::info!(%error, %name, "no device chrome"))
                .ok(),
            _ => None,
        };
        Ok(SimulatorDevice {
            udid: udid.to_owned(),
            name,
            screen,
            chrome,
            input_available: false,
            input_install: AXE_INSTALL.to_owned(),
        })
    }
}

/// `AXe`'s arguments for `input` on `udid`.
fn axe_args(input: &SimulatorInput, udid: &str) -> Vec<String> {
    let mut args: Vec<String> = match input {
        SimulatorInput::Tap { x, y } => {
            vec![
                "tap".into(),
                "-x".into(),
                x.to_string(),
                "-y".into(),
                y.to_string(),
            ]
        }
        SimulatorInput::Swipe {
            from_x,
            from_y,
            to_x,
            to_y,
        } => vec![
            "swipe".into(),
            "--start-x".into(),
            from_x.to_string(),
            "--start-y".into(),
            from_y.to_string(),
            "--end-x".into(),
            to_x.to_string(),
            "--end-y".into(),
            to_y.to_string(),
        ],
        SimulatorInput::LongPress { x, y, millis } => vec![
            "touch".into(),
            "-x".into(),
            x.to_string(),
            "-y".into(),
            y.to_string(),
            "--down".into(),
            "--up".into(),
            "--delay".into(),
            seconds((*millis).min(MAX_LONG_PRESS_MS)),
        ],
        // `--` ends the options, so text like `-5` is typed, not parsed.
        SimulatorInput::Type { text } => {
            return vec![
                "type".into(),
                "--udid".into(),
                udid.to_owned(),
                "--".into(),
                text.clone(),
            ];
        }
        SimulatorInput::Key { keycode } => vec!["key".into(), keycode.to_string()],
        SimulatorInput::Button { button } => vec!["button".into(), button.axe_name().into()],
    };
    args.extend(["--udid".to_owned(), udid.to_owned()]);
    args
}

/// How long `input` holds the screen, as `AXe` will run it.
fn hold(input: &SimulatorInput) -> Duration {
    match input {
        SimulatorInput::LongPress { millis, .. } => {
            Duration::from_millis(u64::from((*millis).min(MAX_LONG_PRESS_MS)))
        }
        SimulatorInput::Tap { .. }
        | SimulatorInput::Swipe { .. }
        | SimulatorInput::Type { .. }
        | SimulatorInput::Key { .. }
        | SimulatorInput::Button { .. } => Duration::ZERO,
    }
}

/// Milliseconds as decimal seconds, without trailing zeros: 1500 is "1.5".
fn seconds(millis: u32) -> String {
    let whole = millis / 1000;
    let part = millis % 1000;
    if part == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{part:03}")
            .trim_end_matches('0')
            .to_owned()
    }
}

fn screenshot(
    xcrun: &Path,
    path_env: &str,
    udid: &str,
) -> Result<Vec<u8>, crate::tools::process::ToolError> {
    Invocation::new(xcrun, path_env)
        .args(["simctl", "io", udid, "screenshot", "--type=jpeg", "-"])
        .timeout(Duration::from_secs(10))
        .max_stdout(MAX_SCREENSHOT)
        .run_bytes()
}

/// One viewer's screenshots, taken by a few workers at once: `simctl` takes
/// about half a second for each, mostly starting up, so one at a time would
/// show two frames a second.
struct Viewer {
    xcrun: PathBuf,
    path_env: String,
    udid: String,
    sink: FrameSink,
    stop: Arc<AtomicBool>,
    /// Its token in `viewers`, which it leaves when it stops on its own.
    token: u64,
    viewers: Viewers,
    /// When the newest frame sent was taken, and what it showed.
    sent: Mutex<(Option<Instant>, Vec<u8>)>,
    /// Screenshots in a row that failed, across workers.
    failures: AtomicU32,
}

impl Viewer {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Takes screenshots every `FRAME_INTERVAL * FRAME_WORKERS`, sending each
    /// that's newer than the last one sent and shows something else.
    fn work(&self) {
        let interval = FRAME_INTERVAL.saturating_mul(FRAME_WORKERS);
        while !self.stopped() {
            let started = Instant::now();
            match screenshot(&self.xcrun, &self.path_env, &self.udid) {
                Ok(shot) => {
                    self.failures.store(0, Ordering::SeqCst);
                    if !self.send(started, shot) {
                        self.finish(None);
                        return;
                    }
                }
                Err(error) => {
                    let failures = self.failures.fetch_add(1, Ordering::SeqCst) + 1;
                    tracing::debug!(%error, udid = %self.udid, "simulator screenshot failed");
                    if failures >= MAX_FAILURES {
                        tracing::info!(%error, udid = %self.udid, "stopped watching the simulator");
                        self.finish(Some(format!(
                            "The simulator stopped sending its screen: {error}"
                        )));
                        return;
                    }
                }
            }
            std::thread::sleep(interval.saturating_sub(started.elapsed()));
        }
    }

    /// Stops on its own, once: leaves `viewers` and, while someone still
    /// watches, tells them why. Detaching stops a viewer without this.
    fn finish(&self, reason: Option<String>) {
        // Held so no worker sends a frame after `Stopped`.
        let _sent = self.sent.lock();
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut viewers) = self.viewers.lock() {
            let _gone = viewers.remove(&self.token);
        }
        if let Some(reason) = reason {
            let _ignored = (self.sink)(SimulatorFeed::Stopped { reason });
        }
    }

    /// Sends `shot` unless a newer one went first. False once nobody watches.
    fn send(&self, taken: Instant, shot: Vec<u8>) -> bool {
        let Ok(mut sent) = self.sent.lock() else {
            return false;
        };
        if sent.0.is_some_and(|last| last >= taken) || sent.1 == shot || self.stopped() {
            return true;
        }
        let (width, height) = jpeg_size(&shot).unwrap_or_default();
        let frame = SimulatorFrame {
            jpeg: base64::engine::general_purpose::STANDARD.encode(&shot),
            width,
            height,
        };
        if (self.sink)(SimulatorFeed::Frame { frame }).is_err() {
            return false;
        }
        *sent = (Some(taken), shot);
        true
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// A property list as JSON, through macOS's `plutil`.
fn read_plist(file: &Path, path_env: &str) -> Option<Value> {
    if !file.is_file() {
        return None;
    }
    let output = Invocation::new(Path::new(PLUTIL), path_env)
        .args(["-convert", "json", "-o", "-"])
        .arg(file.to_string_lossy())
        .run()
        .inspect_err(|error| tracing::info!(%error, "couldn't read a device profile"))
        .ok()?;
    serde_json::from_str(&output.stdout).ok()
}

fn profile_screen(profile: &Value) -> Option<SimulatorScreen> {
    let number = |key: &str| {
        profile
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
    };
    let scale = number("mainScreenScale")?;
    Some(SimulatorScreen {
        width: number("mainScreenWidth")? / scale,
        height: number("mainScreenHeight")? / scale,
        scale,
    })
}

/// The bezel the profile names, from the person's Xcode.
fn load_chrome(profile: &Value, bundle: &Path, path_env: &str) -> Result<DeviceChrome, CoreError> {
    let identifier = text(profile, "chromeIdentifier");
    let short = identifier
        .rsplit('.')
        .next()
        .filter(|short| !short.is_empty() && !short.contains('/'))
        .ok_or_else(|| CoreError::invalid("The device profile names no chrome."))?;
    let resources = Path::new(CHROME_DIR)
        .join(format!("{short}.devicechrome"))
        .join("Contents/Resources");
    let json = std::fs::read_to_string(resources.join("chrome.json"))?;
    let spec = parse_chrome(&json)?;
    let scratch = tempfile::tempdir()?;
    let raster = |name: &str, scale: u32| -> Result<(String, f64, f64), CoreError> {
        let pdf = resources.join(format!("{name}.pdf"));
        rasterize(&pdf, scratch.path(), scale, path_env)
    };
    let (composite, width, height) = raster(&spec.composite, CHROME_SCALE)?;
    let mask = Some(text(profile, "framebufferMask"))
        .filter(|mask| !mask.is_empty() && !mask.contains('/'))
        .and_then(|mask| {
            let pdf = bundle.join(format!("Contents/Resources/{mask}.pdf"));
            rasterize(&pdf, scratch.path(), 1, path_env).ok()
        })
        .map(|(url, ..)| url);
    let mut buttons = Vec::new();
    for button in spec.buttons {
        let Ok((image, width, height)) = raster(&button.image, CHROME_SCALE) else {
            continue;
        };
        let image_down = button
            .image_down
            .as_deref()
            .and_then(|down| raster(down, CHROME_SCALE).ok())
            .map(|(url, ..)| url);
        buttons.push(ChromeButton {
            press: button_press(&button.name),
            name: button.name,
            title: button.title,
            anchor: button.anchor,
            align: button.align,
            normal: button.normal,
            rollover: button.rollover,
            image,
            image_down,
            width,
            height,
            on_top: button.on_top,
        });
    }
    Ok(DeviceChrome {
        composite,
        width,
        height,
        mask,
        buttons,
    })
}

/// What a bezel button does, by its name in `chrome.json`.
fn button_press(name: &str) -> Option<SimulatorButton> {
    match name {
        "home" => Some(SimulatorButton::Home),
        "power" | "lock" | "sleep" => Some(SimulatorButton::Lock),
        "side" | "side-button" => Some(SimulatorButton::SideButton),
        _ => None,
    }
}

/// `chrome.json`, as far as Design uses it.
#[derive(Debug, PartialEq)]
struct ChromeSpec {
    composite: String,
    buttons: Vec<ButtonSpec>,
}

#[derive(Debug, PartialEq)]
struct ButtonSpec {
    name: String,
    title: String,
    anchor: String,
    align: String,
    normal: ChromeOffset,
    rollover: ChromeOffset,
    image: String,
    image_down: Option<String>,
    on_top: bool,
}

fn parse_chrome(json: &str) -> Result<ChromeSpec, CoreError> {
    let chrome: Value = serde_json::from_str(json)
        .map_err(|error| CoreError::invalid(format!("Unreadable chrome.json: {error}")))?;
    let composite = chrome
        .pointer("/images/composite")
        .and_then(Value::as_str)
        .filter(|name| safe_name(name))
        .ok_or_else(|| CoreError::invalid("chrome.json has no composite image."))?
        .to_owned();
    let offset = |input: &Value, which: &str| ChromeOffset {
        x: input
            .pointer(&format!("/offsets/{which}/x"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
        y: input
            .pointer(&format!("/offsets/{which}/y"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
    };
    let buttons = chrome
        .get("inputs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|input| input.get("type").and_then(Value::as_str) == Some("button"))
        .filter_map(|input| {
            let image = text(input, "image");
            if !safe_name(&image) {
                return None;
            }
            let normal = offset(input, "normal");
            let rollover = if input.pointer("/offsets/rollover").is_some() {
                offset(input, "rollover")
            } else {
                normal
            };
            Some(ButtonSpec {
                name: text(input, "name"),
                title: text(input, "accessibilityTitle"),
                anchor: text(input, "anchor"),
                align: text(input, "align"),
                normal,
                rollover,
                image,
                image_down: Some(text(input, "imageDown")).filter(|name| safe_name(name)),
                on_top: input.get("onTop").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    Ok(ChromeSpec { composite, buttons })
}

/// A file name inside the chrome bundle, never a path out of it.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}

/// A PDF as a PNG data URL at `scale` times its size, with that size in points.
fn rasterize(
    pdf: &Path,
    scratch: &Path,
    scale: u32,
    path_env: &str,
) -> Result<(String, f64, f64), CoreError> {
    if !pdf.is_file() {
        return Err(CoreError::invalid(format!("{} is missing.", pdf.display())));
    }
    let out = scratch.join("image.png");
    let convert = |extra: &[String]| -> Result<Vec<u8>, CoreError> {
        let _output = Invocation::new(Path::new(SIPS), path_env)
            .args(["-s", "format", "png"])
            .args(extra.iter().cloned())
            .arg(pdf.to_string_lossy())
            .arg("--out")
            .arg(out.to_string_lossy())
            .run()?;
        Ok(std::fs::read(&out)?)
    };
    let natural = convert(&[])?;
    let (width, height) = png_size(&natural)
        .ok_or_else(|| CoreError::invalid("sips made something that isn't a PNG."))?;
    let png = if scale > 1 {
        let longest = width.max(height).saturating_mul(scale);
        convert(&["-Z".to_owned(), longest.to_string()])?
    } else {
        natural
    };
    let url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    );
    Ok((url, f64::from(width), f64::from(height)))
}

fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let number = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?))
    };
    Some((number(16)?, number(20)?))
}

/// A JPEG's size in pixels, from its start-of-frame segment.
fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    if jpeg.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(at + 1)?;
        let length = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        let start_of_frame =
            (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if start_of_frame {
            let height = u16::from_be_bytes([*jpeg.get(at + 5)?, *jpeg.get(at + 6)?]);
            let width = u16::from_be_bytes([*jpeg.get(at + 7)?, *jpeg.get(at + 8)?]);
            return Some((u32::from(width), u32::from(height)));
        }
        at = at.checked_add(2)?.checked_add(length)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_becomes_axe_arguments() {
        let udid = "E1039FEF-E91E-4C49-B9CE-F97853ADC18D";
        assert_eq!(
            axe_args(&SimulatorInput::Tap { x: 3, y: 4 }, udid).join(" "),
            format!("tap -x 3 -y 4 --udid {udid}")
        );
        assert_eq!(
            axe_args(
                &SimulatorInput::Button {
                    button: SimulatorButton::SideButton
                },
                udid
            )
            .join(" "),
            format!("button side-button --udid {udid}")
        );
        // Text that looks like an option is still text.
        assert_eq!(
            axe_args(
                &SimulatorInput::Type {
                    text: "-5 --udid x".to_owned()
                },
                udid
            ),
            ["type", "--udid", udid, "--", "-5 --udid x"]
        );
        // Long presses hold at most ten seconds, and the call waits for them.
        let long = SimulatorInput::LongPress {
            x: 1,
            y: 2,
            millis: u32::MAX,
        };
        assert_eq!(
            axe_args(&long, udid).join(" "),
            format!("touch -x 1 -y 2 --down --up --delay 10 --udid {udid}")
        );
        assert_eq!(hold(&long), Duration::from_secs(10));
        assert_eq!(hold(&SimulatorInput::Tap { x: 1, y: 1 }), Duration::ZERO);
        assert_eq!(seconds(1500), "1.5");
        assert_eq!(seconds(2000), "2");
        assert_eq!(seconds(250), "0.25");
    }

    #[test]
    fn chrome_json_gives_the_composite_and_buttons() {
        let spec = parse_chrome(
            r#"{
              "images": {"composite": "PhoneComposite"},
              "inputs": [
                {"name": "power", "accessibilityTitle": "Sleep/Wake", "type": "button",
                 "image": "X_Power BTN", "imageDown": "X_Power BTN Dn", "onTop": false,
                 "anchor": "right", "align": "leading",
                 "offsets": {"normal": {"x": -8, "y": 262}, "rollover": {"x": -3, "y": 262}}},
                {"name": "sneaky", "type": "button", "image": "../../etc/passwd",
                 "anchor": "left", "align": "leading", "offsets": {"normal": {"x": 0, "y": 0}}},
                {"name": "crown", "type": "wheel", "image": "Crown"}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(spec.composite, "PhoneComposite");
        assert_eq!(spec.buttons.len(), 1);
        let power = &spec.buttons[0];
        assert_eq!(power.title, "Sleep/Wake");
        assert_eq!(power.anchor, "right");
        assert_eq!(power.normal, ChromeOffset { x: -8.0, y: 262.0 });
        assert_eq!(power.rollover, ChromeOffset { x: -3.0, y: 262.0 });
        assert_eq!(power.image_down.as_deref(), Some("X_Power BTN Dn"));
        assert_eq!(button_press(&power.name), Some(SimulatorButton::Lock));
        assert_eq!(button_press("volume-up"), None);
        assert!(parse_chrome(r#"{"images": {"composite": "../x"}}"#).is_err());
    }

    #[test]
    fn sizes_come_from_image_headers() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00];
        jpeg.extend([0xFF, 0xC0, 0x00, 0x11, 0x08, 0x0A, 0x3E, 0x04, 0xB6]);
        assert_eq!(jpeg_size(&jpeg), Some((1206, 2622)));
        assert_eq!(jpeg_size(b"not a jpeg"), None);
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(436_u32.to_be_bytes());
        png.extend(908_u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((436, 908)));
    }

    #[test]
    fn a_profile_gives_the_screen_in_points() {
        let profile = serde_json::json!({
            "mainScreenWidth": 1206, "mainScreenHeight": 2622, "mainScreenScale": 3
        });
        assert_eq!(
            profile_screen(&profile),
            Some(SimulatorScreen {
                width: 402,
                height: 874,
                scale: 3
            })
        );
        assert_eq!(profile_screen(&serde_json::json!({})), None);
    }
}
