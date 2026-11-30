//! Box-drawing and block characters drawn as rectangles filling the cell edge to edge, so lines
//! join across cells without the gaps a font's glyph bounds leave between rows. Rounded corners
//! and diagonals add quadrilaterals, painted antialiased.
//!
//! The geometry is in device pixels from the cell's top-left corner, whole for rectangles.

#[cfg(test)]
mod tests;

/// The most rectangles one character needs: four double arms of two strokes each.
const MAX_RECTS: usize = 8;
/// Quadrilaterals approximating a rounded corner's quarter circle: the most one character needs.
const ARC_SEGMENTS: usize = 8;
const FIRST_LINE: u32 = 0x2500;
const FIRST_DASH: u32 = 0x2504;
const LAST_DASH: u32 = 0x250B;
const FIRST_DOUBLE_DASH: u32 = 0x254C;
const LAST_DOUBLE_DASH: u32 = 0x254F;
const FIRST_ROUNDED: u32 = 0x256D;
/// The diagonals U+2571 to U+2573 are this plus 1 (╱), 2 (╲) and 3 (both, ╳).
const DIAGONAL_BASE: u32 = 0x2570;
const LAST_DIAGONAL: u32 = 0x2573;
const UPPER_HALF: u32 = 0x2580;
const FULL_BLOCK: u32 = 0x2588;
const LOWER_EIGHTH: u32 = 0x2581;
const LEFT_SEVEN_EIGHTHS: u32 = 0x2589;
const LEFT_EIGHTH: u32 = 0x258F;
const LEFT_HALF_END: u32 = 0x2590;
const RIGHT_HALF: u32 = 0x2590;
const LIGHT_SHADE: u32 = 0x2591;
const DARK_SHADE: u32 = 0x2593;
const UPPER_EIGHTH: u32 = 0x2594;
const RIGHT_EIGHTH: u32 = 0x2595;
const FIRST_QUADRANT: u32 = 0x2596;
const LAST_BLOCK: u32 = 0x259F;
/// `count` eighths of `extent` pixels, rounded: the edges of the half, eighth and quadrant
/// blocks.
fn eighths(extent: u32, count: u32) -> u32 {
    (extent * count + 4) / 8
}

/// Light, medium and dark shade are the foreground at 1, 2 and 3 times this opacity.
const SHADE_STEP: f32 = 0.25;

/// The arms of U+2500 to U+257F as up, right, down, left: `.` none, `l` light, `h` heavy,
/// `d` double. Empty: dashed lines, rounded corners and diagonals, drawn by their own functions.
const LINES: [&str; 128] = [
    // U+2500
    ".l.l", ".h.h", "l.l.", "h.h.", "", "", "", "", "", "", "", "", ".ll.", ".hl.", ".lh.", ".hh.",
    // U+2510
    "..ll", "..lh", "..hl", "..hh", "ll..", "lh..", "hl..", "hh..", "l..l", "l..h", "h..l", "h..h",
    "lll.", "lhl.", "hll.", "llh.", // U+2520
    "hlh.", "hhl.", "lhh.", "hhh.", "l.ll", "l.lh", "h.ll", "l.hl", "h.hl", "h.lh", "l.hh", "h.hh",
    ".lll", ".llh", ".hll", ".hlh", // U+2530
    ".lhl", ".lhh", ".hhl", ".hhh", "ll.l", "ll.h", "lh.l", "lh.h", "hl.l", "hl.h", "hh.l", "hh.h",
    "llll", "lllh", "lhll", "lhlh", // U+2540
    "hlll", "llhl", "hlhl", "hllh", "hhll", "llhh", "lhhl", "hhlh", "lhhh", "hlhh", "hhhl", "hhhh",
    "", "", "", "", // U+2550
    ".d.d", "d.d.", ".dl.", ".ld.", ".dd.", "..ld", "..dl", "..dd", "ld..", "dl..", "dd..", "l..d",
    "d..l", "d..d", "ldl.", "dld.", // U+2560
    "ddd.", "l.ld", "d.dl", "d.dd", ".dld", ".ldl", ".ddd", "ld.d", "dl.l", "dd.d", "ldld", "dldl",
    "dddd", "", "", "", // U+2570
    "", "", "", "", "...l", "l...", ".l..", "..l.", "...h", "h...", ".h..", "..h.", ".h.l", "l.h.",
    ".l.h", "h.l.",
];

