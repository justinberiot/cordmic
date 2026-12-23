//! Building blocks for the Settings window, after the settings pages of
//! Anomaly's Hex and Spaceman (Spaceman's `docs/design-system.md`): a page
//! title, then rounded cards of rows. A row has an optional SF Symbol, a title
//! with an optional description below it, and its control on the right edge.
//!
//! Every size is a named token on a 4 pt scale; a new number is a new token.
//! Pages are flipped views, so frames read top-down.
use cordmic::ui::{Detail, Tone};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSColor, NSFont, NSImage, NSImageView,
    NSLineBreakMode, NSSwitch, NSTextField, NSTitlePosition, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

/// The window, as it opens (it does not resize).
pub const WINDOW: NSSize = NSSize::new(740.0, 548.0);
/// The sidebar's width; pages fill the rest.
pub const SIDEBAR_W: f64 = 200.0;
/// Room the transparent title bar takes at the top.
pub const TITLEBAR_H: f64 = 28.0;
/// From the page's edge to a card's edge.
const CARD_EDGE: f64 = 24.0;
/// Inside a card: from its edge to row text and controls.
const ROW_PX: f64 = 16.0;
/// A row's leading symbol, and the column it takes.
const ICON: f64 = 16.0;
const ICON_LEAD: f64 = 28.0;
/// One-line row, and title-plus-description row.
const ROW_H: f64 = 48.0;
const ROW_H_DESCRIBED: f64 = 60.0;
/// Between sections; section label to its card.
const SECTION_GAP: f64 = 24.0;
const LABEL_GAP: f64 = 8.0;
/// Space kept between a row's text and its control.
const CONTROL_GAP: f64 = 12.0;
const CARD_RADIUS: f64 = 10.0;

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

define_class!(
    /// An NSView whose origin is top-left, so layouts read top-down.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CordmicFlippedView"]
    #[derive(Debug)]
    pub struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    pub fn with_frame(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: NSView's designated initialiser, called once on a fresh allocation.
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] }
    }
}

pub fn label(mtm: MainThreadMarker, text: &str, size: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(size)));
    label
}

/// A row's grey second line, which `set_detail` recolours for errors.
pub fn detail(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let detail = label(mtm, text, 11.0);
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    detail.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    detail
}

pub fn set_detail(field: &NSTextField, (text, tone): &Detail) {
    let text = NSString::from_str(text);
    field.setStringValue(&text);
    // The whole text, should the row cut it.
    field.setToolTip(Some(&text));
    field.setTextColor(Some(&color(*tone)));
}

pub fn color(tone: Tone) -> Retained<NSColor> {
    match tone {
        Tone::Muted => NSColor::secondaryLabelColor(),
        Tone::Good => NSColor::systemGreenColor(),
        Tone::Warning => NSColor::systemOrangeColor(),
        Tone::Error => NSColor::systemRedColor(),
    }
}

pub fn symbol(mtm: MainThreadMarker, name: &str) -> Option<Retained<NSImageView>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    let view = NSImageView::imageViewWithImage(&image, mtm);
    view.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    Some(view)
}

pub fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    action: Sel,
) -> Retained<NSButton> {
    // SAFETY: `target` is the app delegate, which outlives the window and
    // implements every action passed here.
    unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            mtm,
        )
    }
}

/// One row of a card.
pub struct Row {
    pub icon: Option<&'static str>,
    pub title: String,
    pub detail: Option<Retained<NSTextField>>,
    /// The control and its size, placed against the card's right edge.
    pub control: Option<(Retained<NSView>, NSSize)>,
}

impl Row {
    pub fn new(icon: &'static str, title: &str) -> Self {
        Row {
            icon: Some(icon),
            title: title.to_string(),
            detail: None,
            control: None,
        }
    }

    pub fn detail(mut self, detail: &Retained<NSTextField>) -> Self {
        self.detail = Some(detail.clone());
        self
    }

    /// A switch at the size this macOS draws it, named after the row for
    /// VoiceOver.
    pub fn switch(self, switch: &NSSwitch) -> Self {
        switch.setAccessibilityLabel(Some(&NSString::from_str(&self.title)));
        switch.sizeToFit();
        let size = switch.frame().size;
        self.control(switch, size.width, size.height)
    }

