use super::*;

/// Widens `reads` one after the other, each in a buffer with just enough room.
fn widen(reads: &[&[u8]]) -> Vec<u8> {
    let mut widener = EmojiWidener::new();
    let mut out = Vec::new();
    for read in reads {
        let mut buf = vec![0u8; read.len() * 2 + 2];
        assert!(read.len() <= EmojiWidener::read_limit(buf.len()));
        buf[..read.len()].copy_from_slice(read);
        let len = widener.widen_in_place(&mut buf, read.len());
        out.extend_from_slice(&buf[..len]);
    }
    out
}

fn widen_text(text: &str) -> String {
    String::from_utf8(widen(&[text.as_bytes()])).unwrap()
}

#[test]
fn a_selector_after_a_narrow_emoji_gets_a_space() {
    assert_eq!(
        widen_text("\u{2699}\u{FE0F}Partly|"),
        "\u{2699}\u{FE0F} Partly|"
    );
    assert_eq!(
        widen_text("a\u{2600}\u{FE0F}b\u{2764}\u{FE0F}c"),
        "a\u{2600}\u{FE0F} b\u{2764}\u{FE0F} c"
    );
}

#[test]
fn wide_emoji_plain_text_and_text_presentation_are_unchanged() {
    for text in [
        "\u{2705}\u{FE0F} done",
        "\u{2705} done",
        "\u{2699} gear",
        "\u{2699}\u{FE0E} gear",
        "a\u{FE0F}b",
        "\u{FE0F} at the start",
        "\u{3042}\u{FE0F}",
    ] {
        assert_eq!(widen_text(text), text);
    }
}

#[test]
fn a_selector_after_a_control_or_escape_sequence_is_unchanged() {
    for text in ["\u{2699}\r\u{FE0F}", "\u{2699}\x1b[31m\u{FE0F}"] {
        assert_eq!(widen_text(text), text);
    }
}

#[test]
fn escape_sequence_strings_are_left_alone() {
    for text in [
        "\x1b]0;\u{2699}\u{FE0F} title\x07",
        "\x1b]8;;https://x\x1b\\\u{2699}\x1b]8;;\x1b\\",
        "\x1bP\u{2699}\u{FE0F}\x1b\\",
    ] {
        assert_eq!(widen_text(text), text);
    }
    assert_eq!(
        widen_text("\x1b]0;t\x07\u{2699}\u{FE0F}x"),
        "\x1b]0;t\x07\u{2699}\u{FE0F} x"
    );
}

#[test]
fn a_sequence_split_over_reads_is_still_found() {
    let bytes = "\u{2699}\u{FE0F}x".as_bytes();
    for split in 1..bytes.len() {
        let (first, second) = bytes.split_at(split);
        assert_eq!(
            widen(&[first, second]),
            "\u{2699}\u{FE0F} x".as_bytes(),
            "split at {split}"
        );
    }
}

#[test]
fn many_selectors_fit_the_room_the_read_limit_leaves() {
    let text = "\u{2699}\u{FE0F}".repeat(50);
    let bytes = text.as_bytes();
    let mut buf = vec![0u8; 64];
    let mut widener = EmojiWidener::new();
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let take = EmojiWidener::read_limit(buf.len()).min(rest.len());
        buf[..take].copy_from_slice(&rest[..take]);
        let len = widener.widen_in_place(&mut buf, take);
        out.extend_from_slice(&buf[..len]);
        rest = &rest[take..];
    }
    assert_eq!(out, "\u{2699}\u{FE0F} ".repeat(50).as_bytes());
    // A selector's last byte alone, its start read earlier, still has room.
    assert_eq!(EmojiWidener::read_limit(2), 0);
    assert_eq!(EmojiWidener::read_limit(5), 3);
}