/// The sides the arms of the rounded corners U+256D to U+2570 (╭╮╯╰) go to, as (horizontal,
/// vertical): 1 toward the right or bottom, -1 toward the left or top.
const ROUNDED: [(f32, f32); 4] = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];

/// Quadrants of U+2596 to U+259F, as bits: upper left 1, upper right 2, lower left 4, lower
/// right 8.
const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];

/// A cell's size in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPixels {
    pub width: u32,
    pub height: u32,
}

/// A filled rectangle in device pixels from the cell's top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl BoxRect {
    fn corners(left: u32, top: u32, right: u32, bottom: u32) -> Self {
        Self {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }

    fn transposed(self) -> Self {
        Self {
            x: self.y,
            y: self.x,
            width: self.height,
            height: self.width,
        }
    }
}

/// A convex quadrilateral in device pixels from the cell's top-left corner, its corners in
/// order around it. It may reach a little past the cell, where a diagonal's stroke does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxQuad {
    pub corners: [(f32, f32); 4],
}

/// The rectangles and antialiased quadrilaterals of one character, painted in the foreground at
/// `opacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxGlyph {
    rects: [BoxRect; MAX_RECTS],
    len: usize,
    quads: [BoxQuad; ARC_SEGMENTS],
    quad_len: usize,
    opacity: f32,
}

impl BoxGlyph {
    fn new(opacity: f32) -> Self {
        Self {
            rects: [BoxRect::default(); MAX_RECTS],
            len: 0,
            quads: [BoxQuad::default(); ARC_SEGMENTS],
            quad_len: 0,
            opacity,
        }
    }

    pub fn rects(&self) -> &[BoxRect] {
        &self.rects[..self.len]
    }

    /// The parts painted as an antialiased path: arcs and diagonals.
    pub fn quads(&self) -> &[BoxQuad] {
        &self.quads[..self.quad_len]
    }

    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    fn push_quad(&mut self, quad: BoxQuad) {
        self.quads[self.quad_len] = quad;
        self.quad_len += 1;
    }

    /// Adds `rect` unless it is empty.
    fn push(&mut self, rect: BoxRect) {
        if rect.width > 0 && rect.height > 0 {
            self.rects[self.len] = rect;
            self.len += 1;
        }
    }
}

/// Whether `character` is drawn by `glyph` rather than from the font: every box-drawing and
/// block element. A range test: this runs for every visible cell.
pub fn is_drawn(character: char) -> bool {
    (FIRST_LINE..=LAST_BLOCK).contains(&u32::from(character))
}

/// The width of a light line in device pixels for a cell `cell_height` pixels high: a
/// sixteenth of it, rounded, at least 1. Heavy lines are twice as wide.
pub fn light_thickness(cell_height: u32) -> u32 {
    (cell_height.saturating_add(8) / 16).max(1)
}

/// `logical` pixels in device pixels, rounded half toward zero as GPUI snaps quad edges, so a
/// cell's edges here match the background quads painted under it.
pub fn device_pixel(logical: f32, scale_factor: f32) -> f32 {
    let scaled = logical * scale_factor;
    (scaled.abs() - 0.5).ceil().copysign(scaled)
}

/// The rectangles and quadrilaterals drawing `character` in a cell, given the light line
/// thickness, or `None` when the font draws it.
pub fn glyph(character: char, cell: CellPixels, light: u32) -> Option<BoxGlyph> {
    let code = u32::from(character);
    line_arms(code)
        .map(|arms| lines(arms, cell, light))
        .or_else(|| dashed(code, cell, light))
        .or_else(|| rounded(code, cell, light))
        .or_else(|| diagonal(code, cell, light))
        .or_else(|| block(code, cell))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    None,
    Light,
    Heavy,
    Double,
}

impl Weight {
    fn from_byte(byte: u8) -> Self {
        match byte {
            b'l' => Self::Light,
            b'h' => Self::Heavy,
            b'd' => Self::Double,
            _ => Self::None,
        }
    }

