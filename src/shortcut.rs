//! Shortcuts as Cordmic stores and shows them, and the recorder that captures
//! a new one in Settings. Pure logic: the app feeds it key presses and
//! carries out the effects it returns, so it is testable without AppKit.
//!
//! The recorder captures physical keys (macOS virtual key codes, ANSI
//! layout), the same keys Carbon registers, so a recorded chord fires from
//! the same keys whatever the keyboard layout.

/// Modifier keys held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

impl Mods {
    /// ⌃, ⌥ or ⌘: the modifiers that keep a shortcut from stealing typing.
    fn guards_typing(self) -> bool {
        self.control || self.option || self.command
    }

    fn any(self) -> bool {
        self.guards_typing() || self.shift
    }

    /// The held modifiers in macOS order, for a recorder that is listening.
    pub fn symbols(self) -> String {
        [
            (self.control, "⌃"),
            (self.option, "⌥"),
            (self.shift, "⇧"),
            (self.command, "⌘"),
        ]
        .iter()
        .filter(|(held, _)| *held)
        .map(|(_, symbol)| *symbol)
        .collect()
    }
}

impl Mods {
    /// One legend per held modifier, in macOS order.
    fn keys(self) -> Vec<String> {
        self.symbols().chars().map(String::from).collect()
    }
}

/// A key a shortcut can end in: a letter, a digit, or F1–F12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Letter(char),
    Digit(u8),
    Function(u8),
}

impl Key {
    fn name(self) -> String {
        match self {
            Key::Letter(letter) => letter.to_string(),
            Key::Digit(digit) => digit.to_string(),
            Key::Function(number) => format!("F{number}"),
        }
    }

    fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_uppercase();
        let mut chars = name.chars();
        match (chars.next(), chars.next()) {
            (Some(letter), None) if letter.is_ascii_alphabetic() => Some(Key::Letter(letter)),
            (Some(digit), None) if digit.is_ascii_digit() => Some(Key::Digit(digit as u8 - b'0')),
            _ => name
                .strip_prefix('F')
                .and_then(|number| number.parse::<u8>().ok())
                .filter(|number| (1..=12).contains(number))
                .map(Key::Function),
        }
    }
}

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

impl Chord {
    /// The form `config.toml` stores, such as `Ctrl+Alt+M`.
    pub fn spec(self) -> String {
        let mut parts = Vec::new();
        for (held, name) in [
            (self.mods.control, "Ctrl"),
            (self.mods.option, "Alt"),
            (self.mods.shift, "Shift"),
            (self.mods.command, "Cmd"),
        ] {
            if held {
                parts.push(name.to_string());
            }
        }
        parts.push(self.key.name());
        parts.join("+")
    }

    /// The form macOS shows, such as `⌃⌥M`.
    pub fn symbols(self) -> String {
        self.mods.symbols() + &self.key.name()
    }

    /// One legend per key, in macOS order: `⌃`, `⌥`, `M`.
    pub fn keys(self) -> Vec<String> {
        let mut keys = self.mods.keys();
        keys.push(self.key.name());
        keys
    }

    /// The character AppKit uses as a menu item's key equivalent: the
    /// lowercase letter or the digit, or for F1–F12 the private-use
    /// characters NSF1FunctionKey (U+F704) onwards. The modifiers go in the
    /// item's modifier mask.
    pub fn key_equivalent(self) -> String {
        match self.key {
            Key::Letter(letter) => letter.to_ascii_lowercase().to_string(),
            Key::Digit(digit) => digit.to_string(),
            Key::Function(number) => char::from_u32(0xF704 + u32::from(number) - 1)
                .map(String::from)
                .unwrap_or_default(),
        }
    }

    /// Read a stored spec. Accepts the modifier names the config has always
    /// allowed (`Ctrl`/`Control`, `Alt`/`Option`, `Cmd`/`Command`/`Super`).
    pub fn parse(spec: &str) -> Option<Self> {
        let mut parts: Vec<&str> = spec.split('+').collect();
        let key = Key::parse(parts.pop()?)?;
        let mut mods = Mods::default();
        for part in parts {
            match part.trim().to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => mods.control = true,
                "ALT" | "OPTION" => mods.option = true,
                "SHIFT" => mods.shift = true,
                "CMD" | "COMMAND" | "SUPER" => mods.command = true,
                _ => return None,
            }
        }
        Some(Chord { mods, key })
    }
}

