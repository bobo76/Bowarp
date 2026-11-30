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
fn only_straight_lines_junctions_and_blocks_are_drawn() {
    for drawn in [
        '─', '┃', '┼', '╋', '═', '║', '╬', '╴', '╿', '▀', '█', '░', '▟',
    ] {
        assert!(is_drawn(drawn), "{drawn}");
    }
    for from_font in ['┄', '┋', '╌', '╏', '╭', '╰', '╱', '╳', '■', 'a'] {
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
            shape.is_none_or(|shape| !shape.rects().is_empty()),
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
