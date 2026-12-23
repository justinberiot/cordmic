//! How Settings moves: short springs without bounce. New things fade in; old
//! ones leave at once, because the pinned Rune can panic when the window
//! changes again while something is still fading out (the test
//! `survives_changes_at_any_moment` finds it). Rune drops the travel and scaling under Reduce Motion.
use rune::{El, Spring, SpringPair, Transition, col};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Layout and colour changes.
pub const SETTLE: Spring = Spring::new(0.2, 0.0);
/// New text fading in over the old one's place.
pub const SWAP: SpringPair = SpringPair::new(Spring::new(0.2, 0.0), Spring::NONE);
/// A sliding selection's leading edge runs ahead of its trailing one, so it
/// stretches toward the pick and settles whole.
const LEAD: Spring = Spring::new(0.11, 0.0);
const TRAIL: Spring = Spring::new(0.28, 0.0);
/// How far a pressed control dips, down quickly and back slower.
const PRESS_SCALE: f32 = 0.97;
const PRESS_DOWN: Spring = Spring::new(0.14, 0.0);
const PRESS_UP: Spring = Spring::new(0.22, 0.0);

pub fn slides(selection: El) -> El {
    selection.lead(LEAD, TRAIL)
}

pub fn dips(control: El) -> El {
    control
        .press_scale(PRESS_SCALE)
        .press_motion(PRESS_DOWN, PRESS_UP)
}

/// A slot whose `line` fades in when `content` changes.
pub fn swaps(content: &str, line: El) -> El {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    col().w_full().child(
        line.key(format!("line-{:x}", hasher.finish()))
            .transition(Transition::opacity().springs(SWAP)),
    )
}
