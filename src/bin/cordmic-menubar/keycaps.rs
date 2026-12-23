//! The shortcut recorder's face: the shortcut as keys in a recessed tray, or a
//! prompt while it listens. Drawn as the image of an ordinary button, which
//! keeps its keyboard focus, disabled look and VoiceOver support. Coordinates
//! are points, y down; system colours follow light and dark.
use block2::RcBlock;
use cordmic::shortcut::Face;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSFont, NSFontWeightMedium, NSImage,
};
use objc2_foundation::{
    NSAttributedString, NSAttributedStringKey, NSDictionary, NSPoint, NSRect, NSSize, NSString,
    ns_string,
};

/// The control; its face sits against the right edge.
pub const WIDTH: f64 = 172.0;
pub const HEIGHT: f64 = 32.0;
/// The focus ring around the tray while listening. It hangs outside the row's
/// right edge, so the keys line up with the other controls.
pub const RING: f64 = 2.0;
const KEY_H: f64 = 22.0;
/// What shows of a cap below its face, and how much of it a held key hides.
const SKIRT: f64 = 2.0;
const TRAVEL: f64 = 1.5;
const KEY_PX: f64 = 6.0;
const KEY_GAP: f64 = 3.0;
const TRAY_PAD: f64 = 3.0;
const TRAY_H: f64 = KEY_H + 2.0 * TRAY_PAD;
const KEY_RADIUS: f64 = 5.0;
const TRAY_RADIUS: f64 = KEY_RADIUS + TRAY_PAD;
const PROMPT_PX: f64 = 10.0;
const PROMPT_GAP: f64 = 8.0;
const DOT: f64 = 6.0;

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn rounded(rect: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
}

fn fill(rect: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    rounded(rect, radius).fill();
}

/// A line of `width` just inside `rect`.
fn outline(rect: NSRect, radius: f64, width: f64, color: &NSColor) {
    let inset = width / 2.0;
    let line = rounded(
        self::rect(
            rect.origin.x + inset,
            rect.origin.y + inset,
            rect.size.width - width,
            rect.size.height - width,
        ),
        radius - inset,
    );
    line.setLineWidth(width);
    color.setStroke();
    line.stroke();
}

fn words(text: &str, size: f64) -> Retained<NSAttributedString> {
    // The values of NSFontAttributeName and NSForegroundColorAttributeName;
    // literals avoid reading the extern statics, which Rust treats as unsafe.
    let keys: [&NSAttributedStringKey; 2] = [ns_string!("NSFont"), ns_string!("NSColor")];
    // SAFETY: a constant AppKit defines for as long as it is loaded.
    let medium = unsafe { NSFontWeightMedium };
    let font = NSFont::systemFontOfSize_weight(size, medium);
    let color = NSColor::labelColor();
    let values: [&AnyObject; 2] = [&font, &color];
    // SAFETY: each attribute has the type its key requires.
    unsafe {
        NSAttributedString::new_with_attributes(
            &NSString::from_str(text),
            &NSDictionary::from_slices(&keys, &values),
        )
    }
}

fn key_width(legend: &NSAttributedString) -> f64 {
    (legend.size().width.ceil() + 2.0 * KEY_PX).max(KEY_H)
}

fn draw_key(legend: &NSAttributedString, x: f64, y: f64, held: bool) {
    let width = key_width(legend);
    fill(
        rect(x, y, width, KEY_H),
        KEY_RADIUS,
        &NSColor::blackColor().colorWithAlphaComponent(0.35),
    );
    let sink = if held { TRAVEL } else { 0.0 };
    let face = rect(x, y + sink, width, KEY_H - SKIRT);
    // White in light mode, a raised grey in dark.
    fill(face, KEY_RADIUS, &NSColor::controlBackgroundColor());
    fill(face, KEY_RADIUS, &NSColor::controlColor());
    outline(face, KEY_RADIUS, 0.5, &NSColor::separatorColor());
    let size = legend.size();
    legend.drawAtPoint(NSPoint::new(
        x + (width - size.width) / 2.0,
        face.origin.y + (face.size.height - size.height) / 2.0,
    ));
}

fn draw(face: &Face) {
    let label = NSColor::labelColor();
    let accent = NSColor::controlAccentColor();
    let right = WIDTH - RING;
    let top = (HEIGHT - TRAY_H) / 2.0;
    let key_y = top + TRAY_PAD;
    let (tray, listening) = match face {
        Face::Keys { legends, held } => {
            let legends: Vec<_> = legends.iter().map(|legend| words(legend, 12.0)).collect();
            let keys: f64 = legends.iter().map(|legend| key_width(legend)).sum();
            let gaps = KEY_GAP * legends.len().saturating_sub(1) as f64;
            let width = keys + gaps + 2.0 * TRAY_PAD;
            let tray = rect(right - width, top, width, TRAY_H);
            fill(tray, TRAY_RADIUS, &label.colorWithAlphaComponent(0.08));
            let mut x = tray.origin.x + TRAY_PAD;
            for legend in &legends {
                draw_key(legend, x, key_y, *held);
                x += key_width(legend) + KEY_GAP;
            }
            (tray, *held)
        }
        Face::Listening => {
            let prompt = words("Press shortcut…", 12.0);
            let esc = words("esc", 11.0);
            let size = prompt.size();
            let width =
                PROMPT_PX + DOT + PROMPT_GAP + size.width + PROMPT_GAP + key_width(&esc) + TRAY_PAD;
            let tray = rect(right - width, top, width, TRAY_H);
            fill(tray, TRAY_RADIUS, &accent.colorWithAlphaComponent(0.12));
            let mut x = tray.origin.x + PROMPT_PX;
            let dot = rect(x, (HEIGHT - DOT) / 2.0, DOT, DOT);
            fill(dot, DOT / 2.0, &accent);
            x += DOT + PROMPT_GAP;
            prompt.drawAtPoint(NSPoint::new(x, (HEIGHT - size.height) / 2.0));
            x += size.width + PROMPT_GAP;
            draw_key(&esc, x, key_y, false);
            (tray, true)
        }
        Face::Empty => {
            let prompt = words("Record shortcut", 12.0);
            let size = prompt.size();
            let width = size.width + 2.0 * PROMPT_PX;
            let tray = rect(right - width, top, width, TRAY_H);
            fill(tray, TRAY_RADIUS, &label.colorWithAlphaComponent(0.08));
            prompt.drawAtPoint(NSPoint::new(
                tray.origin.x + PROMPT_PX,
                (HEIGHT - size.height) / 2.0,
            ));
            (tray, false)
        }
    };
    if listening {
        let ring = rect(
            tray.origin.x - RING,
            tray.origin.y - RING,
            tray.size.width + 2.0 * RING,
            tray.size.height + 2.0 * RING,
        );
        outline(ring, TRAY_RADIUS + RING, RING, &accent);
    }
}

pub fn image(face: Face) -> Retained<NSImage> {
    let handler = RcBlock::new(move |_rect: NSRect| -> Bool {
        draw(&face);
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(WIDTH, HEIGHT), true, &handler)
}
