use super::*;
use term_core::alacritty_terminal::event::VoidListener;
use term_core::alacritty_terminal::index::{Column, Point as GridPoint, Side};
use term_core::alacritty_terminal::selection::{Selection, SelectionType};
use term_core::alacritty_terminal::term::{Config, Term};
use term_core::alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
use term_core::dim;

fn searchable_term(text: &str) -> (Term<VoidListener>, TerminalSearch) {
    let mut term = Term::new(Config::default(), &TermDimensions::new(30, 3), VoidListener);
    Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
    let mut search = TerminalSearch::default();
    search.set_query("one").unwrap();
    search.refresh(&mut term);
    (term, search)
}

#[test]
fn search_paints_all_matches_and_distinguishes_the_active_match() {
    let (mut term, mut search) = searchable_term("one one");
    let palette = Palette::default();
    let painted = snapshot(
        term.renderable_content(),
        &palette,
        CursorDisplay::Unfocused,
        &search,
    );
    let colors: Vec<_> = painted
        .backgrounds
        .iter()
        .map(|rect| (rect.span.column, rect.span.cells, rect.color))
        .collect();
    assert_eq!(
        colors,
        [
            (0, 3, Palette::default().active_search),
            (4, 3, Palette::default().search)
        ]
    );
    search.step(workspace_model::layout::Direction::Down);
    search.refresh(&mut term);
    let painted = snapshot(
        term.renderable_content(),
        &palette,
        CursorDisplay::Unfocused,
        &search,
    );
    let colors: Vec<_> = painted
        .backgrounds
        .iter()
        .map(|rect| (rect.span.column, rect.span.cells, rect.color))
        .collect();
    assert_eq!(
        colors,
        [
            (0, 3, Palette::default().search),
            (4, 3, Palette::default().active_search)
        ]
    );
    let painted = snapshot(
        term.renderable_content(),
        &palette,
        CursorDisplay::Unfocused,
        &TerminalSearch::default(),
    );
    assert!(painted.backgrounds.0.is_empty());
}

#[test]
fn selection_takes_precedence_over_search_highlights() {
    let (mut term, search) = searchable_term("one one");
    let mut selection = Selection::new(
        SelectionType::Simple,
        GridPoint::new(0.into(), Column(0)),
        Side::Left,
    );
    selection.update(GridPoint::new(0.into(), Column(2)), Side::Right);
    term.selection = Some(selection);
    let painted = snapshot(
        term.renderable_content(),
        &Palette::default(),
        CursorDisplay::Unfocused,
        &search,
    );
    assert_eq!(painted.backgrounds.0[0].color, Palette::default().selection);
    assert_eq!(painted.backgrounds.0[1].color, Palette::default().search);
}

#[test]
fn an_exited_grid_shows_no_cursor() {
    let (term, search) = searchable_term("$ ");
    let palette = Palette::default();
    let running = snapshot(
        term.renderable_content(),
        &palette,
        CursorDisplay::Focused,
        &search,
    );
    assert!(running.cursor.is_some());
    let exited = snapshot(
        term.renderable_content(),
        &palette,
        CursorDisplay::Hidden,
        &search,
    );
    assert!(exited.cursor.is_none());
}

#[test]
fn search_does_not_reveal_hidden_text() {
    let (term, search) = searchable_term("\x1b[8mone\x1b[0m");
    let painted = snapshot(
        term.renderable_content(),
        &Palette::default(),
        CursorDisplay::Unfocused,
        &search,
    );
    let matched = &painted.batches[0];
    assert_eq!(matched.text.trim_end(), "one");
    assert_eq!(matched.style.foreground, Palette::default().active_search);
}

const RED: Rgb = Rgb {
    r: 0xff,
    g: 0,
    b: 0,
};
const BLUE: Rgb = Rgb {
    r: 0,
    g: 0,
    b: 0xff,
};

fn plain(foreground: Rgb) -> CellStyle {
    CellStyle {
        foreground,
        flags: Flags::empty(),
    }
}

fn underlined(foreground: Rgb) -> CellStyle {
    CellStyle {
        flags: Flags::UNDERLINE,
        ..plain(foreground)
    }
}

/// Push single-width cells on line 0 starting at column 0.
fn push_line(cells: &[(char, CellStyle)]) -> Vec<TextBatch> {
    let mut batches = Vec::new();
    for (column, &(character, style)) in cells.iter().enumerate() {
        push_cell(
            &mut batches,
            CellSpan::new(0, column, 1),
            character,
            None,
            style,
        );
    }
    batches
}

