//! What's selected on a page, and where a direction goes from there. Plain rules, no drawing.

use super::input::Act;
use std::collections::HashMap;

/// One stop on the way down a page: a line of things, or (with `columns`) a block of them.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub key: String,
    pub n: usize,
    /// 0: all in one line, however long.
    pub columns: usize,
    /// Which one is selected the first time.
    pub start: usize,
}

impl Row {
    pub fn line(key: impl Into<String>, n: usize) -> Row {
        Row { key: key.into(), n, ..Default::default() }
    }
    pub fn block(key: impl Into<String>, n: usize, columns: usize) -> Row {
        Row { key: key.into(), n, columns, start: 0 }
    }
    pub fn starting(self, start: usize) -> Row {
        Row { start, ..self }
    }
    fn width(&self) -> usize {
        if self.columns == 0 { usize::MAX } else { self.columns }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Moved {
    Yes,
    /// There's nothing further that way.
    Edge,
}

/// The selection of one page. Rows are known by name: when another one appears above (an answer
/// came in later), the selection stays on what was selected.
#[derive(Clone, Debug, Default)]
pub struct Focus {
    key: String,
    was: usize,
    cols: HashMap<String, usize>,
}

impl Focus {
    /// (row, thing in it), always one that exists, unless the page is empty.
    pub fn at(&mut self, rows: &[Row]) -> Option<(usize, usize)> {
        let known = rows.iter().position(|r| r.key == self.key && r.n > 0);
        let row = known.or_else(|| {
            // Its row is gone: the nearest one that isn't empty.
            let some = |i: &usize| rows[*i].n > 0;
            let from = if self.key.is_empty() { 0 } else { self.was.min(rows.len()) };
            (from..rows.len()).find(some).or_else(|| (0..from).rev().find(some))
        })?;
        // Before anything was pressed the first row counts, also when it comes in late.
        self.was = row;
        let r = &rows[row];
        Some((row, self.cols.get(&r.key).copied().unwrap_or(r.start).min(r.n - 1)))
    }

    pub fn set(&mut self, rows: &[Row], row: usize, col: usize) {
        self.key = rows[row].key.clone();
        self.was = row;
        self.cols.insert(self.key.clone(), col);
    }

    pub fn go(&mut self, rows: &[Row], a: Act) -> Moved {
        let Some((row, i)) = self.at(rows) else { return Moved::Edge };
        let (n, w) = (rows[row].n, rows[row].width());
        let to = match a {
            Act::Left if i % w > 0 => Some((row, i - 1)),
            Act::Right if i + 1 < n && (i + 1) % w != 0 => Some((row, i + 1)),
            Act::Up if i >= w => Some((row, i - w)),
            Act::Down if w < n && i / w < (n - 1) / w => Some((row, (i + w).min(n - 1))),
            Act::Up => (0..row).rev().find(|r| rows[*r].n > 0).map(|r| {
                // Into a block from below: its last line, not where it was left.
                let (n, w) = (rows[r].n, rows[r].width());
                (r, if w < n { ((n - 1) / w * w + i.min(w - 1)).min(n - 1) } else { self.col(rows, r) })
            }),
            Act::Down => (row + 1..rows.len()).find(|r| rows[*r].n > 0).map(|r| {
                let (n, w) = (rows[r].n, rows[r].width());
                (r, if w < n { self.col(rows, r) % w } else { self.col(rows, r) })
            }),
            _ => None,
        };
        let Some((r, c)) = to else { return Moved::Edge };
        self.set(rows, r, c);
        Moved::Yes
    }

    fn col(&self, rows: &[Row], r: usize) -> usize {
        self.cols.get(&rows[r].key).copied().unwrap_or(rows[r].start).min(rows[r].n - 1)
    }
}

/// How far to scroll so that `start..start + size` is in a view of `view`, with `margin` around it,
/// moving no more than needed.
pub fn keep_in_view(scroll: f32, start: f32, size: f32, view: f32, margin: f32) -> f32 {
    let (first, last) = (start + size + margin - view, start - margin);
    if first > last { last.max(0.0) } else { scroll.clamp(first.max(0.0), last.max(0.0)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Act::*;

    fn rows() -> Vec<Row> {
        vec![Row::line("hero", 3), Row::line("empty", 0), Row::line("next", 5), Row::block("all", 10, 4)]
    }

    #[test]
    fn rows_remember_their_place_and_empty_ones_are_skipped() {
        let (r, mut f) = (rows(), Focus::default());
        assert_eq!(f.at(&r), Some((0, 0)));
        assert_eq!(f.go(&r, Up), Moved::Edge);
        assert_eq!(f.go(&r, Left), Moved::Edge);
        f.go(&r, Right);
        f.go(&r, Down);
        assert_eq!(f.at(&r), Some((2, 0)));
        f.go(&r, Up);
        assert_eq!(f.at(&r), Some((0, 1)));
        f.go(&r, Right);
        assert_eq!(f.go(&r, Right), Moved::Edge);
    }

    #[test]
    fn a_block_is_walked_line_by_line() {
        let (r, mut f) = (rows(), Focus::default());
        f.set(&r, 3, 3);
        assert_eq!(f.go(&r, Right), Moved::Edge, "the end of a line isn't the start of the next");
        f.go(&r, Down);
        assert_eq!(f.at(&r), Some((3, 7)));
        f.go(&r, Down);
        assert_eq!(f.at(&r), Some((3, 9)), "the last line is short");
        assert_eq!(f.go(&r, Down), Moved::Edge);
        for _ in 0..3 {
            f.go(&r, Up);
        }
        assert_eq!(f.at(&r).unwrap().0, 2);
    }

    #[test]
    fn a_line_as_long_as_its_block_is_left_downwards() {
        let r = [Row::block("a", 4, 4), Row::line("b", 1)];
        let mut f = Focus::default();
        assert_eq!(f.go(&r, Down), Moved::Yes);
        assert_eq!(f.at(&r), Some((1, 0)));
    }

    #[test]
    fn late_rows_never_move_the_selection() {
        let mut f = Focus::default();
        let late = rows();
        assert_eq!(f.at(&late[2..]), Some((0, 0)));
        assert_eq!(f.at(&late), Some((0, 0)), "nothing pressed yet: the page's first row");
        f.go(&late[2..], Right);
        assert_eq!(f.at(&late), Some((2, 1)));
        // What was selected is gone (watched to its end): the nearest thing instead.
        assert_eq!(f.at(&late[..1]), Some((0, 0)));
        assert_eq!(f.at(&[]), None);
    }

    #[test]
    fn the_first_selection_can_be_further_in() {
        let r = [Row::line("episodes", 12).starting(7)];
        assert_eq!(Focus::default().at(&r), Some((0, 7)));
    }

    #[test]
    fn views_scroll_no_more_than_needed() {
        assert_eq!(keep_in_view(0.0, 100.0, 50.0, 500.0, 20.0), 0.0);
        assert_eq!(keep_in_view(0.0, 600.0, 50.0, 500.0, 20.0), 170.0);
        assert_eq!(keep_in_view(300.0, 100.0, 50.0, 500.0, 20.0), 80.0);
        assert_eq!(keep_in_view(300.0, 0.0, 50.0, 500.0, 20.0), 0.0);
        assert_eq!(keep_in_view(0.0, 900.0, 600.0, 500.0, 20.0), 880.0, "too large: its start");
    }
}