    /// The width across all of the arm's strokes.
    fn span(self, light: u32) -> u32 {
        match self {
            Self::None => 0,
            Self::Light => light,
            Self::Heavy => light * 2,
            Self::Double => light * 3,
        }
    }

    /// Offset and thickness of each stroke, centered in `width`.
    fn strokes(self, width: u32, light: u32) -> impl Iterator<Item = (u32, u32)> {
        let offset = width.saturating_sub(self.span(light)) / 2;
        let (strokes, count) = match self {
            Self::None => ([(0, 0); 2], 0),
            Self::Light | Self::Heavy => ([(offset, self.span(light)), (0, 0)], 1),
            Self::Double => ([(offset, light), (offset + light * 2, light)], 2),
        };
        strokes.into_iter().take(count)
    }
}

fn line_arms(code: u32) -> Option<[Weight; 4]> {
    let index = usize::try_from(code.checked_sub(FIRST_LINE)?).ok()?;
    let arms: &[u8; 4] = LINES.get(index)?.as_bytes().try_into().ok()?;
    Some(arms.map(Weight::from_byte))
}

fn lines([up, right, down, left]: [Weight; 4], cell: CellPixels, light: u32) -> BoxGlyph {
    let mut glyph = BoxGlyph::new(1.0);
    let vertical = Axis {
        arms: [up, down],
        across: [left, right],
        length: cell.height,
        width: cell.width,
    };
    let horizontal = Axis {
        arms: [left, right],
        across: [up, down],
        length: cell.width,
        width: cell.height,
    };
    vertical.draw(light, &mut glyph, |rect| rect);
    horizontal.draw(light, &mut glyph, BoxRect::transposed);
    glyph
}

/// The arms along one axis (up and down, or left and right) and the ones crossing it. Drawn as
/// if vertical: x across the axis, y along it.
struct Axis {
    /// The arm toward the start (up, left), then the one toward the end.
    arms: [Weight; 2],
    /// The crossing arms on the low side (left, up), then the high side.
    across: [Weight; 2],
    length: u32,
    width: u32,
}

impl Axis {
    fn draw(&self, light: u32, glyph: &mut BoxGlyph, orient: impl Fn(BoxRect) -> BoxRect) {
        for (end, weight) in self.arms.into_iter().enumerate() {
            for (side, (offset, thickness)) in weight.strokes(self.width, light).enumerate() {
                let (from, to) = self.segment(end, side, weight, light);
                glyph.push(orient(BoxRect::corners(
                    offset,
                    from,
                    offset + thickness,
                    to,
                )));
            }
        }
    }

    /// Where the stroke on `side` of the arm toward `end` runs along the axis: from the cell
    /// edge to the near or far edge of the crossing lines.
    fn segment(&self, end: usize, side: usize, weight: Weight, light: u32) -> (u32, u32) {
        let (near, far) = self.crossing(end, light);
        let reach = if self.stops_near(end, side, weight) {
            near
        } else {
            far
        };
        [(0, reach), (reach, self.length)][end]
    }

    /// The near and far edge of the crossing lines seen from `end`: near is the inner edge of
    /// their first stroke. The middle of the cell when nothing crosses.
    fn crossing(&self, end: usize, light: u32) -> (u32, u32) {
        let span = self
            .across
            .iter()
            .map(|arm| arm.span(light))
            .max()
            .unwrap_or(0);
        let start = self.length.saturating_sub(span) / 2;
        let stop = start + span;
        [(start + light, stop), (stop.saturating_sub(light), start)][end]
    }

    /// A double stroke stops at the crossing's near stroke on the side an arm crosses (the
    /// inner corner); a single line stops at a double line running through on both sides, unless
    /// it crosses it.
    fn stops_near(&self, end: usize, side: usize, weight: Weight) -> bool {
        if weight == Weight::Double {
            return self.across[side] != Weight::None;
        }
        self.across == [Weight::Double; 2] && self.arms[1 - end] == Weight::None
    }
}

