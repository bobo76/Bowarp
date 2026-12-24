//! The end of a terminal's output that its parser took but the terminal doesn't show yet: a
//! sequence or character received in part. A snapshot of the terminal misses it, so it is kept
//! here to send after the snapshot.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// Ends a device control string (8-bit C1 form).
const STRING_TERMINATOR: u8 = 0x9c;
/// The most bytes kept: a program may never end its sequence. Far longer than a link or a title.
const MAX_KEPT: usize = 1024 * 1024;
/// Starts an operating system command with no number, which terminals ignore.
const IGNORED_COMMAND: &[u8] = b"\x1b];";

/// Where `vte`'s parser is, as far as telling when a sequence ends needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    /// In a UTF-8 character: how many bytes it still misses.
    Character(u8),
    Escape,
    /// After `ESC` and an intermediate byte (a charset, say).
    EscapeIntermediate,
    Csi,
    Osc,
    Dcs,
    /// SOS, PM and APC strings.
    IgnoredString,
}

/// Follows the output and keeps its unfinished end.
#[derive(Debug, Default)]
pub(crate) struct Unfinished {
    state: State,
    bytes: Vec<u8>,
    /// The sequence is longer than `MAX_KEPT`: no more of it is kept.
    too_long: bool,
}

impl Unfinished {
    /// The bytes since the last finished sequence or character; of one longer than `MAX_KEPT`,
    /// enough for a parser to skip the rest.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Follow `output`, what the parser is fed next.
    pub fn feed(&mut self, output: &[u8]) {
        let mut rest = output;
        while !rest.is_empty() {
            if self.state == State::Ground {
                // Most output is plain text: skip to what may start something.
                let Some(start) = rest
                    .iter()
                    .position(|&byte| byte == ESC || !byte.is_ascii())
                else {
                    return;
                };
                rest = &rest[start..];
            }
            self.advance(rest[0]);
            rest = &rest[1..];
        }
    }

    fn advance(&mut self, byte: u8) {
        // An escape ends whatever came before it, a string included.
        if byte == ESC {
            self.clear();
            self.bytes.push(byte);
            self.state = State::Escape;
            return;
        }
        let next = self.next_state(byte);
        if next == State::Ground {
            self.clear();
        } else if !self.runs_at_once(byte) {
            self.keep(byte);
        }
        self.state = next;
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.too_long = false;
    }

    fn keep(&mut self, byte: u8) {
        if self.too_long {
            return;
        }
        if self.bytes.len() < MAX_KEPT {
            self.bytes.push(byte);
            return;
        }
        self.too_long = true;
        // With its middle missing, the command would set a wrong title or clipboard.
        if self.state == State::Osc {
            self.bytes = IGNORED_COMMAND.to_vec();
        }
    }

    /// A control character inside a sequence takes effect at once: it is not part of it.
    fn runs_at_once(&self, byte: u8) -> bool {
        let sequence = matches!(
            self.state,
            State::Escape | State::EscapeIntermediate | State::Csi
        );
        sequence && byte.is_ascii_control()
    }

    fn next_state(&self, byte: u8) -> State {
        // CAN and SUB cancel anything.
        if matches!(byte, 0x18 | 0x1a) {
            return State::Ground;
        }
        match (self.state, byte) {
            (State::Character(1), 0x80..=0xbf) => State::Ground,
            (State::Character(missing), 0x80..=0xbf) => State::Character(missing - 1),
            // The character before was broken: this byte stands on its own.
            (State::Ground | State::Character(_), _) => character_start(byte),
            (State::Escape, b'[') => State::Csi,
            (State::Escape, b']') => State::Osc,
            (State::Escape, b'P') => State::Dcs,
            (State::Escape, b'X' | b'^' | b'_') => State::IgnoredString,
            (State::Escape | State::EscapeIntermediate, 0x20..=0x2f) => State::EscapeIntermediate,
            (State::Escape | State::EscapeIntermediate, 0x30..=0x7e) => State::Ground,
            (State::Csi, 0x40..=0x7e) => State::Ground,
            (State::Osc, BEL) | (State::Dcs, STRING_TERMINATOR) => State::Ground,
            (state, _) => state,
        }
    }
}

/// The state after `byte` outside any sequence.
fn character_start(byte: u8) -> State {
    match byte {
        0xc2..=0xdf => State::Character(1),
        0xe0..=0xef => State::Character(2),
        0xf0..=0xf4 => State::Character(3),
        _ => State::Ground,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unfinished(output: &[u8]) -> Vec<u8> {
        let mut whole = Unfinished::default();
        whole.feed(output);
        let mut split = Unfinished::default();
        for byte in output {
            split.feed(&[*byte]);
        }
        assert_eq!(whole.bytes(), split.bytes(), "the same however it arrives");
        whole.bytes().to_vec()
    }

    #[test]
    fn finished_output_leaves_nothing() {
        for output in [
            &b"plain\r\n"[..],
            b"\x1b[1;31mred\x1b[0m",
            b"\x1b]0;title\x07",
            b"\x1b]0;title\x1b\\",
            b"\x1bPq#1\x1b\\",
            b"\x1b(B\x1b7",
            b"\x1b[12\x18",
            "caf\u{e9} \u{754c} \u{1f600}".as_bytes(),
            b"\xff\x80",
        ] {
            assert!(unfinished(output).is_empty(), "{output:?}");
        }
    }

    #[test]
    fn an_unfinished_end_is_kept_from_its_start() {
        for (output, end) in [
            (&b"text\x1b"[..], &b"\x1b"[..]),
            (b"\x1b[0mx\x1b[38;5", b"\x1b[38;5"),
            (b"\x1b]8;;https://a", b"\x1b]8;;https://a"),
            // The title is set by then: only the end of its terminator is missing.
            (b"\x1b]0;title\x1b", b"\x1b"),
            (b"\x1b(", b"\x1b("),
            (b"\x1b_note", b"\x1b_note"),
            (b"a\xf0\x9f\x98", b"\xf0\x9f\x98"),
            // The line feed already moved the cursor.
            (b"\x1b[3\n1", b"\x1b[31"),
        ] {
            assert_eq!(unfinished(output), end, "{output:?}");
        }
    }

    #[test]
    fn a_sequence_that_never_ends_is_kept_up_to_a_limit() {
        let endless = |start: &[u8]| [start, &vec![b'a'; MAX_KEPT + 10]].concat();
        for start in [&b"\x1b_"[..], b"\x1bPq"] {
            let output = endless(start);
            assert_eq!(unfinished(&output), output[..MAX_KEPT]);
        }
        let command = endless(b"\x1b]52;c;");
        assert_eq!(unfinished(&command), IGNORED_COMMAND);
        // What comes after it is kept again.
        let next = [&command[..], b"\x07\x1b]0;ti"].concat();
        assert_eq!(unfinished(&next), b"\x1b]0;ti");
    }
}
