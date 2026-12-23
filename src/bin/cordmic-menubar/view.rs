//! The Settings window: a sidebar on the window's ground, with Cordmic's live
//! status, beside a raised panel holding a page: a title and rounded cards of
//! rows, after the settings of Anomaly's Hex and Spaceman. It doubles as
//! first-run setup, opening on the Discord page. Changes apply at once, with
//! no Save button. Every size is a named token; a new number is a new token.
use crate::keycaps::{self, TRAY_H, TRAY_RADIUS};
use crate::state::{App, Login, Saved, Setup, Tab};
use crate::{icons, motion};
use cordmic::config;
use cordmic::control::State as Connection;
use cordmic::shortcut::UNSUPPORTED_KEY;
use rune::{
    AppSpec, Color, Cx, El, Icon, LiveRegion, TextStyle, Titlebar, Transition, Tx, WindowOptions,
    col, el, icon, row, secret_input, text, text_input,
};
use rune_kit_core::headless::{ShortcutRecorder, ShortcutRejection};
use rune_kit_core::{Button, ButtonVariant, Kit, Switch};

pub const PORTAL_URL: &str = "https://discord.com/developers/applications";

/// The window, which does not resize.
pub const WINDOW: (f32, f32) = (740.0, 548.0);
const SIDEBAR_W: f32 = 200.0;
/// Room the transparent title bar takes at the top.
const TITLEBAR_H: f32 = 28.0;
const TAB_H: f32 = 28.0;
const TAB_GAP: f32 = 4.0;
const SIDEBAR_PX: f32 = 10.0;
/// The panel's gap to the window's edges.
const PANEL_INSET: f32 = 8.0;
const PANEL_W: f32 = WINDOW.0 - SIDEBAR_W - PANEL_INSET;
const PANEL_RADIUS: f32 = 10.0;
/// The app icon beside its name and status, and on the welcome screen.
const APP_ICON: f32 = 32.0;
const APP_ICON_LARGE: f32 = 72.0;
const APP_GAP: f32 = 10.0;
const DOT: f32 = 6.0;
/// From the panel's edge to a card's edge.
const CARD_EDGE: f32 = 16.0;
/// Inside a card: from its edge to row text and controls.
const ROW_PX: f32 = 16.0;
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 12.0;
/// One-line row, and title-plus-description row.
const ROW_H: f32 = 48.0;
const ROW_H_DESCRIBED: f32 = 60.0;
const SECTION_GAP: f32 = 24.0;
const LABEL_GAP: f32 = 8.0;
/// Space kept between a row's text and its control.
const CONTROL_GAP: f32 = 12.0;
const CONTROL_H: f32 = 28.0;
/// Around the recorder's prompt, and its ring while listening.
const PROMPT_PX: f32 = 10.0;
const PROMPT_GAP: f32 = 8.0;
const RING_W: f32 = 2.0;
const RING_GAP: f32 = 2.0;
const FIELD_W: f32 = 240.0;
const FIELD_PX: f32 = 8.0;
const CARD_RADIUS: f32 = 10.0;
const CONTROL_RADIUS: f32 = 6.0;
const WELCOME_W: f32 = 440.0;

const HEADING: TextStyle = TextStyle::new(20.0, 600.0).lh(26.0);
const SECTION: TextStyle = TextStyle::new(13.0, 600.0).lh(17.0);
const NAME: TextStyle = TextStyle::new(13.0, 600.0).lh(18.0);
const TITLE: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
const DETAIL: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0);

/// The window around `App`, for the app, the preview and the tests.
pub fn host(spec: AppSpec<App>) -> rune::App<App> {
    rune::App::new(spec)
        .titlebar(Titlebar::new(TITLEBAR_H))
        .window_options(
            WindowOptions::default()
                .resizable(false)
                .min_size(WINDOW)
                .max_size(WINDOW),
        )
        .on_close(|app, _| app.closed())
}

trait Dips {
    /// Dip slightly while pressed.
    fn dips(self) -> Self;
}

