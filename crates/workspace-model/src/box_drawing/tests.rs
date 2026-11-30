use super::*;

const SMALL: CellPixels = CellPixels {
    width: 7,
    height: 7,
};
const TALL: CellPixels = CellPixels {
    width: 8,
    height: 16,
};

/// `#` for each pixel a rectangle covers.
fn bitmap(character: char, cell: CellPixels, light: u32) -> Vec<String> {
    let glyph = glyph(character, cell, light).expect("drawn");
    let covers = |x: u32, y: u32| {
        glyph.rects().iter().any(|rect| {
            (rect.x..rect.x + rect.width).contains(&x)
                && (rect.y..rect.y + rect.height).contains(&y)
        })
    };
    (0..cell.height)
        .map(|y| {
            (0..cell.width)
                .map(|x| if covers(x, y) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

fn art(character: char) -> Vec<String> {
    bitmap(character, SMALL, 1)
}

fn rects(character: char) -> Vec<(u32, u32, u32, u32)> {
    glyph(character, TALL, 1)
        .expect("drawn")
        .rects()
        .iter()
        .map(|rect| (rect.x, rect.y, rect.width, rect.height))
        .collect()
}

#[test]
fn every_box_drawing_and_block_character_is_drawn() {
    for drawn in [
        '─', '┃', '┼', '╋', '═', '║', '╬', '╴', '╿', '▀', '█', '░', '▟', '┄', '┋', '╌', '╏', '╭',
        '╰', '╱', '╳',
    ] {
        assert!(is_drawn(drawn), "{drawn}");
    }
    for from_font in ['\u{24FF}', '■', 'a'] {
        assert!(!is_drawn(from_font), "{from_font}");
    }
}

#[test]
fn every_drawn_character_has_a_glyph_and_the_others_none() {
    for code in 0x2500..=0x25A0 {
        let character = char::from_u32(code).unwrap();
        let shape = glyph(character, TALL, 1);
        assert_eq!(shape.is_some(), is_drawn(character), "U+{code:X}");
        assert!(
            shape.is_none_or(|shape| !shape.rects().is_empty() || !shape.quads().is_empty()),
            "U+{code:X}"
        );
    }
}

#[test]
fn light_lines_are_a_sixteenth_of_the_cell_height_at_least_one_pixel() {
    assert_eq!(light_thickness(0), 1);
    assert_eq!(light_thickness(17), 1);
    assert_eq!(light_thickness(23), 1);
    assert_eq!(light_thickness(24), 2);
    assert_eq!(light_thickness(40), 3);
}

#[test]
fn device_pixels_round_half_toward_zero_like_gpui() {
    assert_eq!(device_pixel(2.5, 1.0), 2.0);
    assert_eq!(device_pixel(2.6, 1.0), 3.0);
    assert_eq!(device_pixel(10.0, 1.25), 12.0);
    assert_eq!(device_pixel(10.5, 1.5), 16.0);
}

#[test]
fn a_light_corner_joins_its_arms_in_the_middle() {
    assert_eq!(
        art('┐'),
        [
            ".......", ".......", ".......", "####...", "...#...", "...#...", "...#..."
        ]
    );
}

#[test]
fn a_heavy_cross_fills_the_cell_edge_to_edge() {
    assert_eq!(
        art('╋'),
        [
            "..##...", "..##...", "#######", "#######", "..##...", "..##...", "..##..."
        ]
    );
}

#[test]
fn a_mixed_half_line_meets_in_the_middle() {
    assert_eq!(
        art('╽'),
        [
            "...#...", "...#...", "...#...", "..##...", "..##...", "..##...", "..##..."
        ]
    );
}

#[test]
fn a_double_corner_has_an_outer_and_an_inner_corner() {
    assert_eq!(
        art('╔'),
        [
            ".......", ".......", "..#####", "..#....", "..#.###", "..#.#..", "..#.#.."
        ]
    );
}

#[test]
fn a_double_cross_leaves_the_middle_open() {
    assert_eq!(
        art('╬'),
        [
            "..#.#..", "..#.#..", "###.###", ".......", "###.###", "..#.#..", "..#.#.."
        ]
    );
}

#[test]
fn a_single_tee_stops_at_the_near_double_stroke() {
    assert_eq!(
        art('╟'),
        [
            "..#.#..", "..#.#..", "..#.#..", "..#.###", "..#.#..", "..#.#..", "..#.#.."
        ]
    );
    assert_eq!(
        art('╤'),
        [
            ".......", ".......", "#######", ".......", "#######", "...#...", "...#..."
        ]
    );
}

#[test]
fn a_single_line_crosses_a_double_line_whole() {
    assert_eq!(
        art('╫'),
        [
            "..#.#..", "..#.#..", "..#.#..", "#######", "..#.#..", "..#.#..", "..#.#.."
        ]
    );
}

#[test]
fn a_double_corner_turning_into_a_single_line_spans_both_strokes() {
    assert_eq!(
        art('╓'),
        [
            ".......", ".......", ".......", "..#####", "..#.#..", "..#.#..", "..#.#.."
        ]
    );
    assert_eq!(
        art('╒'),
        [
            ".......", ".......", "...####", "...#...", "...####", "...#...", "...#..."
        ]
    );
}

/// The pixels a glyph covers along one cell edge.
fn edge(character: char, cell: CellPixels, light: u32, side: usize) -> String {
    let rows = bitmap(character, cell, light);
    let column = |x: usize| rows.iter().map(|row| &row[x..=x]).collect::<String>();
    let last = cell.width as usize - 1;
    [
        rows[0].clone(),
        column(last),
        rows[rows.len() - 1].clone(),
        column(0),
    ][side]
        .clone()
}

#[test]
fn every_line_arm_meets_the_straight_line_of_its_weight_at_the_cell_edge() {
    let straight = [[' ', ' '], ['│', '─'], ['┃', '━'], ['║', '═']];
    for (cell, light) in [
        (TALL, 1),
        (
            CellPixels {
                width: 11,
                height: 32,
            },
            2,
        ),
    ] {
        for code in 0x2500..0x2580 {
            let Some(arms) = line_arms(code) else {
                continue;
            };
            let character = char::from_u32(code).unwrap();
            for (side, weight) in arms.into_iter().enumerate() {
                let line = straight[weight as usize][side % 2];
                let expected = match weight {
                    Weight::None => ".".repeat([cell.width, cell.height][side % 2] as usize),
                    _ => edge(line, cell, light, side),
                };
                assert_eq!(
                    edge(character, cell, light, side),
                    expected,
                    "U+{code:X} side {side}"
                );
            }
        }
    }
}

#[test]
fn halves_and_eighths_snap_to_whole_pixels() {
    assert_eq!(rects('▀'), [(0, 0, 8, 8)]);
    assert_eq!(rects('▁'), [(0, 14, 8, 2)]);
    assert_eq!(rects('▄'), [(0, 8, 8, 8)]);
    assert_eq!(rects('█'), [(0, 0, 8, 16)]);
    assert_eq!(rects('▉'), [(0, 0, 7, 16)]);
    assert_eq!(rects('▏'), [(0, 0, 1, 16)]);
    assert_eq!(rects('▐'), [(4, 0, 4, 16)]);
    assert_eq!(rects('▔'), [(0, 0, 8, 2)]);
    assert_eq!(rects('▕'), [(7, 0, 1, 16)]);
}

#[test]
fn quadrants_split_the_cell_where_the_halves_do() {
    assert_eq!(rects('▖'), [(0, 8, 4, 8)]);
    assert_eq!(rects('▚'), [(0, 0, 4, 8), (4, 8, 4, 8)]);
    assert_eq!(rects('▟'), [(4, 0, 4, 8), (0, 8, 4, 8), (4, 8, 4, 8)]);
    assert_eq!(
        bitmap('▛', SMALL, 1),
        [
            "#######", "#######", "#######", "#######", "####...", "####...", "####..."
        ]
    );
}

#[test]
fn shades_fill_the_cell_at_a_quarter_half_and_three_quarters() {
    for (shade, opacity) in [('░', 0.25), ('▒', 0.5), ('▓', 0.75)] {
        let glyph = glyph(shade, TALL, 1).unwrap();
        assert_eq!(glyph.opacity(), opacity);
        assert_eq!(rects(shade), [(0, 0, 8, 16)]);
    }
    assert_eq!(glyph('█', TALL, 1).unwrap().opacity(), 1.0);
}

#[test]
fn dashes_and_gaps_are_equal_with_half_a_gap_at_each_end() {
    let wide = CellPixels {
        width: 12,
        height: 7,
    };
    assert_eq!(bitmap('┄', wide, 1)[3], ".##..##..##.");
    assert_eq!(bitmap('┈', wide, 1)[3], ".#..#..#..#.");
    let wider = CellPixels {
        width: 16,
        height: 7,
    };
    assert_eq!(bitmap('╌', wider, 1)[3], "..####....####..");
    assert_eq!(
        bitmap('╍', wider, 1)[2..4],
        ["..####....####..", "..####....####.."].map(String::from)
    );
}

#[test]
fn vertical_dashes_run_down_the_middle_column() {
    assert_eq!(
        bitmap(
            '┆',
            CellPixels {
                width: 5,
                height: 12
            },
            1
        ),
        [
            ".....", "..#..", "..#..", ".....", ".....", "..#..", "..#..", ".....", ".....",
            "..#..", "..#..", "....."
        ]
    );
    assert_eq!(
        rects('┋'),
        [(3, 1, 2, 2), (3, 5, 2, 2), (3, 9, 2, 2), (3, 13, 2, 2)]
    );
}

#[test]
fn dashes_keep_their_spacing_across_cells() {
    for code in (0x2504..=0x250B).chain(0x254C..=0x254F) {
        let character = char::from_u32(code).unwrap();
        for width in 5..24 {
            let cell = CellPixels { width, height: 16 };
            let run: String = (0..3).map(|_| edge_along(character, cell)).collect();
            // Between dashes, so not the half gaps at the ends of the run.
            let gaps: Vec<usize> = run
                .trim_matches('.')
                .split('#')
                .filter(|gap| !gap.is_empty())
                .map(str::len)
                .collect();
            let (shortest, longest) = (gaps.iter().min(), gaps.iter().max());
            assert!(
                longest
                    .zip(shortest)
                    .is_some_and(|(long, short)| long - short <= 1),
                "U+{code:X} width {width}: {run}"
            );
        }
    }
}

/// The pixels along the middle of a dashed character's line.
fn edge_along(character: char, cell: CellPixels) -> String {
    let rows = bitmap(character, cell, 1);
    let vertical = u32::from(character) % 4 >= 2;
    let middle = (cell.width as usize - 1) / 2;
    match vertical {
        true => rows.iter().map(|row| &row[middle..=middle]).collect(),
        false => rows[(cell.height as usize - 1) / 2].clone(),
    }
}

#[test]
fn dashes_sit_where_the_straight_line_of_their_weight_does() {
    for (dashed, straight) in [('┄', '─'), ('┅', '━'), ('┆', '│'), ('┇', '┃'), ('╍', '━')]
    {
        let line = rects(straight);
        for dash in rects(dashed) {
            let across = match straight {
                '─' | '━' => (dash.1, dash.3, line[0].1, line[0].3),
                _ => (dash.0, dash.2, line[0].0, line[0].2),
            };
            assert_eq!((across.0, across.1), (across.2, across.3), "{dashed}");
        }
    }
}

/// The quadrilaterals' corners rounded to hundredths, for exact comparisons.
fn quads(character: char, cell: CellPixels) -> Vec<[(f32, f32); 4]> {
    let round = |(x, y): (f32, f32)| ((x * 100.0).round() / 100.0, (y * 100.0).round() / 100.0);
    glyph(character, cell, 1)
        .expect("drawn")
        .quads()
        .iter()
        .map(|quad| quad.corners.map(round))
        .collect()
}

#[test]
fn a_rounded_corner_meets_the_straight_lines_at_both_cell_edges() {
    assert_eq!(rects('╭'), [(3, 11, 1, 5), (7, 7, 1, 1)]);
    // The arc reaches the left edge itself: the line's centre is nearer the left.
    assert_eq!(rects('╮'), [(3, 11, 1, 5)]);
    assert_eq!(rects('╯'), [(3, 0, 1, 4)]);
    assert_eq!(rects('╰'), [(3, 0, 1, 4), (7, 7, 1, 1)]);
    let arc = quads('╭', TALL);
    assert_eq!((arc[0][0], arc[0][3]), ((3.0, 11.0), (4.0, 11.0)));
    assert_eq!((arc[7][1], arc[7][2]), ((7.0, 7.0), (7.0, 8.0)));
}

#[test]
fn a_rounded_corner_has_a_radius_of_about_half_the_narrower_cell_side() {
    let arc = quads(
        '╯',
        CellPixels {
            width: 11,
            height: 32,
        },
    );
    // Light lines through x 5.5 and y 15.5: a radius of 5.5 from the centre (0, 10).
    assert_eq!((arc[0][0], arc[0][3]), ((6.0, 10.0), (5.0, 10.0)));
    assert_eq!((arc[7][1], arc[7][2]), ((0.0, 16.0), (0.0, 15.0)));
}

#[test]
fn a_rounded_corner_arc_is_one_unbroken_stroke() {
    for character in ['╭', '╮', '╯', '╰'] {
        let arc = quads(character, TALL);
        assert_eq!(arc.len(), ARC_SEGMENTS);
        for pair in arc.windows(2) {
            assert_eq!(
                (pair[0][1], pair[0][2]),
                (pair[1][0], pair[1][3]),
                "{character}"
            );
        }
    }
}

#[test]
fn diagonals_run_corner_to_corner_and_continue_into_the_next_row() {
    let cell = CellPixels {
        width: 6,
        height: 8,
    };
    // Half a light line across the diagonal, measured along a row: 0.5 * 10 / 8, rounded.
    assert_eq!(
        quads('╲', cell),
        [[(-0.63, 0.0), (0.63, 0.0), (6.63, 8.0), (5.38, 8.0)]]
    );
    for (character, step) in [('╲', 6.0), ('╱', -6.0)] {
        let [top_left, top_right, bottom_right, bottom_left] =
            glyph(character, cell, 1).unwrap().quads()[0].corners;
        let next_row = |(x, y): (f32, f32)| (x - step, y - 8.0);
        assert_eq!(next_row(bottom_left), top_left, "{character}");
        assert_eq!(next_row(bottom_right), top_right, "{character}");
    }
    assert_eq!(quads('╳', cell).len(), 2);
    assert!(glyph('╳', cell, 1).unwrap().rects().is_empty());
}