/// How a stored spec reads in the interface: `⌃⌥M`, or the spec itself if it
/// does not parse.
pub fn display(spec: &str) -> String {
    Chord::parse(spec).map_or_else(|| spec.to_string(), Chord::symbols)
}

const ESCAPE: u16 = 0x35;
const DELETE: u16 = 0x33;
const FORWARD_DELETE: u16 = 0x75;

/// The key behind a macOS virtual key code, if a shortcut can use it.
pub fn key_for_code(code: u16) -> Option<Key> {
    const LETTERS: [(u16, char); 26] = [
        (0x00, 'A'),
        (0x0B, 'B'),
        (0x08, 'C'),
        (0x02, 'D'),
        (0x0E, 'E'),
        (0x03, 'F'),
        (0x05, 'G'),
        (0x04, 'H'),
        (0x22, 'I'),
        (0x26, 'J'),
        (0x28, 'K'),
        (0x25, 'L'),
        (0x2E, 'M'),
        (0x2D, 'N'),
        (0x1F, 'O'),
        (0x23, 'P'),
        (0x0C, 'Q'),
        (0x0F, 'R'),
        (0x01, 'S'),
        (0x11, 'T'),
        (0x20, 'U'),
        (0x09, 'V'),
        (0x0D, 'W'),
        (0x07, 'X'),
        (0x10, 'Y'),
        (0x06, 'Z'),
    ];
    const DIGITS: [(u16, u8); 10] = [
        (0x1D, 0),
        (0x12, 1),
        (0x13, 2),
        (0x14, 3),
        (0x15, 4),
        (0x17, 5),
        (0x16, 6),
        (0x1A, 7),
        (0x1C, 8),
        (0x19, 9),
    ];
    const FUNCTIONS: [(u16, u8); 12] = [
        (0x7A, 1),
        (0x78, 2),
        (0x63, 3),
        (0x76, 4),
        (0x60, 5),
        (0x61, 6),
        (0x62, 7),
        (0x64, 8),
        (0x65, 9),
        (0x6D, 10),
        (0x67, 11),
        (0x6F, 12),
    ];
    let letter = LETTERS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|&(_, l)| Key::Letter(l));
    let digit = || {
        DIGITS
            .iter()
            .find(|(c, _)| *c == code)
            .map(|&(_, d)| Key::Digit(d))
    };
    let function = || {
        FUNCTIONS
            .iter()
            .find(|(c, _)| *c == code)
            .map(|&(_, f)| Key::Function(f))
    };
    letter.or_else(digit).or_else(function)
}

pub const NEEDS_MODIFIER: &str = "Add ⌘, ⌃ or ⌥.";
pub const UNSUPPORTED_KEY: &str = "Use a letter, a digit or F1–F12.";

/// Input the app forwards to the recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// The recorder control was clicked.
    Click,
    /// The held modifiers changed.
    Modifiers(Mods),
    /// A key went down (repeats are not forwarded).
    Key { code: u16, mods: Mods },
    /// The window lost focus while listening.
    FocusLost,
}

/// What the app must do after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The input was not for the recorder: let AppKit handle it.
    Pass,
    /// The recorder used the input; redraw it.
    Consumed,
    /// Listening started: hold the global shortcut off so its keys reach the
    /// recorder, and route key presses here.
    Listen,
    /// Listening ended without a change: register the shortcut again.
    Stop,
    /// Save and register this shortcut (None removes it), then call
    /// `accepted` or `refused`.
    Propose(Option<Chord>),
}

/// What the recorder control shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// The shortcut, or the modifiers `held` while listening.
    Keys { legends: Vec<String>, held: bool },
    /// Listening, with nothing held yet.
    Listening,
    /// No shortcut.
    Empty,
}

/// The recorder: idle, or listening for a new chord with the modifiers held
/// so far and why the last chord was refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Recorder {
    #[default]
    Idle,
    Listening {
        held: Mods,
        message: Option<String>,
    },
}

impl Recorder {
    pub fn is_listening(&self) -> bool {
        matches!(self, Recorder::Listening { .. })
    }

    /// Why the last chord was refused, while listening.
    pub fn message(&self) -> Option<&str> {
        match self {
            Recorder::Listening { message, .. } => message.as_deref(),
            Recorder::Idle => None,
        }
    }