impl Dips for El {
    fn dips(self) -> Self {
        motion::dips(self)
    }
}

#[derive(Clone, Copy)]
enum Tone {
    Muted,
    Good,
    Warning,
    Error,
}

impl Tone {
    fn color(self, k: &Kit) -> Color {
        match self {
            Tone::Muted => k.c.text_muted,
            Tone::Good => k.c.success.fg,
            Tone::Warning => k.c.warning.fg,
            Tone::Error => k.c.danger.fg,
        }
    }
}

type Detail = (String, Tone);

fn muted(text: impl Into<String>) -> Detail {
    (text.into(), Tone::Muted)
}

fn error(text: impl Into<String>) -> Detail {
    (text.into(), Tone::Error)
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let mut k = Kit::neutral(cx.system_dark());
    k.c.bg_accent = cx.accent();
    // The panel is the page; the window's ground is darker, and cards are the
    // page with a little ink over it, so both themes read the same way.
    let ink = k.c.text_base;
    if k.dark {
        k.c.bg_base = k.c.page;
        k.c.bg_deep = k.c.page.mix(Color::BLACK, 0.45);
        k.c.bg_button_neutral = ink.alpha(0.09);
    } else {
        k.c.bg_deep = k.c.bg_base.mix(ink, 0.05);
    }
    k.c.layer_01 = ink.alpha(0.035);
    k.c.layer_03 = ink.alpha(0.09);
    let k = &k;
    let page = match (&app.setup, app.tab) {
        (Setup::Welcome, _) => return welcome(app, k),
        (_, Tab::General) => general(app, k),
        (_, Tab::Discord) => discord(app, k),
    };
    row()
        .key("settings")
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .motion(motion::SETTLE)
        .child(sidebar(app, k))
        .child(
            el().key("panel")
                .w(PANEL_W)
                .h(WINDOW.1 - 2.0 * PANEL_INSET)
                .mt(PANEL_INSET)
                .radius(PANEL_RADIUS)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_base)
                .shadow(
                    1.0,
                    3.0,
                    Color::BLACK.alpha(if k.dark { 0.3 } else { 0.06 }),
                )
                // The highlight shows the change; the page itself just swaps.
                .child(page.transition(Transition::none())),
        )
}

/// What Cordmic is doing, for the sidebar.
fn status(app: &App) -> (&'static str, Tone) {
    match (&app.saved, app.connection) {
        (Saved::Missing, _) => ("Not set up", Tone::Muted),
        (Saved::Unreadable, _) => ("Needs attention", Tone::Error),
        (Saved::Ready(_), Connection::Connected { muted: true }) => ("Muted", Tone::Error),
        (Saved::Ready(_), Connection::Connected { muted: false }) => ("Live", Tone::Good),
        (Saved::Ready(_), Connection::Disconnected) => ("Waiting for Discord", Tone::Warning),
    }
}

fn identity(app: &App, k: &Kit) -> El {
    let (status, tone) = status(app);
    let line = text(status).font(DETAIL).color(k.c.text_muted);
    row()
        .key("identity")
        .w_full()
        .px(SIDEBAR_PX)
        .gap(APP_GAP)
        .center_y()
        .window_drag()
        .child(icon(&icons::APP, APP_ICON).key("app-icon").a11y_hidden())
        .child(
            col()
                .key("names")
                .grow(1.0)
                .child(text("Cordmic").key("name").font(NAME).color(k.c.text_base))
                .child(
                    row()
                        .key("status")
                        .role("status")
                        .label(status)
                        .live_region(LiveRegion::Polite)
                        .w_full()
                        .gap(DOT)
                        .center_y()
                        .child(
                            el().key("dot")
                                .size(DOT, DOT)
                                .radius(DOT / 2.0)
                                .fill(tone.color(k)),
                        )
                        .child(motion::swaps(status, line).a11y_hidden()),
                ),
        )
}

