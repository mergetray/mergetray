//! Colours in the formats CSS writes them, read into sRGB and OKLCH, where
//! perceptual distance (ΔE OK) says which ones are near-duplicates.

use serde::Serialize;

/// A colour in sRGB, each channel 0–1 but unclamped, so a colour out of the
/// sRGB gamut (from `oklch()`) keeps its lightness until it's written as hex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Colour {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

/// A colour in OKLCH: lightness 0–1, chroma, hue in degrees, and alpha.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
    pub alpha: f64,
}

impl Oklch {
    /// The colour for the other mode: lightness mirrored, chroma and hue kept.
    #[must_use]
    pub fn mirrored(self) -> Self {
        Self {
            l: (1.0 - self.l).clamp(0.0, 1.0),
            ..self
        }
    }

    /// As CSS, `oklch(L C H)`, with alpha when it isn't opaque.
    pub fn css(self) -> String {
        let main = format!(
            "oklch({} {} {})",
            number(self.l),
            number(self.c),
            number(self.h)
        );
        if self.alpha < 1.0 {
            format!("{} / {})", main.trim_end_matches(')'), number(self.alpha))
        } else {
            main
        }
    }

    fn lab(self) -> (f64, f64, f64) {
        let radians = self.h.to_radians();
        (self.l, self.c * radians.cos(), self.c * radians.sin())
    }
}