    pub fn face(&self, current: Option<&str>) -> Face {
        match self {
            Recorder::Listening { held, .. } if held.any() => Face::Keys {
                legends: held.keys(),
                held: true,
            },
            Recorder::Listening { .. } => Face::Listening,
            Recorder::Idle => {
                current
                    .and_then(Chord::parse)
                    .map_or(Face::Empty, |chord| Face::Keys {
                        legends: chord.keys(),
                        held: false,
                    })
            }
        }
    }

    /// What VoiceOver reads for the control: the current shortcut, or what listening shows.
    pub fn title(&self, current: Option<&str>) -> String {
        match self {
            Recorder::Listening { held, .. } if held.any() => format!("{}…", held.symbols()),
            Recorder::Listening { .. } => "Press Shortcut…".to_string(),
            Recorder::Idle => current.map_or_else(|| "Record Shortcut".to_string(), display),
        }
    }

    pub fn step(&mut self, input: Input) -> Effect {
        match (&mut *self, input) {
            (Recorder::Idle, Input::Click) => {
                *self = Recorder::Listening {
                    held: Mods::default(),
                    message: None,
                };
                Effect::Listen
            }
            (Recorder::Idle, _) => Effect::Pass,
            (Recorder::Listening { .. }, Input::Click | Input::FocusLost) => {
                *self = Recorder::Idle;
                Effect::Stop
            }
            (Recorder::Listening { held, message }, Input::Modifiers(mods)) => {
                // Pressing another modifier starts a new chord: the refusal goes.
                let added = (mods.control && !held.control)
                    || (mods.option && !held.option)
                    || (mods.shift && !held.shift)
                    || (mods.command && !held.command);
                if added {
                    *message = None;
                }
                *held = mods;
                Effect::Consumed
            }
            (Recorder::Listening { message, .. }, Input::Key { code, mods }) => {
                if !mods.any() && code == ESCAPE {
                    *self = Recorder::Idle;
                    return Effect::Stop;
                }
                if !mods.any() && (code == DELETE || code == FORWARD_DELETE) {
                    return Effect::Propose(None);
                }
                let Some(key) = key_for_code(code) else {
                    *message = Some(UNSUPPORTED_KEY.to_string());
                    return Effect::Consumed;
                };
                if !mods.guards_typing() {
                    *message = Some(NEEDS_MODIFIER.to_string());
                    return Effect::Consumed;
                }
                Effect::Propose(Some(Chord { mods, key }))
            }
        }
    }

    /// The proposed shortcut was saved and registered.
    pub fn accepted(&mut self) {
        *self = Recorder::Idle;
    }

