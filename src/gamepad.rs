//! Moving around with the keyboard or a controller.

use std::sync::mpsc::Receiver;

use eframe::egui::{self, Key};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    /// Enter, or A: open the selected game, or play the open one.
    Confirm,
    /// Escape, or B.
    Back,
    /// Space, or X: play without opening.
    Play,
    /// F, or Y.
    Favorite,
    /// Page Up and Page Down, or the shoulder buttons.
    PreviousView,
    NextView,
}

/// Keys pressed this frame, unless a text field or dialog wants them.
pub fn keys(ctx: &egui::Context) -> Vec<Nav> {
    ctx.input(|i| {
        [
            (Key::ArrowLeft, Nav::Left),
            (Key::ArrowRight, Nav::Right),
            (Key::ArrowUp, Nav::Up),
            (Key::ArrowDown, Nav::Down),
            (Key::Enter, Nav::Confirm),
            (Key::Escape, Nav::Back),
            (Key::Space, Nav::Play),
            (Key::F, Nav::Favorite),
            (Key::PageUp, Nav::PreviousView),
            (Key::PageDown, Nav::NextView),
        ]
        .into_iter()
        .filter(|(key, _)| i.key_pressed(*key))
        .map(|(_, nav)| nav)
        .collect()
    })
}

/// Controller input, read on its own thread.
#[cfg(windows)]
pub fn listen(ctx: egui::Context) -> Option<Receiver<Nav>> {
    use gilrs::{Axis, Button, EventType, Gilrs};

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok(mut gilrs) = Gilrs::new() else {
            return;
        };
        // Which way each stick axis is pushed, so that one push is one step.
        let mut pushed = [0_i8; 2];
        loop {
            let Some(event) = gilrs.next_event_blocking(None) else {
                continue;
            };
            let nav = match event.event {
                EventType::ButtonPressed(button, _) => match button {
                    Button::DPadLeft => Some(Nav::Left),
                    Button::DPadRight => Some(Nav::Right),
                    Button::DPadUp => Some(Nav::Up),
                    Button::DPadDown => Some(Nav::Down),
                    Button::South => Some(Nav::Confirm),
                    Button::East => Some(Nav::Back),
                    Button::West => Some(Nav::Play),
                    Button::North => Some(Nav::Favorite),
                    Button::LeftTrigger => Some(Nav::PreviousView),
                    Button::RightTrigger => Some(Nav::NextView),
                    _ => None,
                },
                EventType::AxisChanged(axis, value, _) => {
                    let (slot, low, high) = match axis {
                        Axis::LeftStickX => (0, Nav::Left, Nav::Right),
                        Axis::LeftStickY => (1, Nav::Down, Nav::Up),
                        _ => continue,
                    };
                    let now = match value {
                        v if v > 0.6 => 1,
                        v if v < -0.6 => -1,
                        v if v.abs() < 0.3 => 0,
                        _ => pushed[slot],
                    };
                    let moved = now != pushed[slot];
                    pushed[slot] = now;
                    match now {
                        1 if moved => Some(high),
                        -1 if moved => Some(low),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(nav) = nav {
                if tx.send(nav).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    });
    Some(rx)
}

#[cfg(not(windows))]
pub fn listen(_ctx: egui::Context) -> Option<Receiver<Nav>> {
    None
}

/// The index reached from `current` in a grid of `count` items.
pub fn step(current: Option<usize>, nav: Nav, columns: usize, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let Some(at) = current else {
        return Some(0);
    };
    let last = count - 1;
    Some(match nav {
        Nav::Left => at.saturating_sub(1),
        Nav::Right => (at + 1).min(last),
        Nav::Up => at.checked_sub(columns).unwrap_or(at),
        // From a full row onto a shorter last one, land on its end.
        Nav::Down if at / columns < last / columns => (at + columns).min(last),
        _ => at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_steps() {
        // Rows: 0 1 2 / 3 4 5 / 6
        let go = |at, nav| step(Some(at), nav, 3, 7).unwrap();
        assert_eq!(go(0, Nav::Left), 0);
        assert_eq!(go(2, Nav::Right), 3);
        assert_eq!(go(1, Nav::Up), 1);
        assert_eq!(go(5, Nav::Down), 6);
        assert_eq!(go(6, Nav::Down), 6);
        assert_eq!(go(6, Nav::Up), 3);
        assert_eq!(step(None, Nav::Down, 3, 7), Some(0));
        assert_eq!(step(Some(0), Nav::Down, 3, 0), None);
    }
}
