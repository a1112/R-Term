use std::sync::Arc;

use rterm_types::TerminalSize;

use crate::{Cell, RowCells, SequenceNo};

/// One visible terminal row and all metadata that must travel with it.
#[derive(Debug, Clone)]
pub struct GridRow {
    cells: Arc<RowCells>,
    wrapped: bool,
    last_change_seqno: SequenceNo,
}

impl GridRow {
    fn blank(columns: u16, cell: &Cell, seqno: SequenceNo) -> Self {
        Self {
            cells: Arc::new(RowCells {
                visible: vec![cell.clone(); usize::from(columns)],
                reflow_overflow: Vec::new(),
            }),
            wrapped: false,
            last_change_seqno: seqno,
        }
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells.visible
    }

    #[must_use]
    pub const fn is_wrapped(&self) -> bool {
        self.wrapped
    }

    #[must_use]
    pub const fn last_change_seqno(&self) -> SequenceNo {
        self.last_change_seqno
    }

    #[must_use]
    pub fn reflow_overflow(&self) -> &[Cell] {
        &self.cells.reflow_overflow
    }

    pub(crate) fn into_parts(self) -> (Arc<RowCells>, bool, SequenceNo) {
        (self.cells, self.wrapped, self.last_change_seqno)
    }

    fn resize_columns(&mut self, columns: u16, seqno: SequenceNo) {
        let cells = Arc::make_mut(&mut self.cells);
        cells.visible.resize(usize::from(columns), Cell::default());
        cells.reflow_overflow.clear();
        self.last_change_seqno = seqno;
    }
}

/// Visible terminal storage addressed by logical row and column.
#[derive(Debug, Clone)]
pub struct TerminalGrid {
    size: TerminalSize,
    rows: Vec<GridRow>,
}

impl TerminalGrid {
    #[must_use]
    pub fn new(size: TerminalSize) -> Self {
        Self::new_with_seqno(size, 1)
    }

    #[must_use]
    pub(crate) fn new_with_seqno(size: TerminalSize, seqno: SequenceNo) -> Self {
        Self::from_rows(size, seqno, std::iter::empty())
    }

    /// Adopt the visible cells, overflow and wrap flag of each reflowed row.
    /// Missing rows can share a blank allocation until the first write.
    pub(crate) fn from_rows(
        size: TerminalSize,
        seqno: SequenceNo,
        rows: impl Iterator<Item = (Vec<Cell>, Vec<Cell>, bool)>,
    ) -> Self {
        let rows = rows
            .take(usize::from(size.rows))
            .map(|(mut visible, reflow_overflow, wrapped)| {
                visible.resize(usize::from(size.columns), Cell::default());
                GridRow {
                    cells: Arc::new(RowCells {
                        visible,
                        reflow_overflow,
                    }),
                    wrapped,
                    last_change_seqno: seqno,
                }
            })
            .collect();
        let mut grid = Self { size, rows };
        grid.pad_blank_rows(seqno);
        grid
    }

    fn pad_blank_rows(&mut self, seqno: SequenceNo) {
        let height = usize::from(self.size.rows);
        if self.rows.len() < height {
            self.rows.resize(
                height,
                GridRow::blank(self.size.columns, &Cell::default(), seqno),
            );
        }
    }

    #[must_use]
    pub const fn size(&self) -> TerminalSize {
        self.size
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.size.cells()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.size.cells() == 0
    }

    #[must_use]
    pub fn get(&self, row: u16, column: u16) -> Option<&Cell> {
        self.rows
            .get(usize::from(row))
            .and_then(|row| row.cells().get(usize::from(column)))
    }

    /// Returns a renderer-neutral view of one viewport row and its row metadata.
    #[must_use]
    pub fn row(&self, row: u16) -> Option<&GridRow> {
        self.rows.get(usize::from(row))
    }

    pub fn set(&mut self, row: u16, column: u16, cell: Cell) -> bool {
        let Some(row) = self.rows.get_mut(usize::from(row)) else {
            return false;
        };
        let column = usize::from(column);
        if column >= row.cells().len() {
            return false;
        }

        let cells = Arc::make_mut(&mut row.cells);
        cells.visible[column] = cell;
        cells.reflow_overflow.clear();
        true
    }

    pub(crate) fn clear_row(&mut self, row: u16, blank: &Cell, seqno: SequenceNo) {
        let Some(row) = self.rows.get_mut(usize::from(row)) else {
            return;
        };
        // A shared row is about to be replaced in full. Do not copy old cells
        // just to discard them. An unshared row can reuse its allocation.
        if let Some(cells) = Arc::get_mut(&mut row.cells) {
            cells.visible.fill(blank.clone());
            cells.reflow_overflow.clear();
            row.wrapped = false;
            row.last_change_seqno = seqno;
        } else {
            *row = GridRow::blank(self.size.columns, blank, seqno);
        }
    }