/// `(column, cells, text)` of each batch.
fn layout(batches: &[TextBatch]) -> Vec<(usize, usize, &str)> {
    batches
        .iter()
        .map(|batch| (batch.span.column, batch.span.cells, batch.text.as_str()))
        .collect()
}

/// `(line, column, cells)` of each rect.
fn rects(backgrounds: &BackgroundRects) -> Vec<(usize, usize, usize)> {
    backgrounds
        .iter()
        .map(|rect| (rect.span.line, rect.span.column, rect.span.cells))
        .collect()
}

#[test]
fn adjacent_backgrounds_with_same_color_merge() {
    let mut backgrounds = BackgroundRects::default();
    backgrounds.push(CellSpan::new(0, 0, 1), RED);
    backgrounds.push(CellSpan::new(0, 1, 2), RED);
    backgrounds.push(CellSpan::new(0, 3, 1), RED);
    assert_eq!(rects(&backgrounds), [(0, 0, 4)]);
}

#[test]
fn background_color_change_starts_a_new_rect() {
    let mut backgrounds = BackgroundRects::default();
    backgrounds.push(CellSpan::new(0, 0, 1), RED);
    backgrounds.push(CellSpan::new(0, 1, 1), BLUE);
    assert_eq!(rects(&backgrounds), [(0, 0, 1), (0, 1, 1)]);
}

#[test]
fn background_gap_or_new_line_starts_a_new_rect() {
    let mut backgrounds = BackgroundRects::default();
    backgrounds.push(CellSpan::new(0, 0, 1), RED);
    backgrounds.push(CellSpan::new(0, 2, 1), RED);
    backgrounds.push(CellSpan::new(1, 3, 1), RED);
    assert_eq!(rects(&backgrounds), [(0, 0, 1), (0, 2, 1), (1, 3, 1)]);
}

#[test]
fn plain_cell_keeps_its_colors() {
    assert_eq!(
        cell_colors(&Palette::default(), Flags::empty(), RED, BLUE, false),
        (RED, BLUE)
    );
}

#[test]
fn dim_darkens_the_foreground() {
    assert_eq!(
        cell_colors(&Palette::default(), Flags::DIM, RED, BLUE, false),
        (dim(RED), BLUE)
    );
}

#[test]
fn inverse_swaps_after_dim() {
    assert_eq!(
        cell_colors(
            &Palette::default(),
            Flags::DIM | Flags::INVERSE,
            RED,
            BLUE,
            false
        ),
        (BLUE, dim(RED))
    );
}

#[test]
fn hidden_text_takes_the_background_color() {
    assert_eq!(
        cell_colors(&Palette::default(), Flags::HIDDEN, RED, BLUE, false),
        (BLUE, BLUE)
    );
    assert_eq!(
        cell_colors(
            &Palette::default(),
            Flags::HIDDEN | Flags::INVERSE,
            RED,
            BLUE,
            false
        ),
        (RED, RED)
    );
}

#[test]
fn selection_replaces_the_background() {
    assert_eq!(
        cell_colors(&Palette::default(), Flags::INVERSE, RED, BLUE, true),
        (BLUE, Palette::default().selection)
    );
}

#[test]
fn adjacent_ascii_with_same_style_merges() {
    let batches = push_line(&[('a', plain(RED)), ('b', plain(RED)), ('c', plain(RED))]);
    assert_eq!(layout(&batches), [(0, 3, "abc")]);
}

#[test]
fn style_change_starts_a_new_batch() {
    let batches = push_line(&[('a', plain(RED)), ('b', plain(BLUE))]);
    assert_eq!(layout(&batches), [(0, 1, "a"), (1, 1, "b")]);
}

#[test]
fn leading_undecorated_blanks_are_skipped() {
    let batches = push_line(&[(' ', plain(RED)), ('\t', plain(RED)), ('a', plain(RED))]);
    assert_eq!(layout(&batches), [(2, 1, "a")]);
}

#[test]
fn decorated_blank_starts_a_batch() {
    let batches = push_line(&[(' ', underlined(RED))]);
    assert_eq!(layout(&batches), [(0, 1, " ")]);
}

#[test]
fn blank_between_styles_joins_the_earlier_batch() {
    let batches = push_line(&[('a', plain(RED)), ('\t', plain(BLUE)), ('b', plain(BLUE))]);
    assert_eq!(layout(&batches), [(0, 2, "a "), (2, 1, "b")]);
}

#[test]
fn undecorated_blank_does_not_join_a_decorated_batch() {
    let batches = push_line(&[('a', underlined(RED)), (' ', plain(RED))]);
    assert_eq!(layout(&batches), [(0, 1, "a")]);
}

