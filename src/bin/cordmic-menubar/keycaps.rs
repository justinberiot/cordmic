//! A shortcut drawn as keys: caps with a skirt below the face, in a tray
//! recessed into the card. A held key's face sinks into its skirt. The light
//! comes from above, and a key's size never changes, so holding one never
//! shifts its neighbours.
use crate::motion;
use rune::{Color, El, Shadow, TextStyle, Transition, col, row, text};
use rune_kit_core::Kit;

const KEY_H: f32 = 22.0;
/// What shows of the cap below its face, and how much of it a press hides.
const SKIRT: f32 = 2.0;
const TRAVEL: f32 = 1.5;
const FACE_RADIUS: f32 = 4.0;
const FACE_PX: f32 = 6.0;
const KEY_GAP: f32 = 3.0;
pub const TRAY_PAD: f32 = 3.0;
const RIM: f32 = 1.0;
/// Concentric with the caps inside it.
pub const TRAY_RADIUS: f32 = FACE_RADIUS + RIM + TRAY_PAD;
pub const TRAY_H: f32 = KEY_H + 2.0 * TRAY_PAD;
const LEGEND: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0);

struct Paint {
    face: Color,
    top: Color,
    bottom: Color,
    skirt: Color,
    tray: Color,
    lip: Color,
}

fn paint(k: &Kit) -> Paint {
    let (black, white) = (Color::BLACK, Color::WHITE);
    if k.dark {
        Paint {
            face: k.c.page.mix(white, 0.05),
            top: white.alpha(0.16),
            bottom: white.alpha(0.05),
            skirt: k.c.page.mix(black, 0.55),
            tray: black.alpha(0.3),
            lip: black.alpha(0.5),
        }
    } else {
        Paint {
            face: white,
            top: black.alpha(0.08),
            bottom: black.alpha(0.16),
            skirt: white.mix(black, 0.26),
            tray: black.alpha(0.05),
            lip: black.alpha(0.12),
        }
    }
}

/// One key.
pub fn key(k: &Kit, legend: &str, held: bool) -> El {
    let p = paint(k);
    let mut face = row()
        .key("face")
        .h(KEY_H - SKIRT)
        .min_w(KEY_H)
        .px(FACE_PX)
        .center()
        .radius(FACE_RADIUS)
        .fill(p.face)
        .border_gradient(RIM, p.top, p.bottom)
        .offset(0.0, if held { TRAVEL } else { 0.0 })
        .child(
            text(legend.to_owned())
                .key("legend")
                .font(LEGEND)
                .color(k.c.text_base),
        );
    if held {
        // A key shown because it went down arrives by sinking.
        face = face.transition(Transition::offset(0.0, -TRAVEL).springs(motion::SWAP));
    }
    col()
        .key(format!("key-{legend}"))
        .h(KEY_H)
        .radius(FACE_RADIUS + RIM)
        .fill(p.skirt)
        .transition(Transition::none())
        .child(face)
}

/// Keys side by side in their tray.
pub fn tray(k: &Kit, legends: &[String], held: bool) -> El {
    let p = paint(k);
    row()
        .key("tray")
        .h(TRAY_H)
        .padding(TRAY_PAD)
        .gap(KEY_GAP)
        .center_y()
        .radius(TRAY_RADIUS)
        .fill(p.tray)
        .box_shadow(Shadow {
            y: 1.0,
            blur: 2.0,
            color: p.lip,
            inset: true,
            ..Shadow::default()
        })
        .children(legends.iter().map(|legend| key(k, legend, held)))
}
