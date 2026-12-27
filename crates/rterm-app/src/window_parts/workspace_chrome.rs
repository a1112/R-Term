use rterm_render_core::{RenderCell, RenderStyle};
use rterm_terminal::Color;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::PaneRenderRect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopPaneHeaderTarget {
    Focus(rterm_core::PaneId),
    Close(rterm_core::PaneId),
}

/// Reserve one visible row per split pane. Tiny layouts keep the complete PTY
/// area until they can display a header and at least one terminal row.
pub(crate) fn reserve_desktop_pane_headers(panes: &mut [PaneRenderRect]) -> bool {
    if panes.len() < 2
        || panes
            .iter()
            .any(|pane| pane.rows < 2 || pane.columns == 0 || pane.row == u16::MAX)
    {
        return false;
    }
    for pane in panes {
        pane.row += 1;
        pane.rows -= 1;
    }
    true
}

pub(crate) fn desktop_pane_header_target(
    panes: &[PaneRenderRect],
    row: u16,
    column: u16,
) -> Option<DesktopPaneHeaderTarget> {
    let pane = panes.iter().find(|pane| {
        pane.row.checked_sub(1) == Some(row)
            && column >= pane.column
            && column < pane.column.saturating_add(pane.columns)
    })?;
    let close_width = if pane.columns >= 6 { 3 } else { 1 };
    if pane.columns > 1 && column >= pane.column.saturating_add(pane.columns - close_width) {
        Some(DesktopPaneHeaderTarget::Close(pane.pane_id))
    } else {
        Some(DesktopPaneHeaderTarget::Focus(pane.pane_id))
    }
}

/// The three controls that belong to the native workspace strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspaceChromeAction {
    Search,
    Split,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorkspaceChromeActionTarget {
    pub(crate) action: WorkspaceChromeAction,
    pub(crate) start_column: u16,
    pub(crate) end_column: u16,
}

pub(crate) struct PaneHeaderSpec<'a> {
    pub(crate) row: u16,
    pub(crate) column: u16,
    pub(crate) columns: u16,
    pub(crate) title: &'a str,
    pub(crate) shell: &'a str,
    pub(crate) cwd: &'a str,
    pub(crate) progress: &'a str,
    pub(crate) active: bool,
    pub(crate) attention: bool,
}

pub(crate) const ACTION_RESERVE_COLUMNS: u16 = 9;
pub(crate) const WORKSPACE_CHROME_ROWS: u16 = 2;

pub(crate) const GRAPHITE_TITLEBAR_COLOR: Color = Color::Rgb(0x19, 0x21, 0x25);
pub(crate) const GRAPHITE_TERMINAL_BACKGROUND: Color = Color::Rgb(0x0d, 0x12, 0x15);
pub(crate) const GRAPHITE_SEPARATOR: Color = Color::Rgb(0x35, 0x44, 0x49);
const GRAPHITE_ACTION_HOVER: Color = Color::Rgb(0x26, 0x33, 0x38);
const GRAPHITE_PANE_ACTIVE: Color = Color::Rgb(0x1a, 0x25, 0x26);
const GRAPHITE_PANE_INACTIVE: Color = Color::Rgb(0x14, 0x1b, 0x1e);
const GRAPHITE_STATUS: Color = Color::Rgb(0x14, 0x1a, 0x1d);
const GRAPHITE_FOREGROUND: Color = Color::Rgb(0xe3, 0xea, 0xe9);
const GRAPHITE_MUTED: Color = Color::Rgb(0x9a, 0xae, 0xb1);
const GRAPHITE_DIM: Color = Color::Rgb(0x80, 0x92, 0x97);
const GRAPHITE_ACCENT: Color = Color::Rgb(0x75, 0xe1, 0xc1);
const GRAPHITE_WARNING: Color = Color::Rgb(0xe8, 0xb7, 0x77);

pub(crate) fn frame_rows_for_layout(modern_tab_bar: bool, top_tab_bar_visible: bool) -> u16 {
    if modern_tab_bar && top_tab_bar_visible {
        WORKSPACE_CHROME_ROWS
    } else {
        0
    }
}

pub(crate) fn viewport_rows_for_chrome(terminal_rows: u16, chrome_enabled: bool) -> u16 {
    terminal_rows.saturating_add(u16::from(chrome_enabled))
}

pub(crate) fn cursor_opacity_for_workspace_overlay(overlay_active: bool, blink_alpha: u8) -> f32 {
    if overlay_active {
        0.0
    } else {
        f32::from(blink_alpha) / f32::from(u8::MAX)
    }
}

