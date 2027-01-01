//! Directional focus for remote controls and keyboards in web renderers.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// The candidate to focus when moving from `current`, or `None` at an edge.
/// Targets in line with the current one are preferred over nearer diagonal ones.
pub fn next(rects: &[Rect], current: usize, direction: Direction) -> Option<usize> {
    let from = *rects.get(current)?;
    let centre = |r: Rect| (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let (fx, fy) = centre(from);
    rects
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != current)
        .filter_map(|(index, &to)| {
            let (tx, ty) = centre(to);
            let (ahead, aside, overlaps) = match direction {
                Direction::Right => (
                    tx - fx,
                    ty - fy,
                    to.y < from.y + from.height && from.y < to.y + to.height,
                ),
                Direction::Left => (
                    fx - tx,
                    ty - fy,
                    to.y < from.y + from.height && from.y < to.y + to.height,
                ),
                Direction::Down => (
                    ty - fy,
                    tx - fx,
                    to.x < from.x + from.width && from.x < to.x + to.width,
                ),
                Direction::Up => (
                    fy - ty,
                    tx - fx,
                    to.x < from.x + from.width && from.x < to.x + to.width,
                ),
            };
            (ahead > 0.5).then(|| (index, (!overlaps, ahead + 2.0 * aside.abs())))
        })
        .min_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1)))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows: three tiles, then two.
    fn grid() -> Vec<Rect> {
        [
            (0.0, 0.0),
            (110.0, 0.0),
            (220.0, 0.0),
            (0.0, 160.0),
            (110.0, 160.0),
        ]
        .map(|(x, y)| Rect {
            x,
            y,
            width: 100.0,
            height: 150.0,
        })
        .to_vec()
    }

    #[test]
    fn moves_along_rows_and_columns() {
        assert_eq!(next(&grid(), 0, Direction::Right), Some(1));
        assert_eq!(next(&grid(), 1, Direction::Down), Some(4));
        assert_eq!(next(&grid(), 3, Direction::Up), Some(0));
    }

    #[test]
    fn reaches_a_shorter_row_and_stops_at_edges() {
        assert_eq!(next(&grid(), 2, Direction::Down), Some(4));
        assert_eq!(next(&grid(), 0, Direction::Left), None);
        assert_eq!(next(&grid(), 4, Direction::Down), None);
    }
}