fn sidebar(app: &App, k: &Kit) -> El {
    let tab = |key: &'static str, label: &'static str, glyph: &'static Icon, tab: Tab| {
        let selected = app.tab == tab;
        let ink = if selected {
            k.c.text_base
        } else {
            k.c.text_muted
        };
        let item = row()
            .key(key)
            .role("tab")
            .label(label)
            .a11y_selected(selected)
            .focusable(true)
            .w_full()
            .h(TAB_H)
            .px(SIDEBAR_PX)
            .gap(LABEL_GAP)
            .center_y()
            .radius(CONTROL_RADIUS)
            .on_press(move |app: &mut App| app.select(tab))
            .child(icon(glyph, ICON).color(ink).a11y_hidden())
            .child(text(label).font(TITLE).color(ink).a11y_hidden());
        if selected {
            item
        } else {
            item.hover(k.c.hover)
        }
    };
    let index = match app.tab {
        Tab::General => 0.0,
        Tab::Discord => 1.0,
    };
    let highlight = motion::slides(
        el().key("highlight")
            .size(SIDEBAR_W - 2.0 * SIDEBAR_PX, TAB_H)
            .absolute(0.0, index * (TAB_H + TAB_GAP))
            .radius(CONTROL_RADIUS)
            .fill(k.c.layer_03)
            .a11y_hidden(),
    );
    col()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .px(SIDEBAR_PX)
        .pb(ROW_PX)
        .child(
            el().key("sidebar-top")
                .w_full()
                .h(TITLEBAR_H + LABEL_GAP)
                .window_drag(),
        )
        .child(identity(app, k).mb(ROW_PX))
        .child(
            col()
                .key("tabs")
                .role("tablist")
                .label("Settings")
                .gap(TAB_GAP)
                .child(highlight)
                .child(tab("tab-general", "General", &icons::SLIDERS, Tab::General))
                .child(tab("tab-discord", "Discord", &icons::CHAT, Tab::Discord)),
        )
        .child(el().grow(1.0))
        .child(
            text(concat!("Version ", env!("CARGO_PKG_VERSION")))
                .key("version")
                .px(SIDEBAR_PX)
                .font(DETAIL)
                .color(k.c.text_muted),
        )
}

fn page(k: &Kit, key: &'static str, title: &'static str, sections: Vec<El>) -> El {
    col()
        .key(key)
        .w_full()
        .h_full()
        .px(CARD_EDGE)
        .child(el().key("page-top").w_full().h(TITLEBAR_H).window_drag())
        .child(
            text(title)
                .key("heading")
                .role("heading")
                .px(ROW_PX)
                .pb(SECTION_GAP - TAB_GAP)
                .font(HEADING)
                .color(k.c.text_base),
        )
        .child(
            col()
                .key("sections")
                .w_full()
                .gap(SECTION_GAP)
                .children(sections),
        )
}

fn section(k: &Kit, title: &'static str, card: El) -> El {
    col()
        .key(title)
        .w_full()
        .gap(LABEL_GAP)
        .child(
            text(title)
                .key("title")
                .px(ROW_PX)
                .font(SECTION)
                .color(k.c.text_muted),
        )
        .child(card)
}

fn card(k: &Kit, rows: Vec<El>) -> El {
    let mut card = col()
        .key("card")
        .w_full()
        .radius(CARD_RADIUS)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted);
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(
                el().key(format!("rule-{index}"))
                    .mx(ROW_PX)
                    .h(1.0)
                    .fill(k.c.border_muted),
            );
        }
        card = card.child(row);
    }
    card
}

