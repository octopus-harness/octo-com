use std::path::PathBuf;

use crossterm::event::KeyCode;

use crate::config::TuiLaunchMode;
use crate::models::CommandDoc;
use crate::store::CommandStore;
use crate::vars::Vars;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    CommandList,
    Detail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    PreviewMerged,
    PreviewTemplate,
    Raw,
}

impl ViewMode {
    pub fn toggle(self) -> Self {
        match self {
            ViewMode::PreviewMerged => ViewMode::PreviewTemplate,
            ViewMode::PreviewTemplate => ViewMode::Raw,
            ViewMode::Raw => ViewMode::PreviewMerged,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::PreviewMerged => "Preview (Merged)",
            ViewMode::PreviewTemplate => "Preview (Template)",
            ViewMode::Raw => "Raw",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Insert,
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKeyResult {
    Consumed,
    CloseModal,
    Unhandled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInput {
    pub value: String,
    pub cursor: usize, // char index
    pub mode: InputMode,
    pub pending_op: Option<char>,
}

impl TextInput {
    pub fn new(initial: impl Into<String>) -> Self {
        let value = initial.into();
        let cursor = value.chars().count();
        Self {
            value,
            cursor,
            mode: InputMode::Insert,
            pending_op: None,
        }
    }

    pub fn char_len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or_else(|| self.value.len())
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        let len = self.char_len();
        if self.cursor < len {
            self.cursor += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.char_len();
    }

    pub fn move_word_forward(&mut self) {
        let chars: Vec<char> = self.value.chars().collect();
        let len = chars.len();
        let mut i = self.cursor;
        while i < len && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < len && chars[i].is_whitespace() {
            i += 1;
        }
        self.cursor = i;
    }

    pub fn move_word_backward(&mut self) {
        let chars: Vec<char> = self.value.chars().collect();
        let mut i = self.cursor.min(chars.len());
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.cursor = i;
    }

    pub fn insert_char(&mut self, c: char) {
        let idx = self.byte_index(self.cursor);
        self.value.insert(idx, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            let start = self.byte_index(self.cursor - 1);
            let end = self.byte_index(self.cursor);
            self.value.replace_range(start..end, "");
            self.cursor -= 1;
        }
    }

    pub fn delete_at_cursor(&mut self) {
        if self.cursor < self.char_len() {
            let start = self.byte_index(self.cursor);
            let end = self.byte_index(self.cursor + 1);
            self.value.replace_range(start..end, "");
        }
    }

    pub fn delete_range(&mut self, from_char: usize, to_char: usize) {
        let len = self.char_len();
        let from = from_char.min(len);
        let to = to_char.min(len);
        if from < to {
            let start = self.byte_index(from);
            let end = self.byte_index(to);
            self.value.replace_range(start..end, "");
            self.cursor = from;
        }
    }

    pub fn replace_at_cursor(&mut self, c: char) {
        if self.cursor < self.char_len() {
            let start = self.byte_index(self.cursor);
            let end = self.byte_index(self.cursor + 1);
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            self.value.replace_range(start..end, s);
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> InputKeyResult {
        match self.mode {
            InputMode::Insert => match code {
                KeyCode::Esc => {
                    self.mode = InputMode::Normal;
                    InputKeyResult::Consumed
                }
                KeyCode::Left => {
                    self.move_left();
                    InputKeyResult::Consumed
                }
                KeyCode::Right => {
                    self.move_right();
                    InputKeyResult::Consumed
                }
                KeyCode::Home => {
                    self.move_home();
                    InputKeyResult::Consumed
                }
                KeyCode::End => {
                    self.move_end();
                    InputKeyResult::Consumed
                }
                KeyCode::Backspace => {
                    self.backspace();
                    InputKeyResult::Consumed
                }
                KeyCode::Delete => {
                    self.delete_at_cursor();
                    InputKeyResult::Consumed
                }
                KeyCode::Char(c) => {
                    self.insert_char(c);
                    InputKeyResult::Consumed
                }
                _ => InputKeyResult::Unhandled,
            },
            InputMode::Normal => {
                if let Some(op) = self.pending_op.take() {
                    return match op {
                        'r' => {
                            if let KeyCode::Char(c) = code {
                                self.replace_at_cursor(c);
                            }
                            InputKeyResult::Consumed
                        }
                        'd' => {
                            match code {
                                KeyCode::Char('d') => {
                                    self.value.clear();
                                    self.cursor = 0;
                                }
                                KeyCode::Char('w') => {
                                    let from = self.cursor;
                                    self.move_word_forward();
                                    let to = self.cursor;
                                    self.delete_range(from, to);
                                }
                                KeyCode::Char('b') => {
                                    let to = self.cursor;
                                    self.move_word_backward();
                                    let from = self.cursor;
                                    self.delete_range(from, to);
                                }
                                KeyCode::Char('$') | KeyCode::End => {
                                    let from = self.cursor;
                                    let to = self.char_len();
                                    self.delete_range(from, to);
                                }
                                KeyCode::Char('0') | KeyCode::Home => {
                                    let to = self.cursor;
                                    self.delete_range(0, to);
                                }
                                _ => {}
                            }
                            InputKeyResult::Consumed
                        }
                        _ => InputKeyResult::Consumed,
                    };
                }

                match code {
                    KeyCode::Esc => InputKeyResult::CloseModal,
                    KeyCode::Char('h') | KeyCode::Left => {
                        self.move_left();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        self.move_right();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('0') | KeyCode::Home => {
                        self.move_home();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('$') | KeyCode::End => {
                        self.move_end();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('w') => {
                        self.move_word_forward();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('b') => {
                        self.move_word_backward();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        self.delete_at_cursor();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('d') => {
                        self.pending_op = Some('d');
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('D') => {
                        let from = self.cursor;
                        let to = self.char_len();
                        self.delete_range(from, to);
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('r') => {
                        self.pending_op = Some('r');
                        InputKeyResult::Consumed
                    }
                    KeyCode::Backspace => {
                        self.move_left();
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('i') => {
                        self.mode = InputMode::Insert;
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('a') => {
                        self.move_right();
                        self.mode = InputMode::Insert;
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('I') => {
                        self.move_home();
                        self.mode = InputMode::Insert;
                        InputKeyResult::Consumed
                    }
                    KeyCode::Char('A') => {
                        self.move_end();
                        self.mode = InputMode::Insert;
                        InputKeyResult::Consumed
                    }
                    _ => InputKeyResult::Unhandled,
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    Search {
        input: TextInput,
    },
    CreateCommand {
        name_input: TextInput,
        category_input: TextInput,
        args_input: TextInput,
        desc_input: TextInput,
        tool_use_allowed: bool,
        focus_field: usize, // 0: Name, 1: Category, 2: Args, 3: Description, 4: ToolUse checkbox
    },
    EditHeader {
        original_name: String,
        name_input: TextInput,
        category_input: TextInput,
        args_input: TextInput,
        desc_input: TextInput,
        focus_field: usize, // 0: Name, 1: Category, 2: Args, 3: Description
    },
    QuickAppend {
        content_input: TextInput,
        as_step: bool,
        focus_field: usize, // 0: Content, 1: as_step checkbox
    },
    ConfirmDelete {
        name: String,
        filename: String,
    },
    Help,
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceStats {
    pub total_commands: usize,
    pub valid_headers: usize,
    pub total_steps: usize,
    pub total_lines: usize,
}

pub struct App {
    pub store: CommandStore,
    pub vars: Vars,
    pub launch_mode: TuiLaunchMode,
    pub all_commands: Vec<CommandDoc>,
    pub filtered_commands: Vec<CommandDoc>,
    pub selected_index: usize,
    pub focused_pane: Pane,
    pub view_mode: ViewMode,
    pub detail_scroll: usize,
    pub search_query: Option<String>,
    pub modal: Option<Modal>,
    pub status: Option<(String, bool)>,
    pub stats: WorkspaceStats,
    pub should_quit: bool,
    pub pending_editor: Option<PathBuf>,
    pub stdout_on_exit: Option<String>,
}

impl App {
    pub fn new(commands_dir: PathBuf, launch_mode: TuiLaunchMode) -> Self {
        let store = CommandStore::new(commands_dir);
        let vars = Vars::load();
        let initial_modal = match launch_mode {
            TuiLaunchMode::CreateModal => Some(Modal::CreateCommand {
                name_input: TextInput::new(""),
                category_input: TextInput::new(""),
                args_input: TextInput::new("-"),
                desc_input: TextInput::new(""),
                tool_use_allowed: true,
                focus_field: 0,
            }),
            _ => None,
        };

        let mut app = Self {
            store,
            vars,
            launch_mode,
            all_commands: Vec::new(),
            filtered_commands: Vec::new(),
            selected_index: 0,
            focused_pane: Pane::CommandList,
            view_mode: ViewMode::PreviewMerged,
            detail_scroll: 0,
            search_query: None,
            modal: initial_modal,
            status: None,
            stats: WorkspaceStats::default(),
            should_quit: false,
            pending_editor: None,
            stdout_on_exit: None,
        };
        app.reload(None);
        app
    }

    pub fn current_command(&self) -> Option<&CommandDoc> {
        self.filtered_commands.get(self.selected_index)
    }

    pub fn reload(&mut self, select_name: Option<&str>) {
        self.vars = Vars::load();
        let prev_name = select_name
            .map(ToOwned::to_owned)
            .or_else(|| self.current_command().map(|c| c.name.clone()));

        match self.store.list_commands() {
            Ok(docs) => {
                self.all_commands = docs;
                self.recompute_stats();
                self.apply_filter(prev_name.as_deref());
            }
            Err(e) => {
                self.set_error(format!("Failed to load commands: {}", e));
            }
        }
    }

    fn recompute_stats(&mut self) {
        let total_commands = self.all_commands.len();
        let valid_headers = self
            .all_commands
            .iter()
            .filter(|c| c.has_valid_header)
            .count();
        let total_steps = self.all_commands.iter().map(|c| c.step_count()).sum();
        let total_lines = self
            .all_commands
            .iter()
            .map(|c| c.raw_content.lines().count())
            .sum();

        self.stats = WorkspaceStats {
            total_commands,
            valid_headers,
            total_steps,
            total_lines,
        };
    }

    fn apply_filter(&mut self, select_name: Option<&str>) {
        if let Some(q) = &self.search_query {
            let needle = q.to_lowercase();
            self.filtered_commands = self
                .all_commands
                .iter()
                .filter(|c| {
                    c.name.to_lowercase().contains(&needle)
                        || c.display_description().to_lowercase().contains(&needle)
                        || c.display_category().to_lowercase().contains(&needle)
                        || c.display_args()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&needle)
                        || c.body.to_lowercase().contains(&needle)
                })
                .cloned()
                .collect();
        } else {
            self.filtered_commands = self.all_commands.clone();
        }

        if let Some(target) = select_name {
            if let Some(pos) = self
                .filtered_commands
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(target))
            {
                self.selected_index = pos;
                return;
            }
        }

        if self.selected_index >= self.filtered_commands.len() {
            self.selected_index = self.filtered_commands.len().saturating_sub(1);
        }
    }

    pub fn set_info(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), false));
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), true));
    }

    pub fn complete_external_editor(&mut self) {
        let edited_path = self.pending_editor.take();
        self.reload(None);
        if let Some(path) = edited_path {
            if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
                self.set_info(format!("Reloaded {}", fname));
            }
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) {
        if self.modal.is_some() {
            self.handle_modal_key(code);
            return;
        }

        match code {
            KeyCode::Char('q') => {
                self.should_quit = true;
            }
            KeyCode::Esc => {
                if self.search_query.is_some() {
                    let prev = self.current_command().map(|c| c.name.clone());
                    self.search_query = None;
                    self.apply_filter(prev.as_deref());
                    self.set_info("Cleared search filter");
                } else if self.focused_pane == Pane::Detail {
                    self.focused_pane = Pane::CommandList;
                } else {
                    self.should_quit = true;
                }
            }
            KeyCode::Char('1') => {
                self.focused_pane = Pane::CommandList;
            }
            KeyCode::Char('2') => {
                self.focused_pane = Pane::Detail;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                self.focused_pane = match self.focused_pane {
                    Pane::CommandList => Pane::Detail,
                    Pane::Detail => Pane::CommandList,
                };
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.focused_pane = Pane::CommandList;
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.focused_pane = Pane::Detail;
            }
            KeyCode::Enter => {
                if self.launch_mode == TuiLaunchMode::SelectForGet {
                    if let Some(cmd) = self.current_command() {
                        let text = match self.view_mode {
                            ViewMode::PreviewMerged => {
                                let res = self.vars.interpolate(&cmd.raw_content);
                                res.rendered
                            }
                            ViewMode::PreviewTemplate | ViewMode::Raw => cmd.raw_content.clone(),
                        };
                        self.stdout_on_exit = Some(text);
                        self.should_quit = true;
                    }
                } else if self.focused_pane == Pane::CommandList {
                    self.focused_pane = Pane::Detail;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => match self.focused_pane {
                Pane::CommandList => {
                    if !self.filtered_commands.is_empty() {
                        self.selected_index =
                            (self.selected_index + 1) % self.filtered_commands.len();
                        self.detail_scroll = 0;
                    }
                }
                Pane::Detail => {
                    self.detail_scroll = self.detail_scroll.saturating_add(1);
                }
            },
            KeyCode::Char('k') | KeyCode::Up => match self.focused_pane {
                Pane::CommandList => {
                    if !self.filtered_commands.is_empty() {
                        if self.selected_index == 0 {
                            self.selected_index = self.filtered_commands.len() - 1;
                        } else {
                            self.selected_index -= 1;
                        }
                        self.detail_scroll = 0;
                    }
                }
                Pane::Detail => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                }
            },
            KeyCode::Char('J') | KeyCode::PageDown => {
                self.detail_scroll = self.detail_scroll.saturating_add(5);
            }
            KeyCode::Char('K') | KeyCode::PageUp => {
                self.detail_scroll = self.detail_scroll.saturating_sub(5);
            }
            KeyCode::Char('g') | KeyCode::Home => {
                if self.focused_pane == Pane::CommandList {
                    self.selected_index = 0;
                    self.detail_scroll = 0;
                } else {
                    self.detail_scroll = 0;
                }
            }
            KeyCode::Char('G') | KeyCode::End => {
                if self.focused_pane == Pane::CommandList {
                    if !self.filtered_commands.is_empty() {
                        self.selected_index = self.filtered_commands.len() - 1;
                        self.detail_scroll = 0;
                    }
                } else if let Some(cmd) = self.current_command() {
                    let line_count = cmd.body.lines().count();
                    self.detail_scroll = line_count.saturating_sub(5);
                }
            }
            KeyCode::Char('v') | KeyCode::Char('m') => {
                self.view_mode = self.view_mode.toggle();
                self.set_info(format!("Switched view to {}", self.view_mode.label()));
            }
            KeyCode::Char('/') => {
                let current = self.search_query.clone().unwrap_or_default();
                self.modal = Some(Modal::Search {
                    input: TextInput::new(current),
                });
            }
            KeyCode::Char('n') => {
                self.modal = Some(Modal::CreateCommand {
                    name_input: TextInput::new(""),
                    category_input: TextInput::new(""),
                    args_input: TextInput::new("-"),
                    desc_input: TextInput::new(""),
                    tool_use_allowed: true,
                    focus_field: 0,
                });
            }
            KeyCode::Char('e') => {
                if let Some(cmd) = self.current_command() {
                    self.modal = Some(Modal::EditHeader {
                        original_name: cmd.name.clone(),
                        name_input: TextInput::new(cmd.name.clone()),
                        category_input: TextInput::new(cmd.category.clone().unwrap_or_default()),
                        args_input: TextInput::new(
                            cmd.args.clone().unwrap_or_else(|| "-".to_string()),
                        ),
                        desc_input: TextInput::new(cmd.description.clone().unwrap_or_default()),
                        focus_field: 0,
                    });
                } else {
                    self.set_error("No command selected to edit");
                }
            }
            KeyCode::Char('a') => {
                if self.current_command().is_some() {
                    self.modal = Some(Modal::QuickAppend {
                        content_input: TextInput::new(""),
                        as_step: true,
                        focus_field: 0,
                    });
                } else {
                    self.set_error("No command selected to append to");
                }
            }
            KeyCode::Char('E') => {
                if let Some(cmd) = self.current_command() {
                    self.pending_editor = Some(cmd.path.clone());
                } else {
                    self.set_error("No command selected to open in $EDITOR");
                }
            }
            KeyCode::Char('d') => {
                if let Some(cmd) = self.current_command() {
                    self.modal = Some(Modal::ConfirmDelete {
                        name: cmd.name.clone(),
                        filename: cmd.filename.clone(),
                    });
                } else {
                    self.set_error("No command selected to delete");
                }
            }
            KeyCode::Char('y') => {
                if let Some(cmd) = self.current_command() {
                    let invocation = format!("$${}", cmd.name);
                    self.copy_to_clipboard(
                        &invocation,
                        &format!("Copied '{}' to clipboard", invocation),
                    );
                }
            }
            KeyCode::Char('c') | KeyCode::Char('Y') => {
                if let Some(cmd) = self.current_command() {
                    let (content, mode_label) = match self.view_mode {
                        ViewMode::PreviewMerged => {
                            let res = self.vars.interpolate(&cmd.raw_content);
                            (res.rendered, "Merged")
                        }
                        ViewMode::PreviewTemplate => (cmd.raw_content.clone(), "Template"),
                        ViewMode::Raw => (cmd.raw_content.clone(), "Raw"),
                    };
                    let fname = cmd.filename.clone();
                    self.copy_to_clipboard(
                        &content,
                        &format!("Copied {} ({}) Markdown to clipboard", fname, mode_label),
                    );
                }
            }
            KeyCode::Char('r') => {
                self.reload(None);
                self.set_info("Reloaded commands and vars from disk");
            }
            KeyCode::Char('?') => {
                self.modal = Some(Modal::Help);
            }
            _ => {}
        }
    }

    fn copy_to_clipboard(&mut self, text: &str, success_msg: &str) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
            Ok(_) => self.set_info(success_msg.to_string()),
            Err(e) => self.set_error(format!("Clipboard error: {}", e)),
        }
    }

    fn handle_modal_key(&mut self, code: KeyCode) {
        let modal = match self.modal.take() {
            Some(m) => m,
            None => return,
        };

        match modal {
            Modal::Help => match code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?') => {}
                _ => {
                    self.modal = Some(Modal::Help);
                }
            },
            Modal::Search { mut input } => match code {
                KeyCode::Enter => {
                    let trimmed = input.value.trim().to_string();
                    if trimmed.is_empty() {
                        self.search_query = None;
                        self.apply_filter(None);
                        self.set_info("Cleared search filter");
                    } else {
                        self.search_query = Some(trimmed.clone());
                        self.apply_filter(None);
                        self.set_info(format!(
                            "Filtered by \"{}\" ({} matches)",
                            trimmed,
                            self.filtered_commands.len()
                        ));
                    }
                }
                _ => match input.handle_key(code) {
                    InputKeyResult::CloseModal => {}
                    _ => {
                        self.modal = Some(Modal::Search { input });
                    }
                },
            },
            Modal::CreateCommand {
                mut name_input,
                mut category_input,
                mut args_input,
                mut desc_input,
                mut tool_use_allowed,
                mut focus_field,
            } => match code {
                KeyCode::Tab | KeyCode::Down => {
                    focus_field = (focus_field + 1) % 5;
                    self.modal = Some(Modal::CreateCommand {
                        name_input,
                        category_input,
                        args_input,
                        desc_input,
                        tool_use_allowed,
                        focus_field,
                    });
                }
                KeyCode::BackTab | KeyCode::Up => {
                    focus_field = (focus_field + 4) % 5;
                    self.modal = Some(Modal::CreateCommand {
                        name_input,
                        category_input,
                        args_input,
                        desc_input,
                        tool_use_allowed,
                        focus_field,
                    });
                }
                KeyCode::Char(' ') if focus_field == 4 => {
                    tool_use_allowed = !tool_use_allowed;
                    self.modal = Some(Modal::CreateCommand {
                        name_input,
                        category_input,
                        args_input,
                        desc_input,
                        tool_use_allowed,
                        focus_field,
                    });
                }
                KeyCode::Enter => {
                    let starter_body = if tool_use_allowed {
                        Some("Tool use is allowed for this command.\n\n1. ")
                    } else {
                        None
                    };
                    let desc_opt = if desc_input.value.trim().is_empty() {
                        None
                    } else {
                        Some(desc_input.value.trim())
                    };
                    let cat_opt = if category_input.value.trim().is_empty() {
                        None
                    } else {
                        Some(category_input.value.trim())
                    };
                    match self.store.create_command(
                        &name_input.value,
                        cat_opt,
                        Some(&args_input.value),
                        desc_opt,
                        starter_body,
                        false,
                    ) {
                        Ok(doc) => {
                            let created_name = doc.name.clone();
                            self.reload(Some(&created_name));
                            self.set_info(format!("Created $${} ({})", doc.name, doc.filename));
                        }
                        Err(e) => {
                            self.set_error(e.to_string());
                            self.modal = Some(Modal::CreateCommand {
                                name_input,
                                category_input,
                                args_input,
                                desc_input,
                                tool_use_allowed,
                                focus_field,
                            });
                        }
                    }
                }
                _ => {
                    let res = match focus_field {
                        0 => name_input.handle_key(code),
                        1 => category_input.handle_key(code),
                        2 => args_input.handle_key(code),
                        3 => desc_input.handle_key(code),
                        _ if code == KeyCode::Esc => InputKeyResult::CloseModal,
                        _ => InputKeyResult::Unhandled,
                    };
                    if res != InputKeyResult::CloseModal {
                        self.modal = Some(Modal::CreateCommand {
                            name_input,
                            category_input,
                            args_input,
                            desc_input,
                            tool_use_allowed,
                            focus_field,
                        });
                    }
                }
            },
            Modal::EditHeader {
                original_name,
                mut name_input,
                mut category_input,
                mut args_input,
                mut desc_input,
                mut focus_field,
            } => match code {
                KeyCode::Tab | KeyCode::Down => {
                    focus_field = (focus_field + 1) % 4;
                    self.modal = Some(Modal::EditHeader {
                        original_name,
                        name_input,
                        category_input,
                        args_input,
                        desc_input,
                        focus_field,
                    });
                }
                KeyCode::BackTab | KeyCode::Up => {
                    focus_field = (focus_field + 3) % 4;
                    self.modal = Some(Modal::EditHeader {
                        original_name,
                        name_input,
                        category_input,
                        args_input,
                        desc_input,
                        focus_field,
                    });
                }
                KeyCode::Enter => {
                    match self.store.update_command_header(
                        &original_name,
                        &name_input.value,
                        &category_input.value,
                        &args_input.value,
                        &desc_input.value,
                    ) {
                        Ok(doc) => {
                            let new_name = doc.name.clone();
                            self.reload(Some(&new_name));
                            self.set_info(format!("Updated $${} header", doc.name));
                        }
                        Err(e) => {
                            self.set_error(e.to_string());
                            self.modal = Some(Modal::EditHeader {
                                original_name,
                                name_input,
                                category_input,
                                args_input,
                                desc_input,
                                focus_field,
                            });
                        }
                    }
                }
                _ => {
                    let res = match focus_field {
                        0 => name_input.handle_key(code),
                        1 => category_input.handle_key(code),
                        2 => args_input.handle_key(code),
                        3 => desc_input.handle_key(code),
                        _ => InputKeyResult::Unhandled,
                    };
                    if res != InputKeyResult::CloseModal {
                        self.modal = Some(Modal::EditHeader {
                            original_name,
                            name_input,
                            category_input,
                            args_input,
                            desc_input,
                            focus_field,
                        });
                    }
                }
            },
            Modal::QuickAppend {
                mut content_input,
                mut as_step,
                mut focus_field,
            } => match code {
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                    focus_field = (focus_field + 1) % 2;
                    self.modal = Some(Modal::QuickAppend {
                        content_input,
                        as_step,
                        focus_field,
                    });
                }
                KeyCode::Char(' ') if focus_field == 1 => {
                    as_step = !as_step;
                    self.modal = Some(Modal::QuickAppend {
                        content_input,
                        as_step,
                        focus_field,
                    });
                }
                KeyCode::Enter => {
                    if let Some(cmd) = self.current_command() {
                        let cmd_name = cmd.name.clone();
                        match self
                            .store
                            .append_to_command(&cmd_name, &content_input.value, as_step)
                        {
                            Ok(doc) => {
                                self.reload(Some(&cmd_name));
                                self.set_info(format!("Appended to $${}", doc.name));
                            }
                            Err(e) => {
                                self.set_error(e.to_string());
                                self.modal = Some(Modal::QuickAppend {
                                    content_input,
                                    as_step,
                                    focus_field,
                                });
                            }
                        }
                    }
                }
                _ => {
                    let res = match focus_field {
                        0 => content_input.handle_key(code),
                        _ if code == KeyCode::Esc => InputKeyResult::CloseModal,
                        _ => InputKeyResult::Unhandled,
                    };
                    if res != InputKeyResult::CloseModal {
                        self.modal = Some(Modal::QuickAppend {
                            content_input,
                            as_step,
                            focus_field,
                        });
                    }
                }
            },
            Modal::ConfirmDelete { name, filename } => match code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    match self.store.delete_command(&name) {
                        Ok(_) => {
                            self.reload(None);
                            self.set_info(format!("Deleted {}", filename));
                        }
                        Err(e) => {
                            self.set_error(e.to_string());
                        }
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {}
                _ => {
                    self.modal = Some(Modal::ConfirmDelete { name, filename });
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_app_create_search_append_delete_flow() {
        let tmp = TempDir::new().unwrap();
        let mut app = App::new(tmp.path().join("commands"), TuiLaunchMode::Browse);
        assert_eq!(app.all_commands.len(), 0);

        // Press 'n' to open CreateCommand modal
        app.handle_key(KeyCode::Char('n'));
        assert!(matches!(app.modal, Some(Modal::CreateCommand { .. })));

        // Type name "test_flow"
        for ch in "test_flow".chars() {
            app.handle_key(KeyCode::Char(ch));
        }
        // Tab once to Category field
        app.handle_key(KeyCode::Tab);
        for ch in "testing".chars() {
            app.handle_key(KeyCode::Char(ch));
        }
        // Tab twice to Description field (skipping Args)
        app.handle_key(KeyCode::Tab);
        app.handle_key(KeyCode::Tab);
        for ch in "Run test workflow".chars() {
            app.handle_key(KeyCode::Char(ch));
        }
        // Submit
        app.handle_key(KeyCode::Enter);
        assert!(app.modal.is_none());
        assert_eq!(app.all_commands.len(), 1);
        assert_eq!(app.current_command().unwrap().name, "test_flow");
        assert_eq!(app.current_command().unwrap().display_category(), "testing");

        // Append a step via 'a'
        app.handle_key(KeyCode::Char('a'));
        for ch in "Call memorable MCP".chars() {
            app.handle_key(KeyCode::Char(ch));
        }
        app.handle_key(KeyCode::Enter);
        assert!(app
            .current_command()
            .unwrap()
            .body
            .contains("Call memorable MCP"));

        // Toggle view mode
        assert_eq!(app.view_mode, ViewMode::PreviewMerged);
        app.handle_key(KeyCode::Char('v'));
        assert_eq!(app.view_mode, ViewMode::PreviewTemplate);
        app.handle_key(KeyCode::Char('v'));
        assert_eq!(app.view_mode, ViewMode::Raw);
        app.handle_key(KeyCode::Char('v'));
        assert_eq!(app.view_mode, ViewMode::PreviewMerged);

        // Delete command via 'd' then 'y'
        app.handle_key(KeyCode::Char('d'));
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        app.handle_key(KeyCode::Char('y'));
        assert_eq!(app.all_commands.len(), 0);
    }

    #[test]
    fn test_text_input_vim_editing() {
        let mut input = TextInput::new("helo");
        assert_eq!(input.mode, InputMode::Insert);
        assert_eq!(input.cursor, 4);

        // Move left twice and insert 'l'
        assert_eq!(input.handle_key(KeyCode::Left), InputKeyResult::Consumed);
        assert_eq!(input.handle_key(KeyCode::Left), InputKeyResult::Consumed);
        assert_eq!(input.handle_key(KeyCode::Char('l')), InputKeyResult::Consumed);
        assert_eq!(input.value, "hello");

        // Esc switches to Normal mode; Esc again requests modal close
        assert_eq!(input.handle_key(KeyCode::Esc), InputKeyResult::Consumed);
        assert_eq!(input.mode, InputMode::Normal);

        // Vim motions in Normal mode
        assert_eq!(input.handle_key(KeyCode::Char('0')), InputKeyResult::Consumed);
        assert_eq!(input.cursor, 0);
        assert_eq!(input.handle_key(KeyCode::Char('x')), InputKeyResult::Consumed);
        assert_eq!(input.value, "ello");
        assert_eq!(input.handle_key(KeyCode::Char('i')), InputKeyResult::Consumed);
        assert_eq!(input.mode, InputMode::Insert);
        assert_eq!(input.handle_key(KeyCode::Char('H')), InputKeyResult::Consumed);
        assert_eq!(input.value, "Hello");

        assert_eq!(input.handle_key(KeyCode::Esc), InputKeyResult::Consumed);
        assert_eq!(input.handle_key(KeyCode::Esc), InputKeyResult::CloseModal);

        // Test r (replace), dw, D, dd
        let mut input2 = TextInput::new("hello world foo");
        input2.handle_key(KeyCode::Esc); // Normal
        input2.handle_key(KeyCode::Char('0'));
        input2.handle_key(KeyCode::Char('r'));
        input2.handle_key(KeyCode::Char('H'));
        assert_eq!(input2.value, "Hello world foo");

        input2.handle_key(KeyCode::Char('d'));
        input2.handle_key(KeyCode::Char('w'));
        assert_eq!(input2.value, "world foo");

        input2.handle_key(KeyCode::Char('w'));
        input2.handle_key(KeyCode::Char('D'));
        assert_eq!(input2.value, "world ");

        input2.handle_key(KeyCode::Char('d'));
        input2.handle_key(KeyCode::Char('d'));
        assert_eq!(input2.value, "");
    }
}