pub(crate) fn action_targets(
    columns: u16,
    right_reserved_columns: u16,
) -> [WorkspaceChromeActionTarget; 3] {
    let end = columns.saturating_sub(right_reserved_columns);
    let start = end.saturating_sub(ACTION_RESERVE_COLUMNS);
    [
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Search,
            start_column: start,
            end_column: start.saturating_add(3).min(end),
        },
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Split,
            start_column: start.saturating_add(3).min(end),
            end_column: start.saturating_add(6).min(end),
        },
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Settings,
            start_column: start.saturating_add(6).min(end),
            end_column: end,
        },
    ]
}

pub(crate) fn action_at_column(
    column: u16,
    columns: u16,
    right_reserved_columns: u16,
) -> Option<WorkspaceChromeAction> {
    action_targets(columns, right_reserved_columns)
        .into_iter()
        .find(|target| column >= target.start_column && column < target.end_column)
        .map(|target| target.action)
}

pub(crate) fn action_cells(
    row: u16,
    columns: u16,
    right_reserved_columns: u16,
    hovered: Option<WorkspaceChromeAction>,
) -> Vec<RenderCell> {
    let targets = action_targets(columns, right_reserved_columns);
    let mut cells = Vec::with_capacity(usize::from(ACTION_RESERVE_COLUMNS));
    for target in targets {
        let hovered = hovered == Some(target.action);
        let background = if hovered {
            GRAPHITE_ACTION_HOVER
        } else {
            GRAPHITE_TITLEBAR_COLOR
        };
        let span = target.end_column.saturating_sub(target.start_column);
        if span == 0 {
            continue;
        }
        let first = cells.len();
        let blank = styled_cell(
            row,
            target.start_column,
            ' ',
            GRAPHITE_FOREGROUND,
            background,
            false,
        );
        cells.extend((target.start_column..target.end_column).map(|column| {
            let mut cell = blank.clone();
            cell.column = column;
            cell
        }));

        // Use the same grapheme layout as pane labels. The search icon needs
        // two columns and must never overlap the neighboring hit target.
        let icon = match target.action {
            WorkspaceChromeAction::Search => "🔍",
            WorkspaceChromeAction::Split => "◫",
            WorkspaceChromeAction::Settings => "⚙",
        };
        let width = u16::try_from(icon.width()).expect("workspace icon width fits a column count");
        if let Some(spare) = span.checked_sub(width) {
            set_grapheme(
                &mut cells[first..],
                target.start_column + spare.div_ceil(2),
                icon,
                usize::from(width),
                if hovered {
                    GRAPHITE_ACCENT
                } else {
                    GRAPHITE_MUTED
                },
                background,
                false,
            );
        }
    }
    cells
}

pub(crate) fn pane_header_cells(spec: &PaneHeaderSpec<'_>) -> Vec<RenderCell> {
    if spec.columns == 0 {
        return Vec::new();
    }
    let background = if spec.active {
        GRAPHITE_PANE_ACTIVE
    } else {
        GRAPHITE_PANE_INACTIVE
    };
    let foreground = if spec.active {
        GRAPHITE_FOREGROUND
    } else {
        GRAPHITE_MUTED
    };
    let mut cells = pane_header_background(spec, foreground, background);
    let right = spec.column.saturating_add(spec.columns.saturating_sub(1));
    paint_pane_header_controls(&mut cells, spec, right, background);
    paint_pane_header_label(&mut cells, spec, right, foreground, background);
    cells
}

/// Split-pane chrome for the AppKit workspace, with the same dark palette as
/// its toolbar. The trailing cells form a distinct close target.
pub(crate) fn desktop_pane_header_cells(spec: &PaneHeaderSpec<'_>) -> Vec<RenderCell> {
    if spec.columns == 0 {
        return Vec::new();
    }
    let background = if spec.active {
        Color::Rgb(0x18, 0x27, 0x32)
    } else {
        Color::Rgb(0x12, 0x1a, 0x23)
    };
    let foreground = Color::Rgb(0xd6, 0xde, 0xeb);
    let muted = Color::Rgb(0xa0, 0xaf, 0xc0);
    let accent = Color::Rgb(0x41, 0xd9, 0xcf);
    let mut cells = pane_header_background(spec, foreground, background);
    if spec.active {
        set_cell(&mut cells, spec.column, '▏', accent, background, true);
    }
    if spec.columns >= 2 {
        let right = spec.column.saturating_add(spec.columns - 1);
        set_cell(&mut cells, right, '×', muted, background, false);
    }
    if spec.columns >= 3 {
        set_cell(
            &mut cells,
            spec.column.saturating_add(1),
            '•',
            Color::Rgb(0x90, 0xdb, 0xb5),
            background,
            true,
        );
        let label = pane_header_label(spec);
        let available = usize::from(spec.columns.saturating_sub(6));
        let mut offset = 0usize;
        for grapheme in label.graphemes(true) {
            let width = UnicodeWidthStr::width(grapheme).max(1);
            if offset.saturating_add(width) > available {
                break;
            }
            set_grapheme(
                &mut cells,
                spec.column.saturating_add(3).saturating_add(
                    u16::try_from(offset).unwrap_or(u16::MAX),
                ),
                grapheme,
                width,
                foreground,
                background,
                false,
            );
            offset += width;
        }
    }
    cells
}