/// An icon, a title with an optional description, and a control at the right.
fn setting(
    k: &Kit,
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    detail: Option<Detail>,
    control: Option<El>,
) -> El {
    let height = if detail.is_some() {
        ROW_H_DESCRIBED
    } else {
        ROW_H
    };
    let mut words = col()
        .key("words")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(text(title).key("title").font(TITLE).color(k.c.text_base));
    if let Some((detail, tone)) = detail {
        // Full text on hover, should a long error be cut.
        let line = text(detail.clone())
            .truncate()
            .help(detail.clone())
            .font(DETAIL)
            .color(tone.color(k));
        words = words.child(
            motion::swaps(&detail, line)
                .key("detail")
                .live_region(LiveRegion::Polite),
        );
    }
    let row = row()
        .key(key)
        .w_full()
        .h(height)
        .px(ROW_PX)
        .center_y()
        .child(icon(glyph, ICON).color(k.c.icon_muted).a11y_hidden())
        .child(words.ml(ICON_GAP).mr(CONTROL_GAP));
    match control {
        Some(control) => row.child(control),
        None => row,
    }
}

fn general(app: &App, k: &Kit) -> El {
    let config = app.config();
    let configured = config.is_some();
    let dictation = config.is_some_and(|config| config.mute_while_dictating);
    let dictation_detail = match &app.dictation_error {
        Some(why) => error(format!("Could not save: {why}")),
        None if !app.hex_installed => {
            muted("Works with Hex (anoma.ly/hex), which isn't set up on this Mac")
        }
        None => muted("Unmutes when you stop, unless you changed it meanwhile"),
    };
    let (login_on, login_detail) = match &app.login {
        Login::Unavailable => (
            false,
            muted("Only the installed Cordmic.app can launch at login"),
        ),
        Login::Failed { on, why } => (*on, error(why.as_str())),
        Login::Set(true) | Login::Changing(true) => {
            (true, muted("Also restarts Cordmic if it crashes"))
        }
        Login::Set(false) | Login::Changing(false) => {
            (false, muted("Quit stays quit until you open Cordmic again"))
        }
    };
    let login_locked = matches!(app.login, Login::Unavailable | Login::Changing(_));
    let config_detail = if app.saved == Saved::Unreadable {
        error("Can't be used. Fix it, or authorize again to replace it")
    } else {
        muted(config_path())
    };
    page(
        k,
        "general",
        "General",
        vec![
            card(
                k,
                vec![
                    setting(
                        k,
                        "shortcut",
                        &icons::KEYBOARD,
                        "Toggle mute",
                        Some(recorder_detail(app)),
                        Some(recorder(app, k)),
                    ),
                    setting(
                        k,
                        "dictation",
                        &icons::MIC_OFF,
                        "Mute Discord while dictating with Hex",
                        Some(dictation_detail),
                        Some(
                            Switch::new(dictation)
                                .key("dictation-switch")
                                .label("Mute Discord while dictating with Hex")
                                .hide_label()
                                .disabled(!configured)
                                .on_toggle(App::toggle_dictation_mute)
                                .build(k),
                        ),
                    ),
                    setting(
                        k,
                        "login",
                        &icons::POWER,
                        "Launch at login",
                        Some(login_detail),
                        Some(
                            Switch::new(login_on)
                                .key("login-switch")
                                .label("Launch at login")
                                .hide_label()
                                .disabled(login_locked)
                                .on_toggle(App::toggle_login)
                                .build(k),
                        ),
                    ),
                ],
            ),
            section(
                k,
                "Configuration",
                card(
                    k,
                    vec![setting(
                        k,
                        "config",
                        &icons::DOCUMENT,
                        "config.toml",
                        Some(config_detail),
                        Some(
                            Button::new("Show in Finder")
                                .disabled(app.saved == Saved::Missing)
                                .on_press(|app: &mut App| app.reveal_config())
                                .build(k)
                                .key("show-config")
                                .dips(),
                        ),
                    )],
                ),
            ),
        ],
    )
}

