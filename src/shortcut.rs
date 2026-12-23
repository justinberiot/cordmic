//! Shortcuts as Cordmic stores them (`Ctrl+Alt+M`) and shows them (`⌃⌥M`), and
//! which ones it accepts. Keys are physical (US layout), as Carbon registers
//! them, so a shortcut fires from the same keys whatever the keyboard layout.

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
    pub fn keys(self) -> Vec<String> {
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

    /// Read a spec, or say why Cordmic doesn't accept it. Takes the modifier
    /// names the config has always allowed (`Ctrl`/`Control`, `Alt`/`Option`,
    /// `Cmd`/`Command`/`Super`, `CmdOrCtrl` and its variants).
    pub fn parse(spec: &str) -> Result<Self, &'static str> {
        let mut parts: Vec<&str> = spec.split('+').collect();
        let key = parts.pop().and_then(Key::parse).ok_or(UNSUPPORTED_KEY)?;
        let mut mods = Mods::default();
        for part in parts {
            match part.trim().to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => mods.control = true,
                "ALT" | "OPTION" => mods.option = true,
                "SHIFT" => mods.shift = true,
                "CMD" | "COMMAND" | "SUPER" | "CMDORCTRL" | "CMDORCONTROL" | "COMMANDORCTRL"
                | "COMMANDORCONTROL" => mods.command = true,
                _ => return Err(UNSUPPORTED_KEY),
            }
        }
        if !mods.guards_typing() {
            return Err(NEEDS_MODIFIER);
        }
        Ok(Chord { mods, key })
    }
}

/// How a stored spec reads in the interface: `⌃⌥M`, or the spec itself if it
/// does not parse.
pub fn display(spec: &str) -> String {
    Chord::parse(spec).map_or_else(|_| spec.to_string(), Chord::symbols)
}

pub const NEEDS_MODIFIER: &str = "Add ⌘, ⌃ or ⌥.";
pub const UNSUPPORTED_KEY: &str = "Use a letter, a digit or F1–F12.";

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL_ALT: Mods = Mods {
        control: true,
        option: true,
        shift: false,
        command: false,
    };

    #[test]
    fn specs_round_trip() {
        let chord = Chord {
            mods: CTRL_ALT,
            key: Key::Letter('M'),
        };
        assert_eq!(chord.spec(), "Ctrl+Alt+M");
        assert_eq!(chord.symbols(), "⌃⌥M");
        assert_eq!(chord.keys(), ["⌃", "⌥", "M"]);
        assert_eq!(Chord::parse("ctrl+option+m"), Ok(chord));
        assert_eq!(display("Cmd+Shift+F12"), "⇧⌘F12");
        assert_eq!(display("CmdOrCtrl+M"), "⌘M");
        assert_eq!(display("nonsense"), "nonsense");
    }

    #[test]
    fn accepts_only_ordinary_modified_keys() {
        for (invalid, why) in [
            ("M", NEEDS_MODIFIER),
            ("Shift+M", NEEDS_MODIFIER),
            ("F5", NEEDS_MODIFIER),
            ("Ctrl", UNSUPPORTED_KEY),
            ("Ctrl+MediaPlayPause", UNSUPPORTED_KEY),
            ("Ctrl+F13", UNSUPPORTED_KEY),
            ("Ctrl+Hyper+M", UNSUPPORTED_KEY),
            ("Ctrl+Alt+", UNSUPPORTED_KEY),
        ] {
            assert_eq!(Chord::parse(invalid), Err(why), "{invalid}");
        }
    }
}