/// The perceptual distance between two colours (ΔE OK, Euclidean in `OKLab`).
pub(crate) fn delta_e(one: &Oklch, other: &Oklch) -> f64 {
    let (l1, a1, b1) = one.lab();
    let (l2, a2, b2) = other.lab();
    ((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt()
}

/// A number as CSS writes it: up to three decimals, no trailing zeros.
pub(crate) fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn to_linear(channel: f64) -> f64 {
    if channel <= 0.040_45 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(channel: f64) -> f64 {
    if channel <= 0.003_130_8 {
        channel * 12.92
    } else {
        1.055 * channel.signum() * channel.abs().powf(1.0 / 2.4) - 0.055
    }
}

/// A channel 0–1 as two hex digits.
fn hex_byte(channel: f64) -> String {
    let scaled = (channel.clamp(0.0, 1.0) * 255.0).round();
    let byte = format!("{scaled:.0}").parse::<u8>().unwrap_or_default();
    format!("{byte:02x}")
}

impl Colour {
    /// As `#rrggbb`, or `#rrggbbaa` when it isn't opaque, clamped to sRGB.
    pub(crate) fn hex(&self) -> String {
        let mut hex = format!(
            "#{}{}{}",
            hex_byte(self.red),
            hex_byte(self.green),
            hex_byte(self.blue)
        );
        if self.alpha < 1.0 {
            hex.push_str(&hex_byte(self.alpha));
        }
        hex
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "the colour formulas' own names"
    )]
    pub(crate) fn oklch(&self) -> Oklch {
        let (r, g, b) = (
            to_linear(self.red),
            to_linear(self.green),
            to_linear(self.blue),
        );
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let lightness = 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s;
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let bb = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        let chroma = (a * a + bb * bb).sqrt();
        let hue = if chroma < 1e-4 {
            0.0
        } else {
            bb.atan2(a).to_degrees().rem_euclid(360.0)
        };
        Oklch {
            l: lightness,
            c: if chroma < 1e-4 { 0.0 } else { chroma },
            h: hue,
            alpha: self.alpha,
        }
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "the colour formulas' own names"
    )]
    fn from_oklch(lightness: f64, chroma: f64, hue: f64, alpha: f64) -> Self {
        let radians = hue.to_radians();
        let (a, b) = (chroma * radians.cos(), chroma * radians.sin());
        let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        Self {
            red: from_linear(4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s),
            green: from_linear(-1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s),
            blue: from_linear(-0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s),
            alpha,
        }
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "the colour formulas' own names"
    )]
    fn from_hsl(hue: f64, saturation: f64, lightness: f64, alpha: f64) -> Self {
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let part = (hue.rem_euclid(360.0)) / 60.0;
        let x = chroma * (1.0 - (part.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = if part < 1.0 {
            (chroma, x, 0.0)
        } else if part < 2.0 {
            (x, chroma, 0.0)
        } else if part < 3.0 {
            (0.0, chroma, x)
        } else if part < 4.0 {
            (0.0, x, chroma)
        } else if part < 5.0 {
            (x, 0.0, chroma)
        } else {
            (chroma, 0.0, x)
        };
        let m = lightness - chroma / 2.0;
        Self {
            red: r + m,
            green: g + m,
            blue: b + m,
            alpha,
        }
    }
}

/// Colours CSS names that apps write by name.
const NAMED: &[(&str, &str)] = &[
    ("white", "#ffffff"),
    ("black", "#000000"),
    ("red", "#ff0000"),
    ("green", "#008000"),
    ("blue", "#0000ff"),
    ("gray", "#808080"),
    ("grey", "#808080"),
    ("silver", "#c0c0c0"),
    ("orange", "#ffa500"),
    ("yellow", "#ffff00"),
    ("purple", "#800080"),
    ("pink", "#ffc0cb"),
    ("navy", "#000080"),
    ("teal", "#008080"),
    ("maroon", "#800000"),
    ("olive", "#808000"),
    ("aqua", "#00ffff"),
    ("lime", "#00ff00"),
    ("fuchsia", "#ff00ff"),
    ("whitesmoke", "#f5f5f5"),
    ("gainsboro", "#dcdcdc"),
    ("lightgray", "#d3d3d3"),
    ("lightgrey", "#d3d3d3"),
    ("darkgray", "#a9a9a9"),
    ("darkgrey", "#a9a9a9"),
    ("dimgray", "#696969"),
    ("tomato", "#ff6347"),
    ("crimson", "#dc143c"),
];

/// A colour written any way CSS writes one, or `None` for anything else
/// (a variable, a keyword like `transparent`, a length).
pub(crate) fn parse_colour(text: &str) -> Option<Colour> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = text.to_ascii_lowercase();
    if let Some((_, hex)) = NAMED.iter().find(|(name, _)| *name == lower) {
        return parse_hex(hex.trim_start_matches('#'));
    }
    let open = lower.find('(')?;
    let function = lower.get(..open)?.trim();
    let inner = lower.get(open.checked_add(1)?..)?.strip_suffix(')')?;
    if inner.contains("var(") || inner.contains('(') {
        return None;
    }
    let (channels, alpha) = channels(inner)?;
    match (function, channels.as_slice()) {
        ("rgb" | "rgba", [r, g, b]) => Some(Colour {
            red: channel(r, 255.0)?,
            green: channel(g, 255.0)?,
            blue: channel(b, 255.0)?,
            alpha,
        }),
        ("hsl" | "hsla", [h, s, l]) => {
            Some(Colour::from_hsl(hue(h)?, percent(s)?, percent(l)?, alpha))
        }
        ("oklch", [l, c, h]) => Some(Colour::from_oklch(
            channel(l, 1.0)?,
            c.parse::<f64>().ok()?,
            hue(h)?,
            alpha,
        )),
        _ => None,
    }
}

/// shadcn's older variables hold an HSL colour's channels on their own:
/// `210 40% 98%`.
pub(crate) fn parse_hsl_channels(text: &str) -> Option<Colour> {
    let (channels, alpha) = channels(text)?;
    let [h, s, l] = channels.as_slice() else {
        return None;
    };
    if !s.ends_with('%') || !l.ends_with('%') {
        return None;
    }
    Some(Colour::from_hsl(hue(h)?, percent(s)?, percent(l)?, alpha))
}

fn parse_hex(hex: &str) -> Option<Colour> {
    if !hex.chars().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let expanded: String = match hex.len() {
        3 | 4 => hex.chars().flat_map(|digit| [digit, digit]).collect(),
        6 | 8 => hex.to_owned(),
        _ => return None,
    };
    let byte = |at: usize| -> Option<f64> {
        let pair = expanded.get(at..at.checked_add(2)?)?;
        u8::from_str_radix(pair, 16)
            .ok()
            .map(|value| f64::from(value) / 255.0)
    };
    Some(Colour {
        red: byte(0)?,
        green: byte(2)?,
        blue: byte(4)?,
        alpha: if expanded.len() == 8 { byte(6)? } else { 1.0 },
    })
}

/// A function's channels, comma- or space-separated, and its alpha after `/`
/// or as a fourth channel.
fn channels(inner: &str) -> Option<(Vec<String>, f64)> {
    let (main, slash) = match inner.split_once('/') {
        Some((main, alpha)) => (main, Some(alpha.trim().to_owned())),
        None => (inner, None),
    };
    let mut parts: Vec<String> = main
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    let alpha_text = match slash {
        Some(alpha) => Some(alpha),
        None if parts.len() == 4 => parts.pop(),
        None => None,
    };
    let alpha = match alpha_text {
        Some(text) => channel(&text, 1.0)?,
        None => 1.0,
    };
    (parts.len() == 3).then_some((parts, alpha.clamp(0.0, 1.0)))
}

/// A channel as a number out of `scale`, or a percentage.
fn channel(text: &str, scale: f64) -> Option<f64> {
    if let Some(percent) = text.strip_suffix('%') {
        return percent.parse::<f64>().ok().map(|value| value / 100.0);
    }
    if text == "none" {
        return Some(0.0);
    }
    text.parse::<f64>().ok().map(|value| value / scale)
}

fn percent(text: &str) -> Option<f64> {
    text.strip_suffix('%')
        .unwrap_or(text)
        .parse::<f64>()
        .ok()
        .map(|value| value / 100.0)
}

fn hue(text: &str) -> Option<f64> {
    if text == "none" {
        return Some(0.0);
    }
    text.strip_suffix("deg").unwrap_or(text).parse::<f64>().ok()
}

/// The colours written in a CSS value (`1px solid #ddd`, `#fff url(x.png)`),
/// each as it's written.
pub(crate) fn colours_in(value: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        let Some(start) = rest.find(|c: char| c == '#' || c.is_ascii_alphabetic()) else {
            break;
        };
        let Some(tail) = rest.get(start..) else {
            break;
        };
        let word_end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#' || c == '-'))
            .unwrap_or(tail.len());
        let word = tail.get(..word_end).unwrap_or_default();
        let after = tail.get(word_end..).unwrap_or_default();
        if after.starts_with('(') {
            // A function: its whole call, to its closing parenthesis.
            let close = matching_paren(after).map_or(after.len(), |at| at.saturating_add(1));
            let call = format!("{word}{}", after.get(..close).unwrap_or_default());
            if parse_colour(&call).is_some() {
                found.push(call);
            }
            rest = after.get(close..).unwrap_or_default();
            continue;
        }
        if parse_colour(word).is_some() {
            found.push(word.to_owned());
        }
        rest = after;
    }
    found
}

/// Where the parenthesis opening `text` closes.
pub(crate) fn matching_paren(text: &str) -> Option<usize> {
    let mut depth = 0_u32;
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}
