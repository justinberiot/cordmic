//! The menu bar icon: the app icon's smiling microphone as an 18 pt template
//! image. Drawn as vector paths, so it is sharp at every scale, and macOS
//! colours it for light and dark menu bars. Coordinates are points, y down.
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSGraphicsContext, NSImage, NSLineCapStyle,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// Smiling, listening.
    Unmuted,
    /// Smiling, with a slash.
    Muted,
    /// Eyes closed: not set up, or waiting for Discord.
    Asleep,
}

const SIZE: f64 = 18.0;
/// Line width of the holder, stem and slash.
const STROKE: f64 = 1.4;
/// The holder's centre line: a U around the head's lower half.
const HOLDER_X: f64 = 9.0;
const HOLDER_Y: f64 = 7.4;
const HOLDER_R: f64 = 4.9;
const HOLDER_TOP: f64 = 5.6;

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn point(x: f64, y: f64) -> NSPoint {
    NSPoint::new(x, y)
}

fn stroked(width: f64) -> Retained<NSBezierPath> {
    let path = NSBezierPath::bezierPath();
    path.setLineWidth(width);
    path.setLineCapStyle(NSLineCapStyle::Round);
    path
}

// Draw with `operation`: SourceOver paints, Clear cuts out.
fn with(context: &NSGraphicsContext, operation: NSCompositingOperation, draw: impl Fn()) {
    context.saveGraphicsState();
    context.setCompositingOperation(operation);
    draw();
    context.restoreGraphicsState();
}

fn draw(glyph: Glyph) {
    let Some(context) = NSGraphicsContext::currentContext() else {
        return;
    };
    NSColor::blackColor().set();

    // Head, then its face cut out of it.
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect(5.5, 1.0, 7.0, 10.0), 3.5, 3.5)
        .fill();
    with(&context, NSCompositingOperation::Clear, || {
        for x in [7.6, 10.4] {
            match glyph {
                Glyph::Asleep => {
                    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                        rect(x - 0.95, 5.4, 1.9, 1.0),
                        0.5,
                        0.5,
                    )
                    .fill();
                }
                Glyph::Unmuted | Glyph::Muted => {
                    NSBezierPath::bezierPathWithOvalInRect(rect(x - 0.95, 4.7, 1.9, 1.9)).fill();
                }
            }
        }
        if glyph != Glyph::Asleep {
            let smile = stroked(0.75);
            // Angles grow clockwise on screen when y points down: 20° to
            // 160° passes through 90°, the bottom.
            smile.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
                point(9.0, 7.2),
                0.95,
                20.0,
                160.0,
                false,
            );
            smile.stroke();
        }
    });

    // Holder: up the left side, around the bottom, up the right side.
    let holder = stroked(STROKE);
    holder.moveToPoint(point(HOLDER_X - HOLDER_R, HOLDER_TOP));
    holder.lineToPoint(point(HOLDER_X - HOLDER_R, HOLDER_Y));
    holder.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
        point(HOLDER_X, HOLDER_Y),
        HOLDER_R,
        180.0,
        0.0,
        true,
    );
    holder.lineToPoint(point(HOLDER_X + HOLDER_R, HOLDER_TOP));
    holder.stroke();

    // Stem and base.
    let stem = stroked(STROKE);
    stem.moveToPoint(point(HOLDER_X, HOLDER_Y + HOLDER_R));
    stem.lineToPoint(point(HOLDER_X, 15.2));
    stem.stroke();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect(5.6, 14.9, 6.8, 1.7), 0.85, 0.85)
        .fill();

    if glyph == Glyph::Muted {
        // A gap around the slash keeps it readable over the microphone.
        let slash = |width: f64| {
            let path = stroked(width);
            path.moveToPoint(point(3.2, 2.4));
            path.lineToPoint(point(14.8, 15.6));
            path.stroke();
        };
        with(&context, NSCompositingOperation::Clear, || slash(3.2));
        slash(STROKE);
    }
}

/// The menu bar image for `glyph`, described for VoiceOver as `description`.
pub fn image(glyph: Glyph, description: &str) -> Retained<NSImage> {
    let handler = RcBlock::new(move |_rect: NSRect| -> Bool {
        draw(glyph);
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(SIZE, SIZE), true, &handler);
    image.setTemplate(true);
    image.setAccessibilityDescription(Some(&NSString::from_str(description)));
    image
}