#[test]
fn gap_in_columns_starts_a_new_batch() {
    let mut batches = Vec::new();
    push_cell(&mut batches, CellSpan::new(0, 0, 1), 'a', None, plain(RED));
    push_cell(&mut batches, CellSpan::new(0, 2, 1), 'b', None, plain(RED));
    push_cell(&mut batches, CellSpan::new(1, 3, 1), 'c', None, plain(RED));
    assert_eq!(layout(&batches), [(0, 1, "a"), (2, 1, "b"), (3, 1, "c")]);
}

#[test]
fn wide_char_gets_its_own_batch() {
    let mut batches = Vec::new();
    push_cell(&mut batches, CellSpan::new(0, 0, 1), 'a', None, plain(RED));
    push_cell(&mut batches, CellSpan::new(0, 1, 2), '中', None, plain(RED));
    push_cell(&mut batches, CellSpan::new(0, 3, 1), 'b', None, plain(RED));
    assert_eq!(layout(&batches), [(0, 1, "a"), (1, 2, "中"), (3, 1, "b")]);
}

#[test]
fn ascii_with_combining_mark_does_not_merge() {
    let mut batches = Vec::new();
    push_cell(&mut batches, CellSpan::new(0, 0, 1), 'a', None, plain(RED));
    push_cell(
        &mut batches,
        CellSpan::new(0, 1, 1),
        'e',
        Some(&['\u{301}']),
        plain(RED),
    );
    push_cell(&mut batches, CellSpan::new(0, 2, 1), 'b', None, plain(RED));
    assert_eq!(
        layout(&batches),
        [(0, 1, "a"), (1, 1, "e\u{301}"), (2, 1, "b")]
    );
}

#[test]
fn ghost_text_is_cut_by_cell_width() {
    assert_eq!(fit_columns("status", 3), "sta");
    assert_eq!(fit_columns("\u{4f60}\u{597d}x", 3), "\u{4f60}");
    assert_eq!(fit_columns("\u{4f60}\u{597d}x", 5), "\u{4f60}\u{597d}x");
    assert_eq!(fit_columns("ab", 0), "");
}

fn painted(text: &str) -> GridSnapshot {
    let mut term = Term::new(Config::default(), &TermDimensions::new(30, 3), VoidListener);
    Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
    snapshot(
        term.renderable_content(),
        &Palette::default(),
        CursorDisplay::Focused,
        &TerminalSearch::default(),
    )
}

/// `(line, column, character)` of each box cell.
fn boxes(snapshot: &GridSnapshot) -> Vec<(usize, usize, char)> {
    snapshot
        .boxes
        .iter()
        .map(|cell| (cell.span.line, cell.span.column, cell.character))
        .collect()
}

#[test]
fn box_drawing_cells_are_painted_as_quads_and_leave_a_blank_in_the_text() {
    let painted = painted("a\u{2502}b\u{25A0}\r\n\u{2593}");
    assert_eq!(boxes(&painted), [(0, 1, '│'), (1, 0, '▓')]);
    assert_eq!(painted.boxes[0].color, Palette::default().foreground);
    assert_eq!(layout(&painted.batches)[..2], [(0, 3, "a b"), (3, 1, "■")]);
}

#[test]
fn a_box_cell_keeps_its_underline() {
    let painted = painted("\x1b[4m\u{2500}\x1b[0m");
    assert_eq!(boxes(&painted), [(0, 0, '─')]);
    assert_eq!(layout(&painted.batches), [(0, 1, " ")]);
    assert!(painted.batches[0].style.flags.contains(Flags::UNDERLINE));
}

#[test]
fn a_box_cell_with_a_combining_mark_stays_text() {
    let painted = painted("\u{2500}\u{301}");
    assert!(painted.boxes.is_empty());
    assert_eq!(painted.batches[0].text, "\u{2500}\u{301}");
}

#[test]
fn a_box_cell_under_the_block_cursor_takes_the_cursor_text_color() {
    let painted = painted("\u{2502}\x1b[D");
    assert_eq!(painted.boxes[0].color, painted.background);
}

#[test]
fn a_selected_box_cell_takes_the_selected_text_color() {
    let mut term = Term::new(Config::default(), &TermDimensions::new(30, 3), VoidListener);
    Processor::<StdSyncHandler>::new().advance(&mut term, "a\u{2502}".as_bytes());
    let mut selection = Selection::new(
        SelectionType::Simple,
        GridPoint::new(0.into(), Column(0)),
        Side::Left,
    );
    selection.update(GridPoint::new(0.into(), Column(1)), Side::Right);
    term.selection = Some(selection);
    let painted = snapshot(
        term.renderable_content(),
        &Palette::default(),
        CursorDisplay::Unfocused,
        &TerminalSearch::default(),
    );
    assert_eq!(painted.boxes[0].color, painted.batches[0].style.foreground);
}