/// The dash count and the line a dashed character breaks up (0 light horizontal, 1 heavy
/// horizontal, 2 light vertical, 3 heavy vertical): U+2504 to U+250B are four of three dashes
/// then four of four, U+254C to U+254F four of two.
fn dash_style(code: u32) -> Option<(u32, u32)> {
    match code {
        FIRST_DASH..=LAST_DASH => Some((3 + (code - FIRST_DASH) / 4, (code - FIRST_DASH) % 4)),
        FIRST_DOUBLE_DASH..=LAST_DOUBLE_DASH => Some((2, code - FIRST_DOUBLE_DASH)),
        _ => None,
    }
}

fn dashed(code: u32, cell: CellPixels, light: u32) -> Option<BoxGlyph> {
    let (count, style) = dash_style(code)?;
    let thickness = [Weight::Light, Weight::Heavy][(style % 2) as usize].span(light);
    let vertical = usize::from(style >= 2);
    let (length, width) = [(cell.width, cell.height), (cell.height, cell.width)][vertical];
    let offset = width.saturating_sub(thickness) / 2;
    let mut glyph = BoxGlyph::new(1.0);
    for dash in 0..count {
        let (from, to) = dash_extent(length, count, dash);
        let rect = BoxRect::corners(offset, from, offset + thickness, to);
        glyph.push([rect.transposed(), rect][vertical]);
    }
    Some(glyph)
}

/// Where dash `index` of `count` runs along `length`: dashes and gaps of equal length with
/// half a gap at each end, so a dashed line keeps its spacing from cell to cell.
fn dash_extent(length: u32, count: u32, index: u32) -> (u32, u32) {
    let at = |quarters: u32| (length * quarters + 2 * count) / (4 * count);
    (at(4 * index + 1), at(4 * index + 3))
}

/// A rounded corner: a quarter circle on the light lines' centres, tangent to both, then
/// straight light lines from its ends to the cell edges.
fn rounded(code: u32, cell: CellPixels, light: u32) -> Option<BoxGlyph> {
    let (side_x, side_y) = *ROUNDED.get((code.checked_sub(FIRST_ROUNDED)?) as usize)?;
    let arc = Arc::new(cell, light, side_x, side_y);
    let mut glyph = BoxGlyph::new(1.0);
    let offset = |extent: u32| extent.saturating_sub(light) / 2;
    let (column, row) = (offset(cell.width), offset(cell.height));
    let (top, bottom) = arm_run(arc.centre.1, side_y, cell.height);
    glyph.push(BoxRect::corners(column, top, column + light, bottom));
    let (left, right) = arm_run(arc.centre.0, side_x, cell.width);
    glyph.push(BoxRect::corners(left, row, right, row + light));
    for segment in 0..ARC_SEGMENTS {
        glyph.push_quad(arc.segment(segment, light as f32 / 2.0));
    }
    Some(glyph)
}

/// The whole pixels from `from` to the cell edge on `side` (1 the far edge at `extent`, -1
/// zero), covering the pixel `from` falls in.
fn arm_run(from: f32, side: f32, extent: u32) -> (u32, u32) {
    [(0, from.ceil() as u32), (from.floor() as u32, extent)][usize::from(side > 0.0)]
}

/// The centre line of a rounded corner's quarter circle.
struct Arc {
    centre: (f32, f32),
    radius: f32,
    /// The arms' sides, as in `ROUNDED`.
    sides: (f32, f32),
}

impl Arc {
    /// The circle through the light lines' centres, as large as fits the cell on every side.
    fn new(cell: CellPixels, light: u32, side_x: f32, side_y: f32) -> Self {
        let line = |extent: u32| (extent.saturating_sub(light) / 2) as f32 + light as f32 / 2.0;
        let (x, y) = (line(cell.width), line(cell.height));
        let radius = x
            .min(cell.width as f32 - x)
            .min(y)
            .min(cell.height as f32 - y);
        Self {
            centre: (x + side_x * radius, y + side_y * radius),
            radius,
            sides: (side_x, side_y),
        }
    }

    /// The point at `angle` (0 on the vertical line, a quarter turn on the horizontal one) and
    /// `radius` from the centre.
    fn point(&self, angle: f32, radius: f32) -> (f32, f32) {
        (
            self.centre.0 - self.sides.0 * radius * angle.cos(),
            self.centre.1 - self.sides.1 * radius * angle.sin(),
        )
    }