fn config_path() -> String {
    let Ok(path) = config::path() else {
        return String::new();
    };
    let home = std::env::var_os("HOME").unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

fn recorder_detail(app: &App) -> Detail {
    if app.config().is_none() {
        return muted("Available once Cordmic is connected to Discord");
    }
    if app.recorder.is_recording() {
        return match app.recorder.rejection() {
            Some(ShortcutRejection::Message(why)) => error(why.as_str()),
            // The recorder itself only refuses keys that can't be shortcuts.
            Some(ShortcutRejection::Error(_)) => error(UNSUPPORTED_KEY),
            None => muted("Press the new keys. Esc cancels, ⌫ removes it."),
        };
    }
    match &app.shortcut_error {
        Some(why) => error(why.as_str()),
        None => muted("Click the shortcut to change it"),
    }
}

fn recorder(app: &App, k: &Kit) -> El {
    let enabled = app.config().is_some();
    let recording = app.recorder.is_recording();
    let keys = app.recorder_keys();
    let face = if keys.is_empty() {
        prompt(k, recording, enabled)
    } else {
        keycaps::tray(k, &keys, recording)
    };
    let mut control = row()
        .h(TRAY_H)
        .center_y()
        .radius(TRAY_RADIUS)
        .child(face.transition(Transition::none()).a11y_hidden());
    if enabled {
        control = motion::dips(control.hover(k.c.hover));
    }
    if recording {
        control = control.outline(RING_W, RING_GAP, k.c.border_focus);
    }
    ShortcutRecorder::new("recorder", &app.recorder, control, |app: &mut App| {
        &mut app.recorder
    })
    .label("Toggle mute shortcut")
    .disabled(!enabled)
    // Cordmic words every refusal itself.
    .allow_unmodified(true)
    .on_begin(|app: &mut App, _| app.recording_started())
    .on_cancel(|app: &mut App, _| app.recording_cancelled())
    .on_validate(|app: &mut App, next, _| app.propose(next).map_err(ShortcutRejection::Message))
    .build()
}

/// The recorder with no keys to show: waiting for some, or with none set.
fn prompt(k: &Kit, recording: bool, enabled: bool) -> El {
    let words = |label, ink| text(label).key("words").font(TITLE).color(ink);
    let face = row()
        .key("prompt")
        .h(TRAY_H)
        .pl(PROMPT_PX)
        .gap(PROMPT_GAP)
        .center_y()
        .radius(TRAY_RADIUS);
    if recording {
        return face
            .pr(keycaps::TRAY_PAD)
            .fill(k.c.border_focus.alpha(0.12))
            .child(
                el().key("dot")
                    .size(DOT, DOT)
                    .radius(DOT / 2.0)
                    .fill(k.c.border_focus),
            )
            .child(words("Press shortcut…", k.c.text_base))
            .child(keycaps::key(k, "esc", false));
    }
    let ink = if enabled {
        k.c.text_base
    } else {
        k.c.text_faint
    };
    face.pr(PROMPT_PX)
        .fill(k.c.layer_03)
        .child(words("Record shortcut", ink))
}

fn connection_detail(app: &App) -> Detail {
    match (&app.setup, app.connection) {
        (Setup::Running(step), _) => muted(step.as_str()),
        (Setup::Failed(why), _) => error(why.as_str()),
        (Setup::Authorized, _) => muted("Authorized. Connecting…"),
        _ if app.saved == Saved::Unreadable => error("config.toml can't be used: authorize again"),
        _ if app.saved == Saved::Missing => muted("Not set up yet: follow the steps below"),
        (_, Connection::Connected { .. }) => ("● Connected to Discord".into(), Tone::Good),
        (_, Connection::Disconnected) => ("● Waiting for Discord".into(), Tone::Warning),
    }
}

fn discord(app: &App, k: &Kit) -> El {
    let busy = app.busy();
    let authorize = Button::new("Authorize")
        .variant(if app.needs_authorizing() {
            ButtonVariant::Contrast
        } else {
            ButtonVariant::Neutral
        })
        .disabled(busy)
        .on_press(|app: &mut App| app.authorize())
        .build(k)
        .key("authorize")
        .dips();
    let id = field(
        k,
        "client-id-box",
        text_input(&app.id, TITLE)
            .key("client-id")
            .label("Application ID")
            .single_line()
            .placeholder("123456789012345678", k.c.text_faint)
            .on_edit(|app: &mut App| &mut app.id),
        busy,
    );
    // The saved secret is never shown; say that it exists instead.
    let saved = if app.config().is_some() {
        "Saved in Keychain"
    } else {
        ""
    };
    let secret = field(
        k,
        "client-secret-box",
        secret_input(&app.secret, TITLE)
            .key("client-secret")
            .label("Client Secret")
            .placeholder(saved, k.c.text_faint)
            .on_secret_edit(|app: &mut App| &mut app.secret),
        busy,
    );
    page(
        k,
        "discord",
        "Discord",
        vec![
            card(
                k,
                vec![setting(
                    k,
                    "connection",
                    &icons::SIGNAL,
                    "Connection",
                    Some(connection_detail(app)),
                    Some(authorize),
                )],
            ),
            section(
                k,
                "Application",
                card(
                    k,
                    vec![
                        setting(
                            k,
                            "application-id",
                            &icons::HASH,
                            "Application ID",
                            None,
                            Some(id),
                        ),
                        setting(
                            k,
                            "application-secret",
                            &icons::KEY,
                            "Client Secret",
                            None,
                            Some(secret),
                        ),
                    ],
                ),
            ),
            section(k, "Create an application", steps(k)),
        ],
    )
}

fn field(k: &Kit, key: &'static str, input: El, locked: bool) -> El {
    row()
        .key(key)
        .w(FIELD_W)
        .h(CONTROL_H)
        .px(FIELD_PX)
        .center_y()
        .radius(CONTROL_RADIUS)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base)
        .child(
            input
                .grow(1.0)
                .min_w(0.0)
                .color(if locked {
                    k.c.text_faint
                } else {
                    k.c.text_base
                })
                .disabled(locked)
                .on_submit(|app: &mut App, _| app.authorize()),
        )
}

