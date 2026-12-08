//! Making room for emoji that a variation selector widens.
//!
//! A character with both a text and an emoji form (`⚙` U+2699, `☀` U+2600, `❤` U+2764) is
//! one column wide, but followed by VARIATION SELECTOR-16 (U+FE0F) it is shown as an emoji, two
//! columns wide: Claude Code and Windows' ConPTY place what follows two columns further.
//! `alacritty_terminal` keeps the character one column wide and the selector as a zero-width
//! extra, so everything after it on the line lands one column short: borders shift, and a line
//! ConPTY relies on wrapping at the edge wraps one character late, which leaves stray
//! characters behind.
//!
//! [`EmojiWidener`] adds a space after such a selector in the program's output, before the
//! terminal parses it, so the next character lands where the program expects; the emoji glyph,
//! drawn wider than its cell, covers that space. Escape sequences (a title, a hyperlink) are left
//! as they are. It keeps its state across reads, so a sequence split over two reads is still
//! found.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// CAN and SUB abort an escape sequence.
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const VARIATION_SELECTOR_16: char = '\u{FE0F}';
/// What makes up the selector's second column.
const PADDING: u8 = b' ';
/// The most bytes one widened selector takes: its own 3 UTF-8 bytes, one of which may have come
/// in an earlier read. Each needs one byte of room.
const SELECTOR_BYTES: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Csi,
    /// OSC, DCS, SOS, PM or APC: ends with ST (or BEL).
    Text,
    /// ESC inside a string: `\` ends it (ST), anything else starts a new escape.
    TextEscape,
}

/// Finds the variation selectors that widen the character before them, across reads.
#[derive(Debug, Default)]
pub struct EmojiWidener {
    state: State,
    /// The last character printed, while a selector after it would still apply to it.
    previous: Option<char>,
    utf8: [u8; 4],
    utf8_len: usize,
    utf8_need: usize,
}

impl EmojiWidener {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many bytes a read into a buffer of `room` bytes may take so that
    /// [`EmojiWidener::widen_in_place`] has room for every space it adds.
    pub fn read_limit(room: usize) -> usize {
        // n bytes hold at most 1 + (n - 1) / 3 selector ends (the first may have begun in the
        // previous read): n + 1 + (n - 1) / 3 <= room when n <= 3 (room - 1) / 4.
        room.saturating_sub(1) * SELECTOR_BYTES / (SELECTOR_BYTES + 1)
    }

    /// Scans `buf[..len]`, the bytes just read, and adds a space after each widening selector,
    /// shifting the rest; returns the new length. `len` must be at most
    /// [`EmojiWidener::read_limit`] of `buf.len()`.
    pub fn widen_in_place(&mut self, buf: &mut [u8], len: usize) -> usize {
        let mut ends = Vec::new();
        for (index, &byte) in buf[..len].iter().enumerate() {
            if self.advance(byte) {
                ends.push(index + 1);
            }
        }
        let widened = len + ends.len();
        let mut end = len;
        for (shift, &at) in ends.iter().enumerate().rev() {
            let shift = shift + 1;
            buf.copy_within(at..end, at + shift);
            buf[at + shift - 1] = PADDING;
            end = at;
        }
        widened
    }

    /// Takes one byte; true when it ends a selector that widens the character before it.
    fn advance(&mut self, byte: u8) -> bool {
        match self.state {
            State::Ground => self.ground(byte),
            State::Escape => {
                self.escape(byte);
                false
            }
            State::Csi => {
                if (0x40..=0x7e).contains(&byte) || byte == CAN || byte == SUB {
                    self.state = State::Ground;
                } else if byte == ESC {
                    self.state = State::Escape;
                }
                false
            }
            State::Text => {
                self.state = match byte {
                    BEL | CAN | SUB => State::Ground,
                    ESC => State::TextEscape,
                    _ => State::Text,
                };
                false
            }
            State::TextEscape => {
                if byte == b'\\' {
                    self.state = State::Ground;
                } else {
                    self.escape(byte);
                }
                false
            }
        }
    }

    fn escape(&mut self, byte: u8) {
        self.state = match byte {
            b'[' => State::Csi,
            b']' | b'P' | b'X' | b'^' | b'_' => State::Text,
            ESC | 0x20..=0x2f => State::Escape,
            _ => State::Ground,
        };
    }

    fn ground(&mut self, byte: u8) -> bool {
        if self.utf8_need > 0 {
            if byte & 0xc0 == 0x80 {
                self.utf8[self.utf8_len] = byte;
                self.utf8_len += 1;
                if self.utf8_len < self.utf8_need {
                    return false;
                }
                self.utf8_need = 0;
                return std::str::from_utf8(&self.utf8[..self.utf8_len])
                    .ok()
                    .and_then(|text| text.chars().next())
                    .is_some_and(|character| self.print(character));
            }
            self.utf8_need = 0;
        }
        match byte {
            ESC => {
                self.previous = None;
                self.state = State::Escape;
            }
            0x20..=0x7e => self.previous = Some(char::from(byte)),
            0xc2..=0xf4 => {
                self.utf8[0] = byte;
                self.utf8_len = 1;
                self.utf8_need = match byte {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    _ => 4,
                };
            }
            // Controls and invalid bytes.
            _ => self.previous = None,
        }
        false
    }

    fn print(&mut self, character: char) -> bool {
        if character == VARIATION_SELECTOR_16 {
            return self.previous.take().is_some_and(widened_by_selector);
        }
        // Other zero-width characters join the one before, as the terminal does.
        if character.width() != Some(0) {
            self.previous = Some(character);
        }
        false
    }
}

/// Whether `character` is one column wide alone and two with VS16 after it.
fn widened_by_selector(character: char) -> bool {
    if character.width() != Some(1) {
        return false;
    }
    let mut pair = [0u8; 8];
    let len = character.encode_utf8(&mut pair).len();
    let len = len + VARIATION_SELECTOR_16.encode_utf8(&mut pair[len..]).len();
    std::str::from_utf8(&pair[..len]).is_ok_and(|text| text.width() == 2)
}

#[cfg(test)]
mod tests;