    /// Segment `index` of the stroke, `half` a line width on each side of the centre line.
    fn segment(&self, index: usize, half: f32) -> BoxQuad {
        let step = std::f32::consts::FRAC_PI_2 / ARC_SEGMENTS as f32;
        let (from, to) = (step * index as f32, step * (index + 1) as f32);
        let (outer, inner) = (self.radius + half, (self.radius - half).max(0.0));
        BoxQuad {
            corners: [
                self.point(from, outer),
                self.point(to, outer),
                self.point(to, inner),
                self.point(from, inner),
            ],
        }
    }
}

/// A diagonal from corner to corner, ╳ both, its stroke cut level with the top and bottom cell
/// edges so the diagonal in the next row continues it.
fn diagonal(code: u32, cell: CellPixels, light: u32) -> Option<BoxGlyph> {
    let bits = (DIAGONAL_BASE + 1..=LAST_DIAGONAL)
        .contains(&code)
        .then(|| code - DIAGONAL_BASE)?;
    let (width, height) = (cell.width as f32, cell.height as f32);
    let half = light as f32 / 2.0 * width.hypot(height) / height;
    let mut glyph = BoxGlyph::new(1.0);
    // Where ╱ and ╲ cross the top and bottom edges.
    let strokes = [(width, 0.0), (0.0, width)].into_iter().enumerate();
    for (_, (top, bottom)) in strokes.filter(|(bit, _)| bits & (1 << bit) != 0) {
        glyph.push_quad(BoxQuad {
            corners: [
                (top - half, 0.0),
                (top + half, 0.0),
                (bottom + half, height),
                (bottom - half, height),
            ],
        });
    }
    Some(glyph)
}

fn block(code: u32, cell: CellPixels) -> Option<BoxGlyph> {
    let CellPixels { width, height } = cell;
    let x = |count: u32| eighths(width, count);
    let y = |count: u32| eighths(height, count);
    let rect = match code {
        UPPER_HALF => BoxRect::corners(0, 0, width, y(4)),
        LOWER_EIGHTH..=FULL_BLOCK => BoxRect::corners(0, y(FULL_BLOCK - code), width, height),
        LEFT_SEVEN_EIGHTHS..=LEFT_EIGHTH => BoxRect::corners(0, 0, x(LEFT_HALF_END - code), height),
        RIGHT_HALF => BoxRect::corners(x(4), 0, width, height),
        UPPER_EIGHTH => BoxRect::corners(0, 0, width, y(1)),
        RIGHT_EIGHTH => BoxRect::corners(x(7), 0, width, height),
        LIGHT_SHADE..=DARK_SHADE => return Some(shade(code, cell)),
        FIRST_QUADRANT..=LAST_BLOCK => return Some(quadrants(code, cell)),
        _ => return None,
    };
    let mut glyph = BoxGlyph::new(1.0);
    glyph.push(rect);
    Some(glyph)
}

/// Light, medium and dark shade: the whole cell at a quarter, half and three quarters.
fn shade(code: u32, cell: CellPixels) -> BoxGlyph {
    let mut glyph = BoxGlyph::new((code - LIGHT_SHADE + 1) as f32 * SHADE_STEP);
    glyph.push(BoxRect::corners(0, 0, cell.width, cell.height));
    glyph
}

fn quadrants(code: u32, cell: CellPixels) -> BoxGlyph {
    let bits = QUADRANTS[(code - FIRST_QUADRANT) as usize];
    let (middle_x, middle_y) = (eighths(cell.width, 4), eighths(cell.height, 4));
    let quadrants = [
        BoxRect::corners(0, 0, middle_x, middle_y),
        BoxRect::corners(middle_x, 0, cell.width, middle_y),
        BoxRect::corners(0, middle_y, middle_x, cell.height),
        BoxRect::corners(middle_x, middle_y, cell.width, cell.height),
    ];
    let mut glyph = BoxGlyph::new(1.0);
    for (bit, rect) in quadrants.into_iter().enumerate() {
        if bits & (1 << bit) != 0 {
            glyph.push(rect);
        }
    }
    glyph
}
