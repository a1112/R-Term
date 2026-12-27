// The native editor shares PromptInputLine's modal input routing. It never
// starts a shell of its own and only submits a draft on an explicit Enter.
impl NativeWindowApp {
    fn enter_command_line(&mut self) {
        let pane = self.app_shell.active_pane_id();
        self.enter_prompt_input_line_mode(WindowPromptInputLineOptions {
            prompt: Some(" Command  > ".to_owned()),
            ..WindowPromptInputLineOptions::default()
        });
        if let Some(prompt) = &mut self.prompt_input_line {
            prompt.command_target = Some(pane);
        }
        self.refresh_prompt_input();
    }

    fn refresh_prompt_input(&mut self) {
        self.frame_needs_full_repaint = true;
        self.apply_window_title();
        self.update_ime_cursor_area();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn insert_prompt_text(&mut self, text: &str) {
        if let Some(prompt) = &mut self.prompt_input_line {
            prompt.insert(text);
            self.refresh_prompt_input();
        }
    }

    fn prompt_strip(&self) -> Option<PromptStrip<'_>> {
        let prompt = self.prompt_input_line.as_ref()?;
        let size = self.window_terminal_size_for_layout();
        if size.columns == 0 || size.rows == 0 {
            return None;
        }
        let row = self.terminal_frame_row_offset().saturating_add(
            size.rows
                .saturating_sub(u16::from(!self.workspace_chrome_enabled())),
        );
        Some(prompt.strip(
            row,
            size.columns,
            self.ime_preedit.as_deref().unwrap_or_default(),
        ))
    }
}

impl WindowPromptInputLine {
    fn insert(&mut self, text: &str) {
        // A paste is one editable line. CR/LF, escape sequences and other
        // control keys must not be passed on to the PTY as keystrokes.
        let clean: std::borrow::Cow<'_, str> = if text.chars().any(char::is_control) {
            text.replace("\r\n", "\n")
                .chars()
                .filter_map(|ch| match ch {
                    '\r' | '\n' | '\t' => Some(' '),
                    _ if ch.is_control() => None,
                    _ => Some(ch),
                })
                .collect::<String>()
                .into()
        } else {
            text.into()
        };
        self.input.insert_str(self.caret, &clean);
        self.caret += clean.len();
        self.snap_caret_forward();
    }

    fn snap_caret_forward(&mut self) {
        // Inserting a joiner or deleting a separator may merge the graphemes
        // on either side of the edit.
        if self.caret < self.input.len() {
            self.caret = self
                .input
                .grapheme_indices(true)
                .find(|(start, _)| *start >= self.caret)
                .map_or(self.input.len(), |(start, _)| start);
        }
    }

    fn edit(&mut self, key: NamedKey) {
        match key {
            NamedKey::Home => self.caret = 0,
            NamedKey::End => self.caret = self.input.len(),
            NamedKey::ArrowLeft | NamedKey::Backspace => {
                let Some((start, _)) = self.input[..self.caret].grapheme_indices(true).next_back()
                else {
                    return;
                };
                if key == NamedKey::Backspace {
                    self.input.replace_range(start..self.caret, "");
                }
                self.caret = start;
            }
            NamedKey::ArrowRight | NamedKey::Delete => {
                let Some(next) = self.input[self.caret..].graphemes(true).next() else {
                    return;
                };
                let end = self.caret + next.len();
                if key == NamedKey::Delete {
                    self.input.replace_range(self.caret..end, "");
                } else {
                    self.caret = end;
                }
            }
            _ => return,
        }
        if matches!(key, NamedKey::Backspace | NamedKey::Delete) {
            self.snap_caret_forward();
        }
    }

    fn strip<'a>(&'a self, row: u16, columns: u16, preedit: &'a str) -> PromptStrip<'a> {
        let (before, after) = self.input.split_at(self.caret);
        let hint = if self.command_target.is_some() && columns >= 60 {
            "  Enter run   Esc cancel "
        } else {
            ""
        };
        let end = usize::from(columns) - hint.len();
        let prefix = if UnicodeWidthStr::width(self.prompt.as_str()) + 4 < end {
            self.prompt.as_str()
        } else if end >= 4 {
            "> "
        } else {
            ""
        };
        // Reserve one cell for the caret. Walk backwards only as far as the
        // visible part of the line, even for a large pasted command.
        let mut used = UnicodeWidthStr::width(prefix);
        let mut start = before.len();
        let mut preedit_start = preedit.len();
        for (text, offset) in [(preedit, &mut preedit_start), (before, &mut start)] {
            for (index, grapheme) in text.grapheme_indices(true).rev() {
                let width = UnicodeWidthStr::width(grapheme).max(1);
                if used + width >= end {
                    break;
                }
                *offset = index;
                used += width;
            }
        }
        PromptStrip {
            row,
            columns,
            prefix,
            before: &before[start..],
            preedit: &preedit[preedit_start..],
            after,
            hint,
            caret: u16::try_from(used).unwrap_or_default(),
        }
    }
}

struct PromptStrip<'a> {
    row: u16,
    columns: u16,
    prefix: &'a str,
    before: &'a str,
    preedit: &'a str,
    after: &'a str,
    hint: &'static str,
    caret: u16,
}

impl PromptStrip<'_> {
    fn cells(&self) -> Vec<RenderCell> {
        let fg = Color::Rgb(0xe3, 0xea, 0xe9);
        let bg = Color::Rgb(0x14, 0x1b, 0x1e);
        let accent = Color::Rgb(0x75, 0xe1, 0xc1);
        let muted = Color::Rgb(0x9a, 0xae, 0xb1);
        let blank = ui_render_cell(self.row, 0, ' ', fg, bg, false);
        let mut cells: Vec<_> = (0..self.columns)
            .map(|column| {
                let mut cell = blank.clone();
                cell.column = column;
                cell
            })
            .collect();
        let end = cells.len() - self.hint.len();
        let mut column = 0;
        for (text, color, underline) in [
            (self.prefix, accent, false),
            (self.before, fg, false),
            (self.preedit, accent, true),
            ("│", accent, false),
            (self.after, fg, false),
        ] {
            for grapheme in text.graphemes(true) {
                let width = UnicodeWidthStr::width(grapheme).max(1);
                if column + width > end {
                    break;
                }
                let cell = &mut cells[column];
                cell.text = grapheme.into();
                cell.ch = grapheme.chars().next().unwrap_or(' ');
                cell.columns = u8::try_from(width).unwrap_or(u8::MAX);
                cell.foreground = color;
                if underline {
                    cell.underline = true;
                    cell.underline_style = UnderlineStyle::Single;
                }
                for continuation in &mut cells[column + 1..column + width] {
                    continuation.text = "".into();
                    continuation.columns = 0;
                    continuation.continuation = true;
                }
                column += width;
            }
        }
        for (cell, ch) in cells[end..].iter_mut().zip(self.hint.chars()) {
            *cell = ui_render_cell(self.row, cell.column, ch, muted, bg, false);
        }
        cells
    }
}