    /// The proposed shortcut could not be registered: keep listening and say why.
    pub fn refused(&mut self, why: String) {
        if let Recorder::Listening { message, .. } = self {
            *message = Some(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u16 = 0x2E;
    const CTRL_ALT: Mods = Mods {
        control: true,
        option: true,
        shift: false,
        command: false,
    };

    #[test]
    fn specs_round_trip_and_match_hotkey_syntax() {
        let chord = Chord {
            mods: CTRL_ALT,
            key: Key::Letter('M'),
        };
        assert_eq!(chord.spec(), "Ctrl+Alt+M");
        assert_eq!(chord.symbols(), "⌃⌥M");
        assert_eq!(Chord::parse("ctrl+option+m"), Some(chord));
        assert_eq!(display("Cmd+Shift+F12"), "⇧⌘F12");
        assert_eq!(Chord::parse("Ctrl+Hyper+M"), None);
        assert_eq!(Chord::parse("Ctrl+F13"), None);
        assert_eq!(display("nonsense"), "nonsense");
    }

    #[test]
    fn menu_key_equivalents() {
        let chord = |spec| Chord::parse(spec).unwrap().key_equivalent();
        assert_eq!(chord("Ctrl+Alt+M"), "m");
        assert_eq!(chord("Cmd+Shift+5"), "5");
        assert_eq!(chord("Ctrl+F1"), "\u{F704}");
        assert_eq!(chord("Ctrl+F12"), "\u{F70F}");
    }

    #[test]
    fn maps_physical_keys() {
        assert_eq!(key_for_code(M), Some(Key::Letter('M')));
        assert_eq!(key_for_code(0x1D), Some(Key::Digit(0)));
        assert_eq!(key_for_code(0x6F), Some(Key::Function(12)));
        assert_eq!(key_for_code(0x31), None); // Space
        let letters = (0..=0x7F).filter_map(key_for_code).count();
        assert_eq!(letters, 26 + 10 + 12);
    }

    #[test]
    fn records_a_chord_and_returns_to_idle_once_accepted() {
        let mut recorder = Recorder::default();
        assert_eq!(
            recorder.step(Input::Key {
                code: M,
                mods: CTRL_ALT
            }),
            Effect::Pass
        );
        assert_eq!(recorder.step(Input::Click), Effect::Listen);
        assert_eq!(recorder.title(Some("Ctrl+Alt+M")), "Press Shortcut…");
        recorder.step(Input::Modifiers(CTRL_ALT));
        assert_eq!(recorder.title(None), "⌃⌥…");
        let proposal = recorder.step(Input::Key {
            code: M,
            mods: CTRL_ALT,
        });
        assert_eq!(
            proposal,
            Effect::Propose(Some(Chord {
                mods: CTRL_ALT,
                key: Key::Letter('M')
            }))
        );
        recorder.accepted();
        assert_eq!(recorder, Recorder::Idle);
        assert_eq!(recorder.title(Some("Ctrl+Alt+M")), "⌃⌥M");
    }

    #[test]
    fn shows_keys_held_while_listening() {
        let mut recorder = Recorder::default();
        let keys = |legends: &[&str], held| Face::Keys {
            legends: legends.iter().map(ToString::to_string).collect(),
            held,
        };
        assert_eq!(recorder.face(None), Face::Empty);
        assert_eq!(
            recorder.face(Some("Ctrl+Alt+F12")),
            keys(&["⌃", "⌥", "F12"], false)
        );
        recorder.step(Input::Click);
        assert_eq!(recorder.face(Some("Ctrl+Alt+M")), Face::Listening);
        recorder.step(Input::Modifiers(CTRL_ALT));
        assert_eq!(recorder.face(Some("Ctrl+Alt+M")), keys(&["⌃", "⌥"], true));
        recorder.step(Input::Modifiers(Mods::default()));
        assert_eq!(recorder.face(None), Face::Listening);
    }

    #[test]
    fn refuses_with_a_reason_and_keeps_listening() {
        let mut recorder = Recorder::default();
        recorder.step(Input::Click);
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert_eq!(
            recorder.step(Input::Key {
                code: M,
                mods: shift
            }),
            Effect::Consumed
        );
        assert_eq!(recorder.message(), Some(NEEDS_MODIFIER));
        assert_eq!(
            recorder.step(Input::Key {
                code: 0x31,
                mods: CTRL_ALT
            }),
            Effect::Consumed
        );
        assert_eq!(recorder.message(), Some(UNSUPPORTED_KEY));
        // A new modifier starts a new chord and clears the reason.
        recorder.step(Input::Modifiers(CTRL_ALT));
        assert_eq!(recorder.message(), None);
        // The app could not register it.
        recorder.step(Input::Key {
            code: M,
            mods: CTRL_ALT,
        });
        recorder.refused("⌃⌥M is already in use.".into());
        assert!(recorder.is_listening());
        assert_eq!(recorder.message(), Some("⌃⌥M is already in use."));
    }

    #[test]
    fn escape_cancels_delete_removes_and_losing_focus_stops() {
        let mut recorder = Recorder::default();
        recorder.step(Input::Click);
        assert_eq!(
            recorder.step(Input::Key {
                code: ESCAPE,
                mods: Mods::default()
            }),
            Effect::Stop
        );
        assert_eq!(recorder, Recorder::Idle);

        recorder.step(Input::Click);
        assert_eq!(
            recorder.step(Input::Key {
                code: DELETE,
                mods: Mods::default()
            }),
            Effect::Propose(None)
        );
        recorder.accepted();
        assert_eq!(recorder.title(None), "Record Shortcut");

        recorder.step(Input::Click);
        assert_eq!(recorder.step(Input::FocusLost), Effect::Stop);
        assert_eq!(recorder.step(Input::FocusLost), Effect::Pass);
        // Clicking the control again while listening cancels too.
        recorder.step(Input::Click);
        assert_eq!(recorder.step(Input::Click), Effect::Stop);
    }
}
