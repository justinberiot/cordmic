//! Settings' icons, drawn on a 16 pt grid in their element's colour.
use rune::Icon;

macro_rules! icons {
    ($($name:ident = $body:literal;)*) => {
        $(pub static $name: Icon = Icon {
            name: concat!("cordmic-", stringify!($name)),
            view: 16.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };)*
    };
}

icons! {
    SLIDERS = r#"<path d="M2 4.5H8.5M12.5 4.5H14M2 11.5H3.5M7.5 11.5H14"/><circle cx="10.5" cy="4.5" r="2"/><circle cx="5.5" cy="11.5" r="2"/>"#;
    CHAT = r#"<path d="M3.5 2.5H12.5A1.5 1.5 0 0 1 14 4V9.5A1.5 1.5 0 0 1 12.5 11H7.5L4.5 13.5V11H3.5A1.5 1.5 0 0 1 2 9.5V4A1.5 1.5 0 0 1 3.5 2.5Z"/>"#;
    KEYBOARD = r#"<rect x="1.5" y="4" width="13" height="8.5" rx="1.5"/><path d="M4 6.75H4.01M6.67 6.75H6.68M9.33 6.75H9.34M12 6.75H12.01M5 9.75H11"/>"#;
    MIC_OFF = r#"<path d="M6 6V4A2 2 0 0 1 10 4V7.5M9 9.2A2 2 0 0 1 6 7.5M4 7.5A4 4 0 0 0 10.5 10.6M12 7.5A4 4 0 0 1 11.7 9M8 11.5V14M6 14H10M2.5 2.5 13.5 13.5"/>"#;
    POWER = r#"<path d="M8 2V7.5M4.8 4A5.5 5.5 0 1 0 11.2 4"/>"#;
    DOCUMENT = r#"<path d="M4.5 2H9L12.5 5.5V12.5A1.5 1.5 0 0 1 11 14H5A1.5 1.5 0 0 1 3.5 12.5V3A1 1 0 0 1 4.5 2ZM9 2V5.5H12.5M6 8.5H10M6 11H10"/>"#;
    SIGNAL = r#"<path d="M5.5 10.5A3.5 3.5 0 0 1 5.5 5.5M10.5 5.5A3.5 3.5 0 0 1 10.5 10.5M3.4 12.6A6.5 6.5 0 0 1 3.4 3.4M12.6 3.4A6.5 6.5 0 0 1 12.6 12.6"/><circle cx="8" cy="8" r=".8"/>"#;
    HASH = r#"<path d="M6.5 2.5 5 13.5M11 2.5 9.5 13.5M3 6H13.5M2.5 10H13"/>"#;
    KEY = r#"<circle cx="5" cy="11" r="2.75"/><path d="M7 9 13 3M10.5 5.5 12.5 7.5"/>"#;
    ONE = r#"<circle cx="8" cy="8" r="6"/><path d="M7 6.3 8.3 5.4V10.6"/>"#;
    TWO = r#"<circle cx="8" cy="8" r="6"/><path d="M6.4 6.7A1.6 1.6 0 1 1 9.2 7.8L6.4 10.6H9.7"/>"#;
    THREE = r#"<circle cx="8" cy="8" r="6"/><path d="M6.5 5.4H9.5L7.8 7.4A1.6 1.6 0 1 1 6.3 9.8"/>"#;
}

/// The app icon, redrawn as vectors after `assets/AppIcon.png`.
pub static APP: Icon = Icon::svg(
    "cordmic-app",
    r##"<svg viewBox="0 0 64 64"><defs><linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#777cf9"/><stop offset="1" stop-color="#3a2ccb"/></linearGradient></defs><rect width="64" height="64" rx="15" fill="url(#tile)"/><rect x="22" y="9" width="20" height="32" rx="10" fill="#fff"/><path d="M17.8 29.2V31.6A14.2 14.2 0 0 0 46.2 31.6V29.2M32 45.8V52" fill="none" stroke="#fff" stroke-width="4.6" stroke-linecap="round"/><rect x="21.6" y="50.5" width="20.8" height="5.6" rx="2.8" fill="#fff"/><circle cx="27.3" cy="22.8" r="1.7" fill="#3b2c85"/><circle cx="36.7" cy="22.8" r="1.7" fill="#3b2c85"/><path d="M29.6 26.2A2.7 2.7 0 0 0 34.4 26.2" fill="none" stroke="#3b2c85" stroke-width="1.5" stroke-linecap="round"/></svg>"##,
);