fn steps(k: &Kit) -> El {
    card(
        k,
        vec![
            setting(
                k,
                "step-1",
                &icons::ONE,
                "Create an application",
                Some(muted("In the Discord Developer Portal")),
                Some(
                    Button::new("Open Portal")
                        .on_press(|_: &mut App, tx: &mut Tx| {
                            if let Err(err) = tx.open_url(PORTAL_URL) {
                                eprintln!("Could not open the Developer Portal: {err}");
                            }
                        })
                        .build(k)
                        .key("open-portal")
                        .dips(),
                ),
            ),
            setting(
                k,
                "step-2",
                &icons::TWO,
                "Add the redirect URL",
                Some(muted(format!(
                    "{} under OAuth2 › Redirects",
                    config::REDIRECT_URI
                ))),
                Some(
                    Button::new("Copy URL")
                        .on_press(|_: &mut App, tx: &mut Tx| tx.copy(config::REDIRECT_URI))
                        .build(k)
                        .key("copy-url")
                        .dips(),
                ),
            ),
            setting(
                k,
                "step-3",
                &icons::THREE,
                "Paste its ID and secret above",
                Some(muted("Both are on its OAuth2 page")),
                None,
            ),
        ],
    )
}

fn welcome(app: &App, k: &Kit) -> El {
    col()
        .key("welcome")
        .w_full()
        .h_full()
        .center()
        .gap(ROW_PX)
        .fill(k.c.bg_base)
        .window_drag()
        .child(
            icon(&icons::APP, APP_ICON_LARGE)
                .key("app-icon")
                .a11y_hidden(),
        )
        .child(
            text("Cordmic is ready")
                .key("heading")
                .role("heading")
                .font(HEADING)
                .color(k.c.text_base),
        )
        .child(
            text(app.welcome())
                .key("how")
                .w(WELCOME_W)
                .wrap()
                .align(rune::Align::Center)
                .font(TITLE)
                .color(k.c.text_muted),
        )
        .child(
            Button::new("Done")
                .variant(ButtonVariant::Contrast)
                .on_press(|app: &mut App| app.dismiss_welcome())
                .build(k)
                .key("done")
                .dips()
                .default_button(),
        )
}
