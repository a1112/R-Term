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

// The default Windows monospace fonts lack U+2315. Keep a compact set for
// small windows and use explicit labels when the tab strip has room.
fn action_width(columns: u16) -> u16 {
    if cfg!(windows) && columns >= 80 { 7 } else { 3 }
}

pub(crate) fn action_reserve_columns(columns: u16) -> u16 {
    action_width(columns) * 3
}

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
    let width = action_width(columns);
    let start = end.saturating_sub(action_reserve_columns(columns));
    [
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Search,
            start_column: start,
            end_column: start.saturating_add(width).min(end),
        },
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Split,
            start_column: start.saturating_add(width).min(end),
            end_column: start.saturating_add(2 * width).min(end),
        },
        WorkspaceChromeActionTarget {
            action: WorkspaceChromeAction::Settings,
            start_column: start.saturating_add(2 * width).min(end),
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
    let labels = if action_width(columns) == 7 {
        [" Find  ", " Split ", " Menu  "]
    } else if cfg!(windows) {
        [" / ", " ◫ ", " ⚙ "]
    } else {
        [" ⌕ ", " ◫ ", " ⚙ "]
    };
    let mut cells = Vec::with_capacity(usize::from(action_reserve_columns(columns)));
    for (label, target) in labels.into_iter().zip(targets) {
        let hovered = hovered == Some(target.action);
        let background = if hovered {
            GRAPHITE_ACTION_HOVER
        } else {
            GRAPHITE_TITLEBAR_COLOR
        };
        for (column, ch) in (target.start_column..target.end_column).zip(label.chars()) {
            cells.push(styled_cell(
                row,
                column,
                ch,
                if hovered {
                    GRAPHITE_ACCENT
                } else {
                    GRAPHITE_MUTED
                },
                background,
                false,
            ));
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

/// Split-pane chrome for the `AppKit` workspace, with the same dark palette as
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
                spec.column
                    .saturating_add(3)
                    .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX)),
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
    blank_strip(spec.row, spec.column, spec.columns, foreground, background)
}

fn blank_strip(row: u16, start: u16, columns: u16, fg: Color, bg: Color) -> Vec<RenderCell> {
    // Share blank text and style allocations for the entire strip.
    let blank = styled_cell(row, start, ' ', fg, bg, false);
    (0..columns)
        .map(|offset| {
            let mut cell = blank.clone();
            cell.column = start.saturating_add(offset);
            cell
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
            if cfg!(windows) { '…' } else { '⋯' },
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

const COMMAND_LABEL: &str = " >_ Command ";

pub(crate) fn command_columns(columns: u16) -> Option<std::ops::Range<u16>> {
    let width = u16::try_from(COMMAND_LABEL.len()).ok()?;
    let start = columns.checked_sub(width)? / 2;
    // Leave room for both the shell label and the right-aligned metrics.
    (start >= 30).then_some(start..start + width)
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
    let mut cells = blank_strip(row, 0, columns, GRAPHITE_MUTED, GRAPHITE_STATUS);
    let left = format!("●  {domain}  {}", compact_program_name(shell));
    let command = command_columns(columns);
    let left_limit = command.as_ref().map_or(columns, |range| range.start - 1);
    for (offset, ch) in left.chars().take(usize::from(left_limit)).enumerate() {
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
    if let Some(range) = command {
        for (column, ch) in range.zip(COMMAND_LABEL.chars()) {
            set_cell(
                &mut cells,
                column,
                ch,
                GRAPHITE_ACCENT,
                GRAPHITE_ACTION_HOVER,
                true,
            );
        }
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
            GRAPHITE_FOREGROUND,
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
    let tail = path.rsplit_once(['/', '\\']).map_or(path, |(_, tail)| tail);
    format!("…/{tail}")
}

fn compact_program_name(program: &str) -> String {
    let program = program.trim();
    program
        .rsplit_once(['/', '\\'])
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

// Pane headers can begin at a nonzero column in a split window. Each strip
// is contiguous, so painting a label needs no per-character linear search.
fn strip_cell(cells: &mut [RenderCell], column: u16) -> Option<&mut RenderCell> {
    let offset = column.checked_sub(cells.first()?.column)?;
    cells.get_mut(usize::from(offset))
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
    if let Some(cell) = strip_cell(cells, column) {
        let mut leader = styled_text(cell.row, column, grapheme, fg, bg, bold);
        leader.columns = u8::try_from(width.min(usize::from(u8::MAX))).unwrap_or(u8::MAX);
        *cell = leader;
    }
    for continuation_offset in 1..width {
        let continuation_column =
            column.saturating_add(u16::try_from(continuation_offset).unwrap_or(u16::MAX));
        if let Some(cell) = strip_cell(cells, continuation_column) {
            let mut continuation = styled_text(cell.row, continuation_column, "", fg, bg, bold);
            continuation.continuation = true;
            *cell = continuation;
        }
    }
}

fn set_cell(cells: &mut [RenderCell], column: u16, ch: char, fg: Color, bg: Color, bold: bool) {
    if let Some(cell) = strip_cell(cells, column) {
        *cell = styled_cell(cell.row, column, ch, fg, bg, bold);
    }
}

fn styled_cell(row: u16, column: u16, ch: char, fg: Color, bg: Color, bold: bool) -> RenderCell {
    styled_text(row, column, ch.encode_utf8(&mut [0; 4]), fg, bg, bold)
}

fn styled_text(row: u16, column: u16, text: &str, fg: Color, bg: Color, bold: bool) -> RenderCell {
    RenderCell::new(row, column, text).with_style(RenderStyle {
        foreground: fg,
        background: bg,
        bold,
        ..RenderStyle::default()
    })
}