fn grid(line_height: f32) -> CellGrid {
    CellGrid {
        origin: point(px(10.), px(4.)),
        cell_width: px(8.4),
        line_height: px(line_height),
    }
}

fn box_cell(line: usize, column: usize, character: char) -> BoxCell {
    BoxCell {
        span: CellSpan::new(line, column, 1),
        character,
        color: RED,
    }
}

/// `(x, y, width, height)` of each quad, in logical pixels.
fn quad_bounds(quads: &[PaintQuad]) -> Vec<(f32, f32, f32, f32)> {
    quads
        .iter()
        .map(|quad| {
            let bounds = quad.bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
        .collect()
}

#[test]
fn box_shapes_fill_the_cell_from_edge_to_edge_on_whole_pixels() {
    let quads = box_shapes(&[box_cell(1, 2, '│')], grid(17.), 1.0).quads;
    // The cell spans x 26.8-35.2, snapped to 27-35, and y 21-38.
    assert_eq!(
        quad_bounds(&quads),
        [(30., 21., 1., 8.), (30., 29., 1., 9.)]
    );
}

#[test]
fn horizontal_lines_in_consecutive_columns_join_at_fractional_cell_widths() {
    let grid = CellGrid {
        origin: point(px(4.), px(4.)),
        cell_width: px(7.8),
        line_height: px(17.),
    };
    let cells: Vec<_> = (0..40).map(|column| box_cell(0, column, '─')).collect();
    let quads = quad_bounds(&box_shapes(&cells, grid, 1.25).quads);
    let device = |logical: f32| box_drawing::device_pixel(logical, 1.25);
    for pair in quads.windows(2) {
        assert_eq!(device(pair[0].0 + pair[0].2), device(pair[1].0));
    }
}

#[test]
fn vertical_lines_in_consecutive_rows_join_at_fractional_scales() {
    let cells = [box_cell(0, 3, '┃'), box_cell(1, 3, '┃')];
    let quads = quad_bounds(&box_shapes(&cells, grid(17.), 1.25).quads);
    let device = |logical: f32| box_drawing::device_pixel(logical, 1.25);
    let first_row_bottom = quads[1].1 + quads[1].3;
    assert_eq!(device(first_row_bottom), device(quads[2].1));
    assert_eq!(device(quads[1].0), device(quads[2].0));
    assert_eq!(device(quads[1].2), 2.);
}

#[test]
fn dashes_in_consecutive_columns_keep_their_spacing_at_fractional_cell_widths() {
    let grid = CellGrid {
        origin: point(px(4.), px(4.)),
        cell_width: px(7.8),
        line_height: px(17.),
    };
    let cells: Vec<_> = (0..40).map(|column| box_cell(0, column, '┄')).collect();
    let quads = quad_bounds(&box_shapes(&cells, grid, 1.25).quads);
    let device = |logical: f32| box_drawing::device_pixel(logical, 1.25);
    let gaps: Vec<f32> = quads
        .windows(2)
        .map(|pair| device(pair[1].0) - device(pair[0].0 + pair[0].2))
        .collect();
    let (shortest, longest) = gaps.iter().fold((f32::MAX, f32::MIN), |(low, high), gap| {
        (low.min(*gap), high.max(*gap))
    });
    assert!(longest - shortest <= 1.0, "{gaps:?}");
    assert_eq!(quads.len(), 120);
}

#[test]
fn arcs_and_diagonals_are_painted_as_one_path_per_cell() {
    let cells = [
        box_cell(0, 0, '╭'),
        box_cell(0, 1, '─'),
        box_cell(1, 0, '╳'),
    ];
    let shapes = box_shapes(&cells, grid(17.), 1.25);
    assert_eq!(shapes.paths.len(), 2);
    let (corner, color) = &shapes.paths[0];
    assert_eq!(*color, to_hsla(RED));
    // The arc stays inside its cell (x 10-18.4, y 4-21), from the line's centre to the edge.
    let bounds = corner.bounds;
    assert!(
        bounds.left() >= px(13.) && bounds.right() <= px(18.4),
        "{bounds:?}"
    );
    assert!(
        bounds.top() >= px(11.) && bounds.bottom() <= px(21.),
        "{bounds:?}"
    );
    // ╭ adds a straight run on each arm; ─ one rect.
    assert_eq!(shapes.quads.len(), 3);
}