    #[must_use]
    pub(crate) fn row_wrapped(&self, row: u16) -> bool {
        self.rows
            .get(usize::from(row))
            .is_some_and(GridRow::is_wrapped)
    }

    pub(crate) fn set_row_wrapped(&mut self, row: u16, wrapped: bool) {
        if let Some(row) = self.rows.get_mut(usize::from(row)) {
            row.wrapped = wrapped;
        }
    }

    #[must_use]
    pub(crate) fn row_last_change_seqno(&self, row: u16) -> Option<SequenceNo> {
        self.rows
            .get(usize::from(row))
            .map(GridRow::last_change_seqno)
    }

    pub(crate) fn set_row_last_change_seqno(&mut self, row: u16, seqno: SequenceNo) -> bool {
        let Some(row) = self.rows.get_mut(usize::from(row)) else {
            return false;
        };
        row.last_change_seqno = seqno;
        true
    }

    #[must_use]
    pub(crate) fn cells_with_reflow_overflow(&self, row: u16) -> Vec<Cell> {
        let Some(row) = self.rows.get(usize::from(row)) else {
            return Vec::new();
        };
        row.cells.with_reflow_overflow()
    }

    pub(crate) fn set_reflow_overflow(&mut self, row: u16, overflow: Vec<Cell>) {
        if let Some(row) = self.rows.get_mut(usize::from(row)) {
            Arc::make_mut(&mut row.cells).reflow_overflow = overflow;
        }
    }

    pub fn resize(&mut self, size: TerminalSize) {
        let new_row_seqno = self
            .rows
            .iter()
            .map(GridRow::last_change_seqno)
            .max()
            .unwrap_or(1);
        self.resize_with_seqno(size, new_row_seqno);
    }

    pub(crate) fn resize_with_seqno(&mut self, size: TerminalSize, new_row_seqno: SequenceNo) {
        self.rows.truncate(usize::from(size.rows));
        if self.size.columns != size.columns {
            for row in &mut self.rows {
                row.resize_columns(size.columns, new_row_seqno);
            }
        }
        self.size = size;
        self.pad_blank_rows(new_row_seqno);
    }

    pub(crate) fn scroll_up_rows(
        &mut self,
        top: u16,
        bottom: u16,
        count: u16,
        blank: &Cell,
        seqno: SequenceNo,
    ) -> Vec<GridRow> {
        let capacity = usize::from(count).min(self.rows.len());
        let mut exiting = Vec::with_capacity(capacity);
        self.rotate_up_rows(top, bottom, count, blank, seqno, |row| exiting.push(row));
        exiting
    }

    pub(crate) fn scroll_up_rows_discarding(
        &mut self,
        top: u16,
        bottom: u16,
        count: u16,
        blank: &Cell,
        seqno: SequenceNo,
    ) {
        self.rotate_up_rows(top, bottom, count, blank, seqno, drop);
    }

    fn rotate_up_rows(
        &mut self,
        top: u16,
        bottom: u16,
        count: u16,
        blank: &Cell,
        seqno: SequenceNo,
        mut consume_exiting: impl FnMut(GridRow),
    ) {
        let columns = self.size.columns;
        let Some(rows) = self.row_region_mut(top, bottom) else {
            return;
        };
        let count = usize::from(count).min(rows.len());
        if count == 0 {
            return;
        }

        rows.rotate_left(count);
        let first_exiting = rows.len() - count;
        for row in &mut rows[first_exiting..] {
            consume_exiting(std::mem::replace(
                row,
                GridRow::blank(columns, blank, seqno),
            ));
        }
    }

    pub(crate) fn scroll_down_rows(
        &mut self,
        top: u16,
        bottom: u16,
        count: u16,
        blank: &Cell,
        seqno: SequenceNo,
    ) {
        let columns = self.size.columns;
        let Some(rows) = self.row_region_mut(top, bottom) else {
            return;
        };
        let count = usize::from(count).min(rows.len());
        if count == 0 {
            return;
        }

        rows.rotate_right(count);
        for row in &mut rows[..count] {
            *row = GridRow::blank(columns, blank, seqno);
        }
    }

