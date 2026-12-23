//! The menu bar item: its menu, and its icon, the app icon's smiling
//! microphone as an 18 pt template image, which macOS colours for light and
//! dark menu bars.
use cordmic::shortcut::Chord;
use rune::{SvgRasterOptions, TrayIcon, TrayItem};

pub const ACTION: &str = "action";
pub const SETTINGS: &str = "settings";
pub const QUIT: &str = "quit";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// Smiling, listening.
    Unmuted,
    /// Smiling, with a slash.
    Muted,
    /// Eyes closed: not set up, or waiting for Discord.
    Asleep,
}

/// What the menu bar item shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub glyph: Glyph,
    /// The tooltip, and what VoiceOver reads for the icon.
    pub description: &'static str,
    /// The menu's first item.
    pub action: &'static str,
    pub enabled: bool,
    pub shortcut: Option<Chord>,
}

impl Look {
    pub fn menu(&self) -> Vec<TrayItem> {
        let action = TrayItem::Action {
            id: ACTION.into(),
            label: self.action.into(),
            enabled: self.enabled,
        };
        let hint = self.shortcut.map(Chord::spec);
        vec![
            with_hint(action, hint.as_deref()),
            TrayItem::Separator,
            with_hint(TrayItem::action(SETTINGS, "Settings…"), Some("Cmd+,")),
            with_hint(TrayItem::action(QUIT, "Quit Cordmic"), Some("Cmd+Q")),
        ]
    }
}

fn with_hint(item: TrayItem, spec: Option<&str>) -> TrayItem {
    match spec.and_then(|spec| spec.parse().ok()) {
        Some(shortcut) => item.key_equivalent(shortcut),
        None => item,
    }
}

/// The icon's side in points.
const SIZE: u32 = 18;

// The face is cut out of the head, and a gap around the slash keeps it readable
// over the microphone: a mask's black parts.
fn svg(glyph: Glyph) -> String {
    const SMILE: &str = r##"<circle cx="7.6" cy="5.65" r=".95"/><circle cx="10.4" cy="5.65" r=".95"/><path d="M8.107 7.525A.95.95 0 0 0 9.893 7.525" fill="none" stroke="#000" stroke-width=".75" stroke-linecap="round"/>"##;
    const CLOSED: &str = r##"<rect x="6.65" y="5.4" width="1.9" height="1" rx=".5"/><rect x="9.45" y="5.4" width="1.9" height="1" rx=".5"/>"##;
    const SLASH: &str = "M3.2 2.4 14.8 15.6";
    let face = if glyph == Glyph::Asleep {
        CLOSED
    } else {
        SMILE
    };
    let (gap, slash) = if glyph == Glyph::Muted {
        (
            format!(
                r##"<path d="{SLASH}" stroke="#000" stroke-width="3.2" stroke-linecap="round"/>"##
            ),
            format!(
                r##"<path d="{SLASH}" stroke="#000" stroke-width="1.4" stroke-linecap="round"/>"##
            ),
        )
    } else {
        (String::new(), String::new())
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18"><defs><mask id="cut" maskUnits="userSpaceOnUse" x="0" y="0" width="18" height="18"><rect width="18" height="18" fill="#fff"/>{face}{gap}</mask></defs><g mask="url(#cut)"><rect x="5.5" y="1" width="7" height="10" rx="3.5"/><path d="M4.1 5.6V7.4A4.9 4.9 0 0 0 13.9 7.4V5.6M9 12.3V15.2" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round"/><rect x="5.6" y="14.9" width="6.8" height="1.7" rx=".85"/></g>{slash}</svg>"##
    )
}

/// The icon at `scale` pixels a point: its side, and straight RGBA rows.
pub fn pixels(glyph: Glyph, scale: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let options = SvgRasterOptions::new(SIZE * scale);
    rune::svg_rgba_with_options(svg(glyph).as_bytes(), &options).map_err(|err| err.to_string())
}

pub fn icon(glyph: Glyph) -> Result<TrayIcon, String> {
    let (width, height, one) = pixels(glyph, 1)?;
    let (width2, height2, two) = pixels(glyph, 2)?;
    Ok(TrayIcon::rgba(width, height, one)
        .with_rgba(width2, height2, two)
        .point_size(SIZE as f32, SIZE as f32)
        .template(true))
}