fn pane_header_background(
    spec: &PaneHeaderSpec<'_>,
    foreground: Color,
    background: Color,
) -> Vec<RenderCell> {
    (0..spec.columns)
        .map(|offset| {
            styled_cell(
                spec.row,
                spec.column.saturating_add(offset),
                ' ',
                foreground,
                background,
                false,
            )
        })
        .collect()
}

fn paint_pane_header_controls(
    cells: &mut [RenderCell],
    spec: &PaneHeaderSpec<'_>,
    right: u16,
    background: Color,
) {
    if spec.columns >= 2 {
        set_cell(
            cells,
            spec.column,
            '▎',
            if spec.attention {
                GRAPHITE_WARNING
            } else if spec.active {
                GRAPHITE_ACCENT
            } else {
                GRAPHITE_SEPARATOR
            },
            background,
            true,
        );
        set_cell(
            cells,
            spec.column.saturating_add(1),
            '●',
            if spec.active {
                GRAPHITE_ACCENT
            } else {
                GRAPHITE_DIM
            },
            background,
            false,
        );
    }
    if spec.columns >= 5 {
        set_cell(
            cells,
            spec.column.saturating_add(3),
            '▣',
            GRAPHITE_MUTED,
            background,
            false,
        );
    }
    if spec.columns >= 4 {
        set_cell(
            cells,
            right.saturating_sub(1),
            '…',
            GRAPHITE_MUTED,
            background,
            false,
        );
        set_cell(cells, right, '×', GRAPHITE_DIM, background, false);
    }
}

fn paint_pane_header_label(
    cells: &mut [RenderCell],
    spec: &PaneHeaderSpec<'_>,
    right: u16,
    foreground: Color,
    background: Color,
) {
    let label_end = right.saturating_sub(3);
    if spec.column.saturating_add(5) >= label_end {
        return;
    }
    let label = pane_header_label(spec);
    let available = usize::from(label_end.saturating_sub(spec.column.saturating_add(5)));
    let mut offset = 0usize;
    for grapheme in label.graphemes(true) {
        let width = UnicodeWidthStr::width(grapheme).max(1);
        if offset.saturating_add(width) > available {
            break;
        }
        let cell_column = spec
            .column
            .saturating_add(5)
            .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        set_grapheme(
            cells,
            cell_column,
            grapheme,
            width,
            foreground,
            background,
            spec.active,
        );
        offset = offset.saturating_add(width);
    }
}

fn pane_header_label(spec: &PaneHeaderSpec<'_>) -> String {
    let title = compact_program_name(spec.title);
    let shell = compact_program_name(spec.shell);
    let mut label = String::new();
    push_label(&mut label, title.as_str());
    if !shell.is_empty() && shell != title {
        label.push_str(" · ");
        label.push_str(&shell);
    }
    if !spec.cwd.is_empty() {
        label.push_str("  ");
        label.push_str(&compact_path(spec.cwd));
    }
    if !spec.progress.is_empty() {
        label.push_str("  ");
        label.push_str(spec.progress);
    }
    label
}

pub(crate) fn status_cells(
    row: u16,
    columns: u16,
    domain: &str,
    shell: &str,
    terminal_columns: u16,
    terminal_rows: u16,
    renderer: &str,
) -> Vec<RenderCell> {
    if columns == 0 {
        return Vec::new();
    }
    let mut cells = (0..columns)
        .map(|column| styled_cell(row, column, ' ', GRAPHITE_MUTED, GRAPHITE_STATUS, false))
        .collect::<Vec<_>>();
    let left = format!("●  {domain}  {shell}");
    for (offset, ch) in left.chars().take(usize::from(columns)).enumerate() {
        set_cell(
            &mut cells,
            u16::try_from(offset).unwrap_or(u16::MAX),
            ch,
            if offset == 0 {
                GRAPHITE_ACCENT
            } else {
                GRAPHITE_MUTED
            },
            GRAPHITE_STATUS,
            offset == 0,
        );
    }
    let right = format!("{terminal_columns} × {terminal_rows}   UTF-8   {renderer}");
    let right_width = u16::try_from(right.chars().count()).unwrap_or(u16::MAX);
    let start = columns.saturating_sub(right_width.saturating_add(1));
    for (offset, ch) in right
        .chars()
        .take(usize::from(columns.saturating_sub(start)))
        .enumerate()
    {
        set_cell(
            &mut cells,
            start.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX)),
            ch,
            if right.ends_with(renderer) {
                GRAPHITE_FOREGROUND
            } else {
                GRAPHITE_MUTED
            },
            GRAPHITE_STATUS,
            false,
        );
    }
    cells
}

