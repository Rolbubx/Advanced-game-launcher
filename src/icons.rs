//! Glyphs of the bundled Lucide icon font (ISC: assets/icons/LICENSE.txt).

pub const ALL_GAMES: char = '\u{e0ff}';
pub const FAVORITES: char = '\u{e0f2}';
pub const RECENT: char = '\u{e087}';
pub const HIDDEN: char = '\u{e0bb}';
pub const STATS: char = '\u{e2a3}';
pub const ACHIEVEMENTS: char = '\u{e373}';
pub const SETTINGS: char = '\u{e154}';
pub const SEARCH: char = '\u{e151}';
pub const ADD: char = '\u{e13d}';
pub const IMPORT: char = '\u{e0b2}';
pub const EDIT: char = '\u{e1f9}';
pub const DELETE: char = '\u{e18e}';

/// Icons a library can wear. The name is what gets stored, so never rename one.
pub const LIBRARY: [(&str, char); 30] = [
    ("gamepad-2", '\u{e0df}'),
    ("joystick", '\u{e355}'),
    ("swords", '\u{e2b4}'),
    ("shield", '\u{e158}'),
    ("crosshair", '\u{e0ac}'),
    ("target", '\u{e180}'),
    ("car", '\u{e1d5}'),
    ("bike", '\u{e1d2}'),
    ("plane", '\u{e1de}'),
    ("rocket", '\u{e286}'),
    ("trophy", '\u{e373}'),
    ("crown", '\u{e1d6}'),
    ("castle", '\u{e3e0}'),
    ("ghost", '\u{e20e}'),
    ("skull", '\u{e221}'),
    ("puzzle", '\u{e29c}'),
    ("dice-5", '\u{e28b}'),
    ("brain", '\u{e3c6}'),
    ("flame", '\u{e0d2}'),
    ("zap", '\u{e1b4}'),
    ("star", '\u{e176}'),
    ("gem", '\u{e242}'),
    ("mountain", '\u{e231}'),
    ("globe", '\u{e0e8}'),
    ("users", '\u{e1a4}'),
    ("bot", '\u{e1bb}'),
    ("music", '\u{e122}'),
    ("coffee", '\u{e096}'),
    ("folder", '\u{e0d7}'),
    ("box", '\u{e061}'),
];

/// The glyph for a stored name; a folder for names this version does not know.
pub fn library(name: &str) -> char {
    let found = LIBRARY.iter().find(|icon| icon.0 == name);
    found.map_or('\u{e0d7}', |icon| icon.1)
}