    fn row_region_mut(&mut self, top: u16, bottom: u16) -> Option<&mut [GridRow]> {
        if top > bottom || bottom >= self.size.rows {
            return None;
        }
        self.rows.get_mut(usize::from(top)..=usize::from(bottom))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn tagged_grid() -> TerminalGrid {
        let mut grid = TerminalGrid::new_with_seqno(TerminalSize::new(2, 5), 1);
        for row in 0..5 {
            let mut first = Cell::with_char(char::from(b'A' + u8::try_from(row).unwrap()));
            first.foreground = Color::Indexed(u8::try_from(row).unwrap());
            assert!(grid.set(row, 0, first));
            grid.set_reflow_overflow(
                row,
                vec![Cell::with_char(char::from(
                    b'a' + u8::try_from(row).unwrap(),
                ))],
            );
            grid.set_row_wrapped(row, row % 2 == 1);
            assert!(grid.set_row_last_change_seqno(row, 10 + usize::from(row)));
        }
        grid
    }

    fn row_snapshot(grid: &TerminalGrid, row: u16) -> (Vec<Cell>, bool, SequenceNo) {
        (
            grid.cells_with_reflow_overflow(row),
            grid.row_wrapped(row),
            grid.row_last_change_seqno(row).unwrap(),
        )
    }

    #[test]
    fn public_row_view_exposes_cells_wrap_and_change_identity() {
        let grid = tagged_grid();

        let row = grid.row(1).expect("second row");

        assert_eq!(row.cells()[0].primary_char(), 'B');
        assert!(row.is_wrapped());
        assert_eq!(row.last_change_seqno(), 11);
        assert!(grid.row(5).is_none());
    }

    #[test]
    fn reflow_adopts_owned_buffers_and_shares_only_the_untouched_padding() {
        let visible = vec![Cell::with_char('a'), Cell::with_char('b')];
        let overflow = vec![Cell::with_char('c')];
        let allocations = (visible.as_ptr(), overflow.as_ptr());
        let mut grid = TerminalGrid::from_rows(
            TerminalSize::new(2, 3),
            16,
            std::iter::once((visible, overflow, true)),
        );
        let first = grid.row(0).unwrap();
        assert_eq!(first.cells().as_ptr(), allocations.0);
        assert_eq!(first.reflow_overflow().as_ptr(), allocations.1);
        assert!(first.is_wrapped());
        assert_eq!(first.last_change_seqno(), 16);
        let padding = grid.row(2).unwrap().cells().as_ptr();
        assert_eq!(grid.row(1).unwrap().cells().as_ptr(), padding);
        assert!(grid.set(1, 0, Cell::with_char('z')));
        assert!(grid.get(2, 0).unwrap().is_blank());
        assert_ne!(grid.row(1).unwrap().cells().as_ptr(), padding);
        assert_eq!(grid.row(2).unwrap().cells().as_ptr(), padding);
        assert_eq!(grid.row_last_change_seqno(2), Some(16));
    }

    #[test]
    fn snapshot_detaches_only_the_row_written_and_keeps_its_overflow() {
        let mut grid = tagged_grid();
        let saved = grid.clone();
        let shares_row = |grid: &TerminalGrid, row| {
            std::ptr::eq(
                grid.row(row).unwrap().cells(),
                saved.row(row).unwrap().cells(),
            )
        };

        assert!((0..5).all(|row| shares_row(&grid, row)));
        assert!(!grid.set(1, 2, Cell::default()));
        grid.set_row_wrapped(1, false);
        assert!(grid.set_row_last_change_seqno(1, 42));
        assert!(shares_row(&grid, 1));
        assert!(saved.row_wrapped(1));
        assert_eq!(saved.row_last_change_seqno(1), Some(11));

        assert!(grid.set(1, 0, Cell::with_char('z')));
        assert!(!shares_row(&grid, 1));
        assert!([0, 2, 3, 4].into_iter().all(|row| shares_row(&grid, row)));
        assert_eq!(grid.get(1, 0).unwrap().primary_char(), 'z');
        assert!(grid.row(1).unwrap().reflow_overflow().is_empty());
        assert_eq!(saved.get(1, 0).unwrap().primary_char(), 'B');
        assert_eq!(
            saved.row(1).unwrap().reflow_overflow()[0].primary_char(),
            'b'
        );
    }

    #[test]
    fn resizing_preserves_snapshots_and_reuses_rows_at_the_same_width() {
        let mut grid = tagged_grid();
        let saved = grid.clone();
        let held = saved.row(0).unwrap();
        grid.resize(TerminalSize::new(2, 3));
        assert!(std::ptr::eq(held.cells(), grid.row(0).unwrap().cells()));
        grid.set_reflow_overflow(1, vec![Cell::with_char('y')]);
        assert_eq!(
            saved.row(1).unwrap().reflow_overflow()[0].primary_char(),
            'b'
        );
        grid.resize(TerminalSize::new(3, 3));
        assert_eq!(grid.row(0).unwrap().cells().len(), 3);
        assert!(grid.row(0).unwrap().reflow_overflow().is_empty());
        assert_eq!(held.cells().len(), 2);
        assert_eq!(held.reflow_overflow()[0].primary_char(), 'a');
        assert_eq!(saved.size(), TerminalSize::new(2, 5));
    }

    #[test]
    fn clearing_a_shared_row_preserves_the_snapshot_and_reuses_exclusive_storage() {
        let mut grid = tagged_grid();
        let saved = grid.clone();
        let original = row_snapshot(&saved, 1);
        let blank = styled_blank();
        grid.clear_row(1, &blank, 70);
        assert_eq!(row_snapshot(&grid, 1), (vec![blank; 2], false, 70));
        assert_eq!(row_snapshot(&saved, 1), original);

        let allocation = grid.row(1).unwrap().cells().as_ptr();
        grid.clear_row(1, &Cell::default(), 71);
        assert_eq!(grid.row(1).unwrap().cells().as_ptr(), allocation);
        assert_eq!(
            row_snapshot(&grid, 1),
            (vec![Cell::default(); 2], false, 71)
        );
    }

    fn styled_blank() -> Cell {
        Cell {
            background: Color::Indexed(9),
            bold: true,
            ..Cell::default()
        }
    }

    #[test]
    fn row_rotation_moves_complete_rows_without_copying_owned_cells() {
        let mut grid = TerminalGrid::new_with_seqno(TerminalSize::new(1, 3), 1);
        let hyperlink = "https://example.test/row-owned-allocation".repeat(4);
        let mut cell = Cell::with_char('x');
        cell.hyperlink = Some(hyperlink.into());
        assert!(grid.set(0, 0, cell));
        grid.set_row_wrapped(0, true);
        grid.set_reflow_overflow(0, vec![Cell::with_char('界')]);
        assert!(grid.set_row_last_change_seqno(0, 99));
        let allocation = grid
            .get(0, 0)
            .and_then(|cell| cell.hyperlink.as_ref())
            .map(|hyperlink| hyperlink.as_ptr())
            .unwrap();

        let exiting = grid.scroll_up_rows(0, 2, 1, &Cell::default(), 100);

        assert_eq!(exiting.len(), 1);
        assert_eq!(exiting[0].cells()[0].primary_char(), 'x');
        assert!(exiting[0].is_wrapped());
        assert_eq!(exiting[0].last_change_seqno(), 99);
        assert_eq!(
            exiting[0].cells()[0].hyperlink.as_ref().unwrap().as_ptr(),
            allocation
        );
        assert_eq!(exiting[0].reflow_overflow()[0].primary_char(), '界');
    }

    #[test]
    fn scroll_down_row_rotation_covers_partial_full_overcount_and_noop_regions() {
        let blank = styled_blank();

        let mut partial = tagged_grid();
        let original = (0..5)
            .map(|row| row_snapshot(&partial, row))
            .collect::<Vec<_>>();
        partial.scroll_down_rows(1, 3, 1, &blank, 99);
        assert_eq!(row_snapshot(&partial, 0), original[0]);
        assert_eq!(row_snapshot(&partial, 2), original[1]);
        assert_eq!(row_snapshot(&partial, 3), original[2]);
        assert_eq!(row_snapshot(&partial, 4), original[4]);
        assert_eq!(
            row_snapshot(&partial, 1),
            (vec![blank.clone(), blank.clone()], false, 99)
        );

        for count in [3, 9] {
            let mut full_or_overcount = tagged_grid();
            full_or_overcount.scroll_down_rows(1, 3, count, &blank, 99);
            for row in 1..=3 {
                assert_eq!(
                    row_snapshot(&full_or_overcount, row),
                    (vec![blank.clone(), blank.clone()], false, 99),
                    "count={count}, row={row}"
                );
            }
            assert_eq!(row_snapshot(&full_or_overcount, 0), original[0]);
            assert_eq!(row_snapshot(&full_or_overcount, 4), original[4]);
        }

        for (top, bottom, count) in [(1, 3, 0), (3, 1, 1), (1, 5, 1)] {
            let mut noop = tagged_grid();
            noop.scroll_down_rows(top, bottom, count, &blank, 99);
            assert_eq!(
                (0..5)
                    .map(|row| row_snapshot(&noop, row))
                    .collect::<Vec<_>>(),
                original,
                "top={top}, bottom={bottom}, count={count}"
            );
        }
    }

    #[test]
    fn discard_scroll_up_rotates_rows_without_returning_an_exiting_vec() {
        let mut grid = tagged_grid();
        let blank = styled_blank();
        let original = (0..5)
            .map(|row| row_snapshot(&grid, row))
            .collect::<Vec<_>>();

        let (): () = grid.scroll_up_rows_discarding(1, 3, 1, &blank, 99);

        assert_eq!(row_snapshot(&grid, 0), original[0]);
        assert_eq!(row_snapshot(&grid, 1), original[2]);
        assert_eq!(row_snapshot(&grid, 2), original[3]);
        assert_eq!(row_snapshot(&grid, 4), original[4]);
        assert_eq!(
            row_snapshot(&grid, 3),
            (vec![blank.clone(), blank], false, 99)
        );
    }
}