fn compact_path(path: &str) -> String {
    let path = path.trim();
    if path.chars().count() <= 28 {
        return path.to_owned();
    }
    let tail = path.rsplit_once('/').map_or(path, |(_, tail)| tail);
    format!("…/{tail}")
}

fn compact_program_name(program: &str) -> String {
    let program = program.trim();
    program
        .rsplit_once('/')
        .map_or(program, |(_, name)| name)
        .to_owned()
}

fn push_label(label: &mut String, value: &str) {
    if value.is_empty() {
        label.push_str("shell");
    } else {
        label.push_str(value);
    }
}

fn set_grapheme(
    cells: &mut [RenderCell],
    column: u16,
    grapheme: &str,
    width: usize,
    fg: Color,
    bg: Color,
    bold: bool,
) {
    let first_scalar = grapheme.chars().next().unwrap_or(' ');
    if let Some(cell) = cells.iter_mut().find(|cell| cell.column == column) {
        let mut leader = styled_cell(cell.row, column, first_scalar, fg, bg, bold);
        leader.text = grapheme.to_owned().into();
        leader.columns = u8::try_from(width.min(usize::from(u8::MAX))).unwrap_or(u8::MAX);
        *cell = leader;
    }
    for continuation_offset in 1..width {
        let continuation_column =
            column.saturating_add(u16::try_from(continuation_offset).unwrap_or(u16::MAX));
        if let Some(cell) = cells
            .iter_mut()
            .find(|cell| cell.column == continuation_column)
        {
            let mut continuation = styled_cell(cell.row, continuation_column, ' ', fg, bg, bold);
            continuation.text = "".into();
            continuation.columns = 0;
            continuation.continuation = true;
            *cell = continuation;
        }
    }
}

fn set_cell(cells: &mut [RenderCell], column: u16, ch: char, fg: Color, bg: Color, bold: bool) {
    if let Some(cell) = cells.iter_mut().find(|cell| cell.column == column) {
        *cell = styled_cell(cell.row, column, ch, fg, bg, bold);
    }
}

fn styled_cell(row: u16, column: u16, ch: char, fg: Color, bg: Color, bold: bool) -> RenderCell {
    RenderCell::new(row, column, ch.to_string()).with_style(RenderStyle {
        foreground: fg,
        background: bg,
        bold,
        ..RenderStyle::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_icons_stay_in_their_hit_targets_even_when_clipped() {
        for columns in 0_u16..=16 {
            let cells = action_cells(0, columns, 3, Some(WorkspaceChromeAction::Search));
            let available = columns.saturating_sub(3).min(ACTION_RESERVE_COLUMNS);
            assert_eq!(cells.len(), usize::from(available));
            assert!(
                cells
                    .windows(2)
                    .all(|pair| pair[0].column + 1 == pair[1].column)
            );
            assert!(
                cells
                    .iter()
                    .all(|cell| cell.column < columns.saturating_sub(3))
            );
            let search = cells.iter().find(|cell| cell.text.as_ref() == "🔍");
            assert_eq!(search.is_some(), available >= 2);
            if let Some(search) = search {
                assert_eq!(search.columns, 2);
                for column in [search.column, search.column + 1] {
                    assert_eq!(
                        action_at_column(column, columns, 3),
                        Some(WorkspaceChromeAction::Search)
                    );
                }
                assert!(
                    cells
                        .iter()
                        .any(|cell| cell.column == search.column + 1 && cell.continuation)
                );
            } else {
                assert!(cells.iter().all(|cell| !cell.continuation));
            }
        }
    }

    #[test]
    fn pane_menu_uses_a_single_ellipsis_next_to_the_close_button() {
        let cells = pane_header_cells(&PaneHeaderSpec {
            row: 0,
            column: 0,
            columns: 24,
            title: "shell",
            shell: "",
            cwd: "",
            progress: "",
            active: true,
            attention: false,
        });
        assert_eq!(cells[22].text.as_ref(), "…");
        assert_eq!(cells[22].columns, 1);
        assert_eq!(cells[23].text.as_ref(), "×");
    }
}