    pub fn control(mut self, control: &NSView, width: f64, height: f64) -> Self {
        let control = objc2::Message::retain(control);
        self.control = Some((control, NSSize::new(width, height)));
        self
    }
}

/// A page being laid out top-down.
pub struct Page {
    mtm: MainThreadMarker,
    pub view: Retained<FlippedView>,
    y: f64,
}

impl Page {
    pub fn new(mtm: MainThreadMarker, title: &str) -> Self {
        let view = FlippedView::with_frame(
            mtm,
            rect(SIDEBAR_W, 0.0, WINDOW.width - SIDEBAR_W, WINDOW.height),
        );
        let heading = label(mtm, title, 20.0);
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(20.0)));
        heading.setFrame(rect(CARD_EDGE + ROW_PX, TITLEBAR_H + 8.0, 400.0, 26.0));
        view.addSubview(&heading);
        Page {
            mtm,
            view,
            y: TITLEBAR_H + 8.0 + 26.0 + SECTION_GAP - 4.0,
        }
    }

    fn card_width(&self) -> f64 {
        WINDOW.width - SIDEBAR_W - 2.0 * CARD_EDGE
    }

    /// A section label above the next card.
    pub fn section(&mut self, title: &str) {
        let heading = label(self.mtm, title, 13.0);
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        heading.setTextColor(Some(&NSColor::secondaryLabelColor()));
        heading.setFrame(rect(CARD_EDGE + ROW_PX, self.y, 400.0, 17.0));
        self.view.addSubview(&heading);
        self.y += 17.0 + LABEL_GAP;
    }

    pub fn card(&mut self, rows: Vec<Row>) {
        let width = self.card_width();
        let heights: Vec<f64> = rows
            .iter()
            .map(|row| {
                if row.detail.is_some() {
                    ROW_H_DESCRIBED
                } else {
                    ROW_H
                }
            })
            .collect();
        let total: f64 = heights.iter().sum();
        let card = NSBox::new(self.mtm);
        card.setBoxType(NSBoxType::Custom);
        card.setTitlePosition(NSTitlePosition::NoTitle);
        card.setCornerRadius(CARD_RADIUS);
        card.setBorderWidth(1.0);
        card.setBorderColor(&NSColor::separatorColor());
        card.setFillColor(&NSColor::labelColor().colorWithAlphaComponent(0.04));
        card.setFrame(rect(CARD_EDGE, self.y, width, total));
        self.view.addSubview(&card);

        let mut top = self.y;
        for (index, (row, height)) in rows.into_iter().zip(heights).enumerate() {
            if index > 0 {
                let rule = NSBox::new(self.mtm);
                rule.setBoxType(NSBoxType::Separator);
                rule.setFrame(rect(CARD_EDGE + ROW_PX, top, width - 2.0 * ROW_PX, 1.0));
                self.view.addSubview(&rule);
            }
            self.place(row, top, height, width);
            top += height;
        }
        self.y = top + SECTION_GAP;
    }

    fn place(&self, row: Row, top: f64, height: f64, width: f64) {
        let mut text_x = CARD_EDGE + ROW_PX;
        if let Some(icon) = row.icon.and_then(|name| symbol(self.mtm, name)) {
            icon.setFrame(rect(text_x, top + (height - ICON) / 2.0, ICON, ICON));
            self.view.addSubview(&icon);
            text_x += ICON_LEAD;
        }
        let right = CARD_EDGE + width - ROW_PX;
        let control_x = match row.control {
            Some((ref control, size)) => {
                let x = right - size.width;
                control.setFrame(rect(
                    x,
                    top + (height - size.height) / 2.0,
                    size.width,
                    size.height,
                ));
                self.view.addSubview(control);
                x
            }
            None => right,
        };
        let text_w = control_x - CONTROL_GAP - text_x;
        let title = label(self.mtm, &row.title, 13.0);
        let title_top = if row.detail.is_some() {
            top + 11.0
        } else {
            top + 15.0
        };
        title.setFrame(rect(text_x, title_top, text_w, 18.0));
        self.view.addSubview(&title);
        if let Some(detail) = row.detail {
            detail.setFrame(rect(text_x, top + 31.0, text_w, 16.0));
            self.view.addSubview(&detail);
        }
    }
}
