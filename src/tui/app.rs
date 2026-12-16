//! Terminal-free state of the TUI: what is listed, where the cursor is, what is ticked,
//! and what a key press asks the outside world to do. Everything here is unit-testable.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::export::{Turn, load_turns};
use crate::memory::{self, MemoryFile};
use crate::scan::{list_all_projects, session_files, strip_prefix_ci};
use crate::search::{Hit, Query};
use crate::stats::{SessionStat, analyze_session};

/// A TUI search stops after this many hits.
pub const SEARCH_LIMIT: usize = 1000;

pub struct ProjectRow {
    pub dir: PathBuf,
    pub cwd: PathBuf,
    /// The working directory no longer exists.
    pub orphan: bool,
    pub sessions: Vec<SessionStat>,
    pub bytes: u64,
    pub messages: u64,
    pub last: Option<String>,
    /// Auto-memory files, `MEMORY.md` first.
    pub memory: Vec<MemoryFile>,
}

impl ProjectRow {
    pub fn key(&self) -> String {
        self.dir.display().to_string()
    }
}

/// Loads every project, or only those whose directory is `base` or under it.
pub fn load(claude_dir: &Path, base: Option<&Path>) -> Result<Vec<ProjectRow>> {
    Loader::default().load(claude_dir, base)
}

/// Reuse parsed sessions until their size or modification time changes.
#[derive(Default)]
pub struct Loader {
    sessions: HashMap<PathBuf, (u64, std::time::SystemTime, SessionStat)>,
}

impl Loader {
    pub fn load(&mut self, claude_dir: &Path, base: Option<&Path>) -> Result<Vec<ProjectRow>> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for p in list_all_projects(claude_dir)? {
            if base.is_some_and(|b| strip_prefix_ci(&p.cwd, b).is_none()) {
                continue;
            }
            let mut sessions: Vec<SessionStat> = session_files(&p.dir).iter().map(|f| {
                seen.insert(f.clone());
                let stamp = std::fs::metadata(f).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
                if let Some((len, modified)) = stamp {
                    if let Some((old_len, old_modified, stat)) = self.sessions.get(f) {
                        if *old_len == len && *old_modified == modified {
                            return stat.clone();
                        }
                    }
                    let stat = analyze_session(f);
                    self.sessions.insert(f.clone(), (len, modified, stat.clone()));
                    stat
                } else {
                    self.sessions.remove(f);
                    analyze_session(f)
                }
            }).collect();
            sessions.sort_by(|a, b| b.last.cmp(&a.last));
            rows.push(ProjectRow {
                orphan: !p.cwd.exists(),
                bytes: sessions.iter().map(|s| s.bytes).sum(),
                messages: sessions.iter().map(|s| s.messages).sum(),
                last: sessions.iter().filter_map(|s| s.last.clone()).max(),
                sessions,
                memory: memory::list(&p.dir),
                dir: p.dir,
                cwd: p.cwd,
            });
        }
        self.sessions.retain(|path, _| seen.contains(path));
        Ok(rows)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Path,
    Size,
    LastUsed,
    Sessions,
    Memory,
    Messages,
    Id,
    Title,
    Kind,
    Description,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Path => "path",
            Sort::Size => "size",
            Sort::LastUsed => "last used",
            Sort::Sessions => "sessions",
            Sort::Memory => "memory",
            Sort::Messages => "messages",
            Sort::Id => "ID",
            Sort::Title => "title",
            Sort::Kind => "type",
            Sort::Description => "description",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortOrder {
    Original,
    Ascending,
    Descending,
}

impl SortOrder {
    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Ascending => "ascending ↑",
            Self::Descending => "descending ↓",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Projects,
    Sessions,
    /// Reading one session's conversation.
    Session,
    /// The auto-memory files of the drilled project.
    Memory,
    /// Reading one memory file.
    MemoryFile,
    /// Hits of a search over message text (and memory).
    Results,
}

/// A search for the background worker. `text` is parsed with `Query::smart`.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchJob {
    pub id: u64,
    pub text: String,
    /// Only this project folder (`ProjectRow::dir`); `None` searches every project shown.
    pub scope: Option<PathBuf>,
    pub memory: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchState {
    Searching,
    Done { truncated: bool },
}

/// Where the reading views should scroll to; resolved by the renderer, which knows the wrapped lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Jump {
    /// The first match in this turn (index into `turns`), or the turn itself.
    Turn(usize),
    NextHit,
    PrevHit,
}

/// What the search in flight fills.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Results,
    Content,
}

/// The list `F` was pressed in, restored when leaving the results.
#[derive(Clone)]
struct Origin {
    view: View,
    key: Option<String>,
    filter: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Quit,
    Reload,
    /// Delete whole project folders (by `ProjectRow::dir`).
    DeleteProjects(Vec<PathBuf>),
    /// Delete these sessions of one project folder.
    DeleteSessions { dir: PathBuf, ids: Vec<String> },
    Move { src: PathBuf, dst: String },
    Copy { src: PathBuf, dst: String },
    Export { dir: PathBuf, id: String, path: String },
    /// Open a sub-shell in this directory; leaving it returns to the TUI.
    Shell(PathBuf),
    /// Start Claude Code in this directory; leaving it returns to the TUI.
    Claude(PathBuf),
    /// Open this memory file in the editor.
    EditMemory(PathBuf),
    /// Delete these memory files (by file name) of one project folder.
    DeleteMemory { dir: PathBuf, files: Vec<String> },
    /// Write all memory of one project folder to a Markdown file.
    ExportMemory { dir: PathBuf, path: String },
    /// Quit and hand this directory to the caller.
    Cd(PathBuf),
    /// Start this search, stopping the one in flight. (A search the App no longer
    /// follows is stopped by the event loop; see `App::searching`.)
    Search(SearchJob),
}

/// The session id of a session file (its name without `.jsonl`).
pub fn session_id(file: &Path) -> String {
    file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Apply a text-editing key to `text` with the caret at char index `cursor`.
fn edit_line(text: &mut String, cursor: &mut usize, key: KeyEvent) {
    let len = text.chars().count();
    *cursor = (*cursor).min(len);
    let byte = |text: &str, i: usize| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Left => *cursor = cursor.saturating_sub(1),
        KeyCode::Right => *cursor = (*cursor + 1).min(len),
        KeyCode::Home => *cursor = 0,
        KeyCode::End => *cursor = len,
        KeyCode::Char('a') if ctrl => *cursor = 0,
        KeyCode::Char('e') if ctrl => *cursor = len,
        KeyCode::Char('u') if ctrl => {
            text.drain(..byte(text, *cursor));
            *cursor = 0;
        }
        KeyCode::Backspace if *cursor > 0 => {
            *cursor -= 1;
            text.remove(byte(text, *cursor));
        }
        KeyCode::Delete if *cursor < len => {
            text.remove(byte(text, *cursor));
        }
        KeyCode::Char(c) if !ctrl => {
            text.insert(byte(text, *cursor), c);
            *cursor += 1;
        }
        _ => {}
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputKind {
    Move(PathBuf),
    Copy(PathBuf),
    Export { dir: PathBuf, id: String },
    ExportMemory(PathBuf),
    /// Search message text (and memory) of this project folder, or of every project.
    Search(Option<PathBuf>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Typing the filter text.
    Filter,
    Confirm { question: String, effect: Effect },
    Input { label: String, text: String, cursor: usize, kind: InputKind },
    Help,
    /// Typing the text to find in the reading views.
    Find,
    /// A message that must not be missed (a refused delete); any key dismisses it.
    Notice(String),
    /// What to do with the directory of project `row` (index into `App::rows`).
    Menu { row: usize },
    SortMenu { cursor: usize, order: SortOrder },
}

pub struct App {
    pub rows: Vec<ProjectRow>,
    pub view: View,
    pub cursor: usize,
    /// Index into `rows` of the project whose sessions are shown.
    pub proj: usize,
    pub selected: HashSet<String>,
    pub sort: Sort,
    pub sort_order: SortOrder,
    session_sort: (Sort, SortOrder),
    memory_sort: (Sort, SortOrder),
    pub filter: String,
    /// Caret position in `filter`, in chars.
    pub filter_cursor: usize,
    pub only_orphans: bool,
    pub purge_config: bool,
    pub mode: Mode,
    pub status: String,
    /// Conversation of the session being read (`View::Session`).
    pub turns: Vec<Turn>,
    /// First line shown in the reading views; the renderer clamps it and applies `pending_jump`.
    pub scroll: Cell<usize>,
    pub pending_jump: Cell<Option<Jump>>,
    /// (viewport height, total lines) of the session text, written by the renderer so
    /// scrolling can be clamped here.
    pub view_dims: Cell<(usize, usize)>,
    /// Cursor of the list a reading view was opened from, restored when leaving it.
    list_cursor: usize,
    /// The memory file being read (`View::MemoryFile`) and its text.
    pub memo: Option<(PathBuf, String)>,
    /// Id of the session being read (`View::Session`).
    pub reading_id: Option<String>,
    /// The list a reading view returns to: Sessions, Memory or Results.
    pub reading_from: View,
    /// Text to highlight while reading, and its caret (chars).
    pub find: String,
    pub find_cursor: usize,
    /// (current match, 1-based or 0 for none; total matching lines), written by the renderer.
    pub find_hits: Cell<(usize, usize)>,
    /// Hits of the last `F` search, its text, scope and progress.
    pub results: Vec<Hit>,
    pub results_query: String,
    results_scope: Option<PathBuf>,
    pub results_state: SearchState,
    results_from: Origin,
    /// Sessions-view filter matched against message text: its progress (`None`: not
    /// started) and the session ids found.
    pub content: Option<SearchState>,
    pub content_ids: HashSet<String>,
    /// Id and target of the search in flight; hits of any other id are stale.
    job: Option<(u64, Target)>,
    last_job: u64,
}

impl App {
    pub fn new(rows: Vec<ProjectRow>) -> App {
        App {
            rows,
            view: View::Projects,
            cursor: 0,
            proj: 0,
            selected: HashSet::new(),
            sort: Sort::LastUsed,
            sort_order: SortOrder::Original,
            session_sort: (Sort::LastUsed, SortOrder::Original),
            memory_sort: (Sort::Path, SortOrder::Original),
            filter: String::new(),
            filter_cursor: 0,
            only_orphans: false,
            purge_config: false,
            mode: Mode::Normal,
            status: String::new(),
            turns: Vec::new(),
            scroll: Cell::new(0),
            pending_jump: Cell::new(None),
            view_dims: Cell::new((0, 0)),
            list_cursor: 0,
            memo: None,
            reading_id: None,
            reading_from: View::Sessions,
            find: String::new(),
            find_cursor: 0,
            find_hits: Cell::new((0, 0)),
            results: Vec::new(),
            results_query: String::new(),
            results_scope: None,
            results_state: SearchState::Done { truncated: false },
            results_from: Origin { view: View::Projects, key: None, filter: String::new() },
            content: None,
            content_ids: HashSet::new(),
            job: None,
            last_job: 0,
        }
    }

    /// Apply a background snapshot without losing navigation or checked rows.
    pub fn refresh(&mut self, rows: Vec<ProjectRow>) {
        let project = self.rows.get(self.proj).map(|p| p.dir.clone());
        let reading = self.view;
        if matches!(reading, View::Session | View::MemoryFile) {
            self.view = self.reading_from;
            self.cursor = self.list_cursor;
        }
        let key = self.cursor_key();
        self.rows = rows;
        let found = project.and_then(|dir| self.rows.iter().position(|p| p.dir == dir));
        if let Some(i) = found {
            self.proj = i;
        } else if self.view == View::Results {
            // The results do not depend on the project; only the way back does.
            if self.results_from.view != View::Projects {
                self.results_from = Origin { view: View::Projects, key: None, filter: String::new() };
            }
        } else if self.view != View::Projects {
            self.view = View::Projects;
            self.selected.clear();
            self.clear_content();
        }
        let keys = self.all_keys();
        if let Some(i) = key.and_then(|k| keys.iter().position(|v| *v == k)) {
            self.cursor = i;
        }
        self.clamp();
        let valid: Option<HashSet<String>> = match self.view {
            View::Projects => Some(self.rows.iter().map(ProjectRow::key).collect()),
            View::Sessions => Some(self.rows[self.proj].sessions.iter().map(|s| s.id.clone()).collect()),
            View::Memory => Some(self.rows[self.proj].memory.iter().map(|m| m.file.clone()).collect()),
            _ => None,
        };
        if let Some(valid) = valid {
            self.selected.retain(|k| valid.contains(k));
        }
        if matches!(reading, View::Session | View::MemoryFile) {
            self.list_cursor = self.cursor;
            if found.is_some() && self.view != View::Projects && self.still_there(reading) {
                self.view = reading;
            } else {
                self.turns.clear();
                self.memo = None;
            }
        }
    }

    /// The session or memory file being read still exists in the drilled project.
    fn still_there(&self, reading: View) -> bool {
        let Some(p) = self.rows.get(self.proj) else { return false };
        match reading {
            View::Session => self.reading_id.as_ref().is_some_and(|id| p.sessions.iter().any(|s| s.id == *id)),
            _ => self.memo.as_ref().is_some_and(|(path, _)| p.memory.iter().any(|m| m.path == *path)),
        }
    }

    /// Swap in freshly loaded rows, keeping the cursor on screen and dropping stale ticks.
    pub fn reload(&mut self, rows: Vec<ProjectRow>) {
        self.rows = rows;
        self.selected.clear();
        if self.view == View::Session {
            self.view = self.reading_from;
            self.turns.clear();
            self.cursor = self.list_cursor;
        }
        if self.view == View::MemoryFile {
            // Stay on the file (it may just have been edited) unless it is gone.
            match self.memo.as_ref().and_then(|(p, _)| std::fs::read_to_string(p).ok().map(|t| (p.clone(), t))) {
                Some(m) => self.memo = Some(m),
                None => {
                    self.view = self.reading_from;
                    self.memo = None;
                    self.cursor = self.list_cursor;
                }
            }
        }
        if matches!(self.view, View::Sessions | View::Memory | View::MemoryFile) && self.proj >= self.rows.len() {
            self.view = View::Projects;
            self.memo = None;
        }
        self.clamp();
    }

    fn matches(&self, hay: &str) -> bool {
        self.filter.is_empty() || hay.to_lowercase().contains(&self.filter.to_lowercase())
    }

    /// Indices into `rows`, filtered and sorted.
    pub fn visible_projects(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.rows.len())
            .filter(|i| (!self.only_orphans || self.rows[*i].orphan) && self.matches(&self.rows[*i].cwd.display().to_string()))
            .collect();
        v.sort_by(|a, b| {
            let (a, b) = (&self.rows[*a], &self.rows[*b]);
            let field = if self.sort_order == SortOrder::Original { Sort::LastUsed } else { self.sort };
            let cmp = match field {
                Sort::Size => a.bytes.cmp(&b.bytes),
                Sort::LastUsed => a.last.cmp(&b.last),
                Sort::Sessions => a.sessions.len().cmp(&b.sessions.len()),
                Sort::Memory => a.memory.len().cmp(&b.memory.len()),
                Sort::Messages => a.messages.cmp(&b.messages),
                _ => a.cwd.cmp(&b.cwd),
            };
            let cmp = if matches!(self.sort_order, SortOrder::Original | SortOrder::Descending) { cmp.reverse() } else { cmp };
            cmp.then_with(|| a.cwd.cmp(&b.cwd))
        });
        v
    }

    /// Indices into the drilled project's `sessions`, newest first.
    pub fn visible_sessions(&self) -> Vec<usize> {
        let Some(p) = self.rows.get(self.proj) else { return vec![] };
        let mut v: Vec<usize> = (0..p.sessions.len())
            .filter(|i| {
                let s = &p.sessions[*i];
                self.matches(&format!("{} {}", s.id, s.title.as_deref().unwrap_or(""))) || self.content_ids.contains(&s.id)
            })
            .collect();
        v.sort_by(|a, b| {
            let (a, b) = (&p.sessions[*a], &p.sessions[*b]);
            let (field, order) = self.session_sort;
            let cmp = if order == SortOrder::Original {
                b.last.cmp(&a.last)
            } else {
                let cmp = match field {
                    Sort::Id => a.id.cmp(&b.id),
                    Sort::Title => a.title.cmp(&b.title),
                    Sort::Messages => a.messages.cmp(&b.messages),
                    Sort::Size => a.bytes.cmp(&b.bytes),
                    _ => a.last.cmp(&b.last),
                };
                if order == SortOrder::Descending { cmp.reverse() } else { cmp }
            };
            cmp.then_with(|| a.id.cmp(&b.id))
        });
        v
    }

    /// Indices into the drilled project's `memory`.
    pub fn visible_memory(&self) -> Vec<usize> {
        let Some(p) = self.rows.get(self.proj) else { return vec![] };
        let mut v: Vec<usize> = (0..p.memory.len()).filter(|i| self.matches(&format!("{} {}", p.memory[*i].file, p.memory[*i].summary()))).collect();
        let (field, order) = self.memory_sort;
        if order != SortOrder::Original {
            v.sort_by(|a, b| {
                let (a, b) = (&p.memory[*a], &p.memory[*b]);
                let cmp = match field {
                    Sort::Kind => a.kind.cmp(&b.kind),
                    Sort::Description => a.summary().cmp(&b.summary()),
                    Sort::Size => a.bytes.cmp(&b.bytes),
                    Sort::LastUsed => a.modified.cmp(&b.modified),
                    _ => a.file.cmp(&b.file),
                };
                let cmp = if order == SortOrder::Descending { cmp.reverse() } else { cmp };
                cmp.then_with(|| a.file.cmp(&b.file))
            });
        }
        v
    }

    /// Indices into `results`, filtered.
    pub fn visible_results(&self) -> Vec<usize> {
        (0..self.results.len())
            .filter(|i| match &self.results[*i] {
                Hit::Memory { project, file, snippet } => self.matches(&format!("{} {} {}", project.cwd.display(), file.file, snippet.text)),
                Hit::Turn { project, session, snippet, .. } => self.matches(&format!("{} {} {}", project.cwd.display(), session_id(session), snippet.text)),
            })
            .collect()
    }

    fn memory_under_cursor(&self) -> Option<&MemoryFile> {
        let p = self.rows.get(self.proj)?;
        self.visible_memory().get(self.cursor).map(|i| &p.memory[*i])
    }

    pub fn len(&self) -> usize {
        match self.view {
            View::Projects => self.visible_projects().len(),
            View::Sessions => self.visible_sessions().len(),
            View::Memory => self.visible_memory().len(),
            View::Results => self.visible_results().len(),
            View::Session | View::MemoryFile => 0,
        }
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.len().saturating_sub(1));
    }

    fn step(&mut self, delta: isize) {
        let max = self.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + delta).clamp(0, max) as usize;
    }

    /// Key of the row under the cursor (project dir, or session id).
    fn cursor_key(&self) -> Option<String> {
        match self.view {
            View::Projects => self.visible_projects().get(self.cursor).map(|i| self.rows[*i].key()),
            View::Sessions => self.visible_sessions().get(self.cursor).map(|i| self.rows[self.proj].sessions[*i].id.clone()),
            View::Memory => self.memory_under_cursor().map(|m| m.file.clone()),
            View::Session | View::MemoryFile | View::Results => None,
        }
    }

    /// Every key of the current list, in display order.
    fn all_keys(&self) -> Vec<String> {
        match self.view {
            View::Projects => self.visible_projects().iter().map(|i| self.rows[*i].key()).collect(),
            View::Sessions => self.visible_sessions().iter().map(|i| self.rows[self.proj].sessions[*i].id.clone()).collect(),
            View::Memory => self.visible_memory().iter().map(|i| self.rows[self.proj].memory[*i].file.clone()).collect(),
            View::Session | View::MemoryFile | View::Results => vec![],
        }
    }

    /// What a delete would act on: the ticked rows, or the row under the cursor.
    fn targets(&self) -> Vec<String> {
        let ticked: Vec<String> = self.all_keys().into_iter().filter(|k| self.selected.contains(k)).collect();
        if ticked.is_empty() { self.cursor_key().into_iter().collect() } else { ticked }
    }

    pub fn is_ticked(&self, key: &str) -> bool {
        self.selected.contains(key)
    }

    fn mb(b: u64) -> String {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    }

    fn ask_delete(&mut self) {
        let keys = self.targets();
        if keys.is_empty() {
            return;
        }
        match self.view {
            View::Projects => {
                let rows: Vec<&ProjectRow> = self.rows.iter().filter(|r| keys.contains(&r.key())).collect();
                let (n, b) = (rows.iter().map(|r| r.sessions.len()).sum::<usize>(), rows.iter().map(|r| r.bytes).sum::<u64>());
                self.mode = Mode::Confirm {
                    question: format!("Delete {} project folder(s): {n} session(s), {}?", rows.len(), Self::mb(b)),
                    effect: Effect::DeleteProjects(rows.iter().map(|r| r.dir.clone()).collect()),
                };
            }
            View::Session | View::MemoryFile | View::Results => {}
            View::Memory => {
                let Some(p) = self.rows.get(self.proj) else { return };
                let index = if keys.iter().any(|k| k == memory::INDEX) { " (incl. the MEMORY.md index)" } else { "" };
                self.mode = Mode::Confirm {
                    question: format!("Delete {} memory file(s){index} of {}?", keys.len(), p.cwd.display()),
                    effect: Effect::DeleteMemory { dir: p.dir.clone(), files: keys },
                };
            }
            View::Sessions => {
                let Some(p) = self.rows.get(self.proj) else { return };
                let b: u64 = p.sessions.iter().filter(|s| keys.contains(&s.id)).map(|s| s.bytes).sum();
                self.mode = Mode::Confirm {
                    question: format!("Delete {} session(s) of {}, {}?", keys.len(), p.cwd.display(), Self::mb(b)),
                    effect: Effect::DeleteSessions { dir: p.dir.clone(), ids: keys },
                };
            }
        }
    }

    fn ask_path(&mut self, move_it: bool) {
        if self.view != View::Projects {
            return;
        }
        let Some(i) = self.visible_projects().get(self.cursor).copied() else { return };
        let cwd = self.rows[i].cwd.clone();
        let (label, kind) = if move_it {
            ("Move to", InputKind::Move(cwd.clone()))
        } else {
            ("Copy to", InputKind::Copy(cwd.clone()))
        };
        self.mode = Mode::Input { label: format!("{label} (from {})", cwd.display()), text: cwd.display().to_string(), cursor: cwd.display().to_string().chars().count(), kind };
    }

    fn ask_export(&mut self) {
        if self.view == View::Memory {
            let Some(p) = self.rows.get(self.proj) else { return };
            let name = p.cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
            self.mode = Mode::Input { label: "Export memory to".into(), text: format!("{name}-memory.md"), cursor: name.chars().count() + "-memory.md".len(), kind: InputKind::ExportMemory(p.dir.clone()) };
            return;
        }
        if self.view != View::Sessions {
            return;
        }
        let Some(p) = self.rows.get(self.proj) else { return };
        let Some(i) = self.visible_sessions().get(self.cursor).copied() else { return };
        let id = p.sessions[i].id.clone();
        self.mode = Mode::Input {
            label: "Export to".into(),
            text: format!("{id}.md"),
            cursor: id.chars().count() + 3,
            kind: InputKind::Export { dir: p.dir.clone(), id },
        };
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Effect> {
        match self.mode.clone() {
            Mode::Normal => self.key_normal(key),
            Mode::Filter => {
                let before = self.filter.clone();
                let mut effect = None;
                match key.code {
                    KeyCode::Enter => {
                        self.mode = Mode::Normal;
                        if self.view == View::Sessions {
                            effect = self.search_content();
                        }
                    }
                    KeyCode::Esc => {
                        self.filter.clear();
                        self.mode = Mode::Normal;
                    }
                    _ => edit_line(&mut self.filter, &mut self.filter_cursor, key),
                }
                // The content matches belong to the filter text they were searched for.
                if self.view == View::Sessions && self.filter != before {
                    self.clear_content();
                }
                self.clamp();
                effect
            }
            Mode::Find => {
                self.find_hits.set((0, 0));
                match key.code {
                    KeyCode::Enter => {
                        self.mode = Mode::Normal;
                        if !self.find.is_empty() {
                            self.pending_jump.set(Some(Jump::NextHit));
                        }
                    }
                    KeyCode::Esc => {
                        self.find.clear();
                        self.mode = Mode::Normal;
                    }
                    _ => edit_line(&mut self.find, &mut self.find_cursor, key),
                }
                None
            }
            Mode::Notice(_) => {
                self.mode = Mode::Normal;
                None
            }
            Mode::Confirm { effect, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.mode = Mode::Normal;
                    Some(effect)
                }
                KeyCode::Char('p') if !matches!(effect, Effect::DeleteMemory { .. }) => {
                    self.purge_config = !self.purge_config;
                    None
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('q') => {
                    self.mode = Mode::Normal;
                    None
                }
                _ => None,
            },
            Mode::Input { label, mut text, mut cursor, kind } => {
                match key.code {
                    KeyCode::Esc => self.mode = Mode::Normal,
                    KeyCode::Enter => {
                        self.mode = Mode::Normal;
                        let t = text.trim().to_string();
                        if t.is_empty() {
                            return None;
                        }
                        return match kind {
                            InputKind::Move(src) => Some(Effect::Move { src, dst: t }),
                            InputKind::Copy(src) => Some(Effect::Copy { src, dst: t }),
                            InputKind::Export { dir, id } => Some(Effect::Export { dir, id, path: t }),
                            InputKind::ExportMemory(dir) => Some(Effect::ExportMemory { dir, path: t }),
                            InputKind::Search(scope) => self.search_results(t, scope),
                        };
                    }
                    _ => {
                        edit_line(&mut text, &mut cursor, key);
                        self.mode = Mode::Input { label, text, cursor, kind };
                    }
                }
                None
            }
            Mode::Help => {
                self.mode = Mode::Normal;
                None
            }
            Mode::Menu { row } => self.key_menu(row, key),
            Mode::SortMenu { cursor, order } => { self.key_sort(cursor, order, key); None }
        }
    }

    pub fn sort_columns(&self) -> &'static [Sort] {
        match self.view {
            View::Projects => &[Sort::Path, Sort::Sessions, Sort::Memory, Sort::Messages, Sort::Size, Sort::LastUsed],
            View::Sessions | View::Session | View::Results => &[Sort::Id, Sort::Title, Sort::Messages, Sort::Size, Sort::LastUsed],
            View::Memory | View::MemoryFile => &[Sort::Path, Sort::Kind, Sort::Description, Sort::Size, Sort::LastUsed],
        }
    }

    fn current_sort(&self) -> (Sort, SortOrder) {
        match self.view {
            View::Projects => (self.sort, self.sort_order),
            View::Sessions | View::Session | View::Results => self.session_sort,
            View::Memory | View::MemoryFile => self.memory_sort,
        }
    }

    pub fn sort_label(&self) -> String {
        let (field, order) = self.current_sort();
        if order == SortOrder::Original {
            format!("{} (original)", field.label())
        } else {
            format!("{} {}", field.label(), order.label())
        }
    }

    fn open_sort(&mut self) {
        let (field, order) = self.current_sort();
        let cursor = self.sort_columns().iter().position(|s| *s == field).unwrap_or(0);
        self.mode = Mode::SortMenu { cursor, order };
    }

    fn key_sort(&mut self, mut cursor: usize, mut order: SortOrder, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => { self.mode = Mode::Normal; return; }
            KeyCode::Down | KeyCode::Char('j') => cursor = (cursor + 1).min(self.sort_columns().len() - 1),
            KeyCode::Up | KeyCode::Char('k') => cursor = cursor.saturating_sub(1),
            KeyCode::Char('a') => order = SortOrder::Ascending,
            KeyCode::Char('d') => order = SortOrder::Descending,
            KeyCode::Char('o') => order = SortOrder::Original,
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') => order = match order {
                SortOrder::Original => SortOrder::Ascending,
                SortOrder::Ascending => SortOrder::Descending,
                SortOrder::Descending => SortOrder::Original,
            },
            KeyCode::Enter => {
                let key = self.cursor_key();
                let mut field = self.sort_columns()[cursor];
                if order == SortOrder::Original {
                    field = if matches!(self.view, View::Projects | View::Sessions) { Sort::LastUsed } else { Sort::Path };
                }
                match self.view {
                    View::Projects => { self.sort = field; self.sort_order = order; }
                    View::Sessions => self.session_sort = (field, order),
                    View::Memory => self.memory_sort = (field, order),
                    _ => {}
                }
                if let Some(position) = key.and_then(|k| self.all_keys().iter().position(|v| *v == k)) {
                    self.cursor = position;
                }
                self.mode = Mode::Normal;
                return;
            }
            _ => {}
        }
        self.mode = Mode::SortMenu { cursor, order };
    }

    fn key_menu(&mut self, row: usize, key: KeyEvent) -> Option<Effect> {
        let Some(p) = self.rows.get(row) else {
            self.mode = Mode::Normal;
            return None;
        };
        let cwd = p.cwd.clone();
        let orphan = p.orphan;
        match key.code {
            KeyCode::Char('s') | KeyCode::Enter | KeyCode::Right => {
                self.mode = Mode::Normal;
                self.open_project(row);
            }
            KeyCode::Char('m') => {
                self.mode = Mode::Normal;
                self.open_memory(row);
            }
            KeyCode::Char('o') => self.open_sort(),
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('h') | KeyCode::Char('c') | KeyCode::Char('x') if orphan => {
                self.mode = Mode::Normal;
                self.status = format!("{} no longer exists", cwd.display());
            }
            KeyCode::Char('h') => {
                self.mode = Mode::Normal;
                return Some(Effect::Shell(cwd));
            }
            KeyCode::Char('c') => {
                self.mode = Mode::Normal;
                return Some(Effect::Claude(cwd));
            }
            KeyCode::Char('x') => {
                self.mode = Mode::Normal;
                return Some(Effect::Cd(cwd));
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        None
    }

    fn open_project(&mut self, row: usize) {
        self.proj = row;
        self.view = View::Sessions;
        self.selected.clear();
        self.clear_content();
        self.cursor = 0;
    }

    /// Shows the memory of project `row`, or says there is none.
    fn open_memory(&mut self, row: usize) {
        let Some(p) = self.rows.get(row) else { return };
        if p.memory.is_empty() {
            self.status = format!("{} has no auto-memory", p.cwd.display());
            return;
        }
        self.open_project(row);
        self.view = View::Memory;
    }

    /// A search job for `target`; hits of earlier jobs are ignored from now on.
    fn new_job(&mut self, text: String, scope: Option<PathBuf>, target: Target) -> Effect {
        self.last_job += 1;
        self.job = Some((self.last_job, target));
        Effect::Search(SearchJob { id: self.last_job, text, scope, memory: target == Target::Results })
    }

    /// Stops following the search in flight if it fills `target`.
    fn drop_job(&mut self, target: Target) {
        if self.job.is_some_and(|(_, t)| t == target) {
            self.job = None;
        }
    }

    /// A search is in flight. When this turns false the event loop stops the worker,
    /// so every way of dropping a search also cancels it.
    pub fn searching(&self) -> bool {
        self.job.is_some()
    }

    /// `F`: ask what to search for. The project list searches every project, the
    /// Sessions / Memory lists the drilled one, the results page the same scope again.
    fn ask_search(&mut self) {
        let scope = match self.view {
            View::Projects => None,
            View::Sessions | View::Memory => match self.rows.get(self.proj) {
                Some(p) => Some(p.dir.clone()),
                None => return,
            },
            View::Results => self.results_scope.clone(),
            View::Session | View::MemoryFile => return,
        };
        let place = match &scope {
            None => "all projects".to_string(),
            Some(dir) => self.rows.iter().find(|r| r.dir == *dir).map_or_else(|| dir.display().to_string(), |r| r.cwd.display().to_string()),
        };
        let text = self.results_query.clone();
        self.mode = Mode::Input { label: format!("Search {place} (every word must match)"), cursor: text.chars().count(), text, kind: InputKind::Search(scope) };
    }

    /// Shows the results page and starts filling it.
    fn search_results(&mut self, text: String, scope: Option<PathBuf>) -> Option<Effect> {
        Query::smart(&text)?;
        if self.view != View::Results {
            self.results_from = Origin { view: self.view, key: self.cursor_key(), filter: std::mem::take(&mut self.filter) };
        }
        // The new job replaces a content search in flight; keep what it found so far,
        // marked as stopped early.
        if self.job.is_some_and(|(_, t)| t == Target::Content) {
            self.content = Some(SearchState::Done { truncated: true });
        }
        self.view = View::Results;
        self.cursor = 0;
        self.results.clear();
        self.results_state = SearchState::Searching;
        self.results_query = text.clone();
        self.results_scope = scope.clone();
        Some(self.new_job(text, scope, Target::Results))
    }

    /// Sessions view: also list the sessions whose messages match the filter.
    fn search_content(&mut self) -> Option<Effect> {
        let dir = self.rows.get(self.proj)?.dir.clone();
        Query::smart(&self.filter)?;
        self.content = Some(SearchState::Searching);
        self.content_ids.clear();
        Some(self.new_job(self.filter.clone(), Some(dir), Target::Content))
    }

    fn clear_content(&mut self) {
        self.content = None;
        self.content_ids.clear();
        self.drop_job(Target::Content);
    }

    /// A hit of search `id`, from the worker. Hits of stale searches are dropped.
    pub fn search_hit(&mut self, id: u64, hit: Hit) {
        match self.job {
            Some((j, Target::Results)) if j == id => self.results.push(hit),
            Some((j, Target::Content)) if j == id => {
                if let Hit::Turn { session, .. } = &hit {
                    self.content_ids.insert(session_id(session));
                }
            }
            _ => {}
        }
    }

    /// Search `id` finished; `truncated`: it stopped at `SEARCH_LIMIT` hits.
    pub fn search_done(&mut self, id: u64, truncated: bool) {
        let state = SearchState::Done { truncated };
        match self.job {
            Some((j, Target::Results)) if j == id => self.results_state = state,
            Some((j, Target::Content)) if j == id => self.content = Some(state),
            _ => return,
        }
        self.job = None;
    }

    /// Switches from the current list to reading `view`, highlighting `find` and, when
    /// it is not empty, scrolling to `jump`.
    fn start_reading(&mut self, view: View, find: String, jump: Jump) {
        self.reading_from = self.view;
        self.list_cursor = self.cursor;
        self.scroll.set(0);
        self.view_dims.set((0, 0));
        self.find_hits.set((0, 0));
        self.pending_jump.set((!find.is_empty()).then_some(jump));
        self.find_cursor = find.chars().count();
        self.find = find;
        self.view = view;
    }

    /// Results page: read the session at the hit's message, or the memory file.
    fn open_hit(&mut self) {
        let Some(hit) = self.visible_results().get(self.cursor).map(|i| self.results[*i].clone()) else { return };
        let (Hit::Memory { project, .. } | Hit::Turn { project, .. }) = &hit;
        let Some(row) = self.rows.iter().position(|r| r.dir == project.dir) else {
            self.status = format!("{} is no longer listed", project.cwd.display());
            return;
        };
        self.proj = row;
        let find = self.results_query.clone();
        match hit {
            Hit::Turn { session, turn, .. } => {
                self.turns = load_turns(&session);
                self.reading_id = Some(session_id(&session));
                self.start_reading(View::Session, find, Jump::Turn(turn));
            }
            Hit::Memory { file, .. } => {
                let text = std::fs::read_to_string(&file.path).unwrap_or_else(|e| format!("(cannot read: {e})"));
                self.memo = Some((file.path, text));
                self.start_reading(View::MemoryFile, find, Jump::NextHit);
            }
        }
    }

    /// Where the cursor is, for the title bar: `n/total` and the full path (or session /
    /// memory file) of the row under it. `None` in the reading views.
    pub fn cursor_label(&self) -> Option<String> {
        let pos = |n: usize| format!("{}/{n}", (self.cursor + 1).min(n));
        match self.view {
            View::Projects => {
                let vis = self.visible_projects();
                Some(match vis.get(self.cursor) {
                    Some(i) => format!("{} › {}", pos(vis.len()), self.rows[*i].cwd.display()),
                    None => "0 project(s)".into(),
                })
            }
            View::Sessions => {
                let p = self.rows.get(self.proj)?;
                let vis = self.visible_sessions();
                let cur = vis.get(self.cursor).map(|i| &p.sessions[*i]);
                Some(match cur {
                    Some(s) => format!("{} › {} {} {}", p.cwd.display(), pos(vis.len()), s.id.chars().take(8).collect::<String>(), s.title.as_deref().unwrap_or("(untitled)")),
                    None => format!("{} › no sessions", p.cwd.display()),
                })
            }
            View::Memory => {
                let p = self.rows.get(self.proj)?;
                let vis = self.visible_memory();
                Some(match self.memory_under_cursor() {
                    Some(m) => format!("{} › memory › {} {}", p.cwd.display(), pos(vis.len()), m.file),
                    None => format!("{} › memory", p.cwd.display()),
                })
            }
            View::Results => Some(format!("search \"{}\" › {}", self.results_query, pos(self.visible_results().len()))),
            View::Session | View::MemoryFile => None,
        }
    }

    /// Enter / →: drill one level down.
    fn open(&mut self) {
        match self.view {
            View::Projects => {
                if let Some(i) = self.visible_projects().get(self.cursor).copied() {
                    self.open_project(i);
                }
            }
            View::Sessions => {
                let Some(p) = self.rows.get(self.proj) else { return };
                let Some(i) = self.visible_sessions().get(self.cursor).copied() else { return };
                let id = p.sessions[i].id.clone();
                self.turns = load_turns(&p.dir.join(format!("{id}.jsonl")));
                // Listed for its messages: highlight what matched.
                let find = if self.content_ids.contains(&id) { self.filter.clone() } else { String::new() };
                self.reading_id = Some(id);
                self.start_reading(View::Session, find, Jump::NextHit);
            }
            View::Memory => {
                let Some(path) = self.memory_under_cursor().map(|m| m.path.clone()) else { return };
                let text = std::fs::read_to_string(&path).unwrap_or_else(|e| format!("(cannot read: {e})"));
                self.memo = Some((path, text));
                self.start_reading(View::MemoryFile, String::new(), Jump::NextHit);
            }
            View::Results => self.open_hit(),
            View::Session | View::MemoryFile => {}
        }
    }

    /// Esc / ←: go one level up (in the project list: clear the filter; ← does nothing).
    fn back(&mut self) {
        match self.view {
            View::Session | View::MemoryFile => {
                self.view = self.reading_from;
                self.turns.clear();
                self.memo = None;
                self.reading_id = None;
                self.cursor = self.list_cursor;
            }
            View::Results => {
                self.drop_job(Target::Results);
                let o = self.results_from.clone();
                self.view = o.view;
                self.filter = o.filter;
                self.filter_cursor = self.filter.chars().count();
                self.cursor = o.key.and_then(|k| self.all_keys().iter().position(|v| *v == k)).unwrap_or(0);
            }
            View::Sessions | View::Memory => {
                self.view = View::Projects;
                self.selected.clear();
                // Back onto the project we came from (it may have moved after a sort or reload).
                self.cursor = self.visible_projects().iter().position(|i| *i == self.proj).unwrap_or(0);
                self.clear_content();
            }
            View::Projects => self.filter.clear(),
        }
    }

    fn max_scroll(&self) -> usize {
        let (h, total) = self.view_dims.get();
        total.saturating_sub(h)
    }

    fn key_session(&mut self, key: KeyEvent) -> Option<Effect> {
        let page = self.view_dims.get().0.saturating_sub(1).max(1) as isize;
        let delta = match key.code {
            KeyCode::Char('q') => return Some(Effect::Quit),
            KeyCode::Esc | KeyCode::Left => {
                self.back();
                return None;
            }
            KeyCode::Char('/') => {
                self.find_cursor = self.find.chars().count();
                self.mode = Mode::Find;
                return None;
            }
            KeyCode::Char('n') | KeyCode::Char('N') if !self.find.is_empty() => {
                self.pending_jump.set(Some(if key.code == KeyCode::Char('n') { Jump::NextHit } else { Jump::PrevHit }));
                return None;
            }
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::PageDown | KeyCode::Char(' ') => page,
            KeyCode::PageUp | KeyCode::Char('b') => -page,
            KeyCode::Home | KeyCode::Char('g') => isize::MIN / 2,
            KeyCode::End | KeyCode::Char('G') => isize::MAX / 2,
            KeyCode::Char('?') => {
                self.mode = Mode::Help;
                return None;
            }
            KeyCode::Char('e') if self.view == View::MemoryFile => return self.memo.as_ref().map(|(p, _)| Effect::EditMemory(p.clone())),
            _ => return None,
        };
        self.scroll.set((self.scroll.get() as isize).saturating_add(delta).clamp(0, self.max_scroll() as isize) as usize);
        None
    }

    fn key_normal(&mut self, key: KeyEvent) -> Option<Effect> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Effect::Quit);
        }
        self.status.clear();
        if matches!(self.view, View::Session | View::MemoryFile) {
            return self.key_session(key);
        }
        // The results page has no ticks, sorting or management keys.
        let list_key = matches!(key.code, KeyCode::Down | KeyCode::Up | KeyCode::PageDown | KeyCode::PageUp | KeyCode::Home | KeyCode::End)
            || matches!(key.code, KeyCode::Char('j' | 'k' | 'g' | 'G' | '/' | '?' | 'q' | 'F'));
        if self.view == View::Results && !list_key && !matches!(key.code, KeyCode::Esc | KeyCode::Left | KeyCode::Enter | KeyCode::Right) {
            return None;
        }
        match key.code {
            KeyCode::Char('q') => return Some(Effect::Quit),
            KeyCode::Esc => {
                if self.view == View::Projects && self.filter.is_empty() {
                    return Some(Effect::Quit);
                }
                self.back();
            }
            KeyCode::Left if self.view != View::Projects => self.back(),
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::PageDown => self.step(10),
            KeyCode::PageUp => self.step(-10),
            KeyCode::Home | KeyCode::Char('g') => self.cursor = 0,
            KeyCode::End | KeyCode::Char('G') => self.cursor = self.len().saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(k) = self.cursor_key() {
                    if !self.selected.remove(&k) {
                        self.selected.insert(k);
                    }
                    self.step(1);
                }
            }
            KeyCode::Char('a') => {
                let all = self.all_keys();
                if all.iter().all(|k| self.selected.contains(k)) {
                    self.selected.clear();
                } else {
                    self.selected.extend(all);
                }
            }
            KeyCode::Char('/') => {
                self.filter_cursor = self.filter.chars().count();
                self.mode = Mode::Filter;
            }
            KeyCode::Char('o') => {
                self.only_orphans = !self.only_orphans;
                self.clamp();
            }
            KeyCode::Char('s') => self.open_sort(),
            KeyCode::Enter if self.view == View::Projects => {
                if let Some(i) = self.visible_projects().get(self.cursor).copied() {
                    self.mode = Mode::Menu { row: i };
                }
            }
            KeyCode::Enter | KeyCode::Right => self.open(),
            KeyCode::Char('d') => self.ask_delete(),
            KeyCode::Char('m') => self.ask_path(true),
            KeyCode::Char('c') => self.ask_path(false),
            KeyCode::Char('M') if self.view == View::Projects => {
                if let Some(i) = self.visible_projects().get(self.cursor).copied() {
                    self.open_memory(i);
                }
            }
            KeyCode::Char('M') if self.view == View::Sessions => self.open_memory(self.proj),
            KeyCode::Char('S') if self.view == View::Memory => self.open_project(self.proj),
            KeyCode::Char('e') if self.view == View::Memory => {
                return self.memory_under_cursor().map(|m| Effect::EditMemory(m.path.clone()));
            }
            KeyCode::Char('e') => self.ask_export(),
            KeyCode::Char('x') if self.view == View::Memory => self.ask_export(),
            KeyCode::Char('F') => self.ask_search(),
            KeyCode::Char('r') => return Some(Effect::Reload),
            KeyCode::Char('?') => self.mode = Mode::Help,
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sess(id: &str, last: &str, bytes: u64) -> SessionStat {
        SessionStat { id: id.into(), title: Some(format!("title {id}")), last: Some(last.into()), bytes, messages: 2, ..Default::default() }
    }

    fn row(cwd: &str, orphan: bool, sessions: Vec<SessionStat>) -> ProjectRow {
        ProjectRow {
            dir: PathBuf::from(format!("/claude/projects/{}", cwd.replace('/', "-"))),
            cwd: PathBuf::from(cwd),
            orphan,
            bytes: sessions.iter().map(|s| s.bytes).sum(),
            messages: 0,
            last: sessions.iter().filter_map(|s| s.last.clone()).max(),
            sessions,
            memory: vec![],
        }
    }

    #[test]
    fn load_filters_projects_by_base_path() {
        let t = tempfile::tempdir().unwrap();
        let claude = t.path().join(".claude");
        for (name, cwd) in [("-a-one", "/a/one"), ("-a-one-sub", "/a/one/sub"), ("-b-two", "/b/two")] {
            let d = claude.join("projects").join(name);
            std::fs::create_dir_all(&d).unwrap();
            let line = format!("{{\"type\":\"user\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-01-01T00:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"hi\"}}}}\n");
            std::fs::write(d.join("s1.jsonl"), line).unwrap();
        }
        let cwds = |base: Option<&str>| {
            let mut v: Vec<String> = load(&claude, base.map(Path::new)).unwrap().iter().map(|r| r.cwd.display().to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(cwds(None).len(), 3);
        assert_eq!(cwds(Some("/a")), ["/a/one", "/a/one/sub"]);
        assert_eq!(cwds(Some("/a/one/sub")), ["/a/one/sub"]);
        assert!(cwds(Some("/nonexistent")).is_empty());
    }

    fn app() -> App {
        let mut app = App::new(vec![
            row("/b/beta", false, vec![sess("b1", "2026-02-01", 10), sess("b2", "2026-03-01", 20)]),
            row("/a/alpha", true, vec![sess("a1", "2026-01-01", 500)]),
            row("/c/gamma", false, vec![sess("c1", "2026-04-01", 5)]),
        ]);
        // Navigation fixtures use explicit path order.
        app.sort = Sort::Path;
        app.sort_order = SortOrder::Ascending;
        app
    }

    fn press(a: &mut App, keys: &str) -> Vec<Effect> {
        keys.chars().filter_map(|c| a.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
    }

    fn code(a: &mut App, c: KeyCode) -> Option<Effect> {
        a.handle_key(KeyEvent::new(c, KeyModifiers::NONE))
    }

    fn cwds(a: &App) -> Vec<String> {
        a.visible_projects().iter().map(|i| a.rows[*i].cwd.display().to_string()).collect()
    }

    #[test]
    fn enter_in_projects_opens_menu_with_shell_cd_and_sessions() {
        let mut a = app(); // sorted by path: alpha (orphan), beta, gamma
        code(&mut a, KeyCode::Down); // beta
        assert_eq!(code(&mut a, KeyCode::Enter), None);
        assert!(matches!(a.mode, Mode::Menu { .. }));
        assert_eq!(press(&mut a, "h"), vec![Effect::Shell(PathBuf::from("/b/beta"))]);
        assert_eq!(a.mode, Mode::Normal);
        code(&mut a, KeyCode::Enter);
        assert_eq!(press(&mut a, "c"), vec![Effect::Claude(PathBuf::from("/b/beta"))]);
        assert_eq!(a.mode, Mode::Normal);
        code(&mut a, KeyCode::Enter);
        assert_eq!(press(&mut a, "x"), vec![Effect::Cd(PathBuf::from("/b/beta"))]);
        code(&mut a, KeyCode::Enter);
        press(&mut a, "q"); // closes the menu, does not quit
        assert_eq!((a.mode.clone(), a.view), (Mode::Normal, View::Projects));
        code(&mut a, KeyCode::Enter);
        press(&mut a, "s");
        assert_eq!(a.view, View::Sessions);
        assert_eq!(a.rows[a.proj].cwd, PathBuf::from("/b/beta"));
    }

    #[test]
    fn menu_refuses_shell_and_cd_for_missing_directory() {
        let mut a = app();
        code(&mut a, KeyCode::Enter); // alpha is the orphan
        assert!(press(&mut a, "h").is_empty());
        assert!(a.status.contains("no longer exists"));
        code(&mut a, KeyCode::Enter);
        assert!(press(&mut a, "c").is_empty());
        code(&mut a, KeyCode::Enter);
        assert!(press(&mut a, "x").is_empty());
    }

    #[test]
    fn cursor_moves_and_clamps() {
        let mut a = app();
        press(&mut a, "kk");
        assert_eq!(a.cursor, 0);
        press(&mut a, "jjjjj");
        assert_eq!(a.cursor, 2);
        press(&mut a, "g");
        assert_eq!(a.cursor, 0);
        press(&mut a, "G");
        assert_eq!(a.cursor, 2);
    }

    #[test]
    fn sort_menu_applies_direction_and_restores_original() {
        let mut a = App::new(app().rows);
        assert_eq!(cwds(&a), ["/c/gamma", "/b/beta", "/a/alpha"]);
        press(&mut a, "s");
        assert!(matches!(a.mode, Mode::SortMenu { .. }));
        press(&mut a, "kd");
        code(&mut a, KeyCode::Enter);
        assert_eq!((a.sort, a.sort_order), (Sort::Size, SortOrder::Descending));
        assert_eq!(cwds(&a), ["/a/alpha", "/b/beta", "/c/gamma"]);
        press(&mut a, "sa");
        code(&mut a, KeyCode::Enter);
        assert_eq!(cwds(&a), ["/c/gamma", "/b/beta", "/a/alpha"]);
        press(&mut a, "so");
        code(&mut a, KeyCode::Enter);
        assert_eq!((a.sort, a.sort_order), (Sort::LastUsed, SortOrder::Original));
        assert_eq!(cwds(&a), ["/c/gamma", "/b/beta", "/a/alpha"]);
        press(&mut a, "sjd");
        code(&mut a, KeyCode::Esc);
        assert_eq!(a.sort_order, SortOrder::Original, "cancel keeps the active sort");
    }

    #[test]
    fn filter_and_orphan_view() {
        let mut a = app();
        press(&mut a, "/");
        assert_eq!(a.mode, Mode::Filter);
        press(&mut a, "BET");
        code(&mut a, KeyCode::Enter);
        assert_eq!(cwds(&a), ["/b/beta"]);
        code(&mut a, KeyCode::Esc);
        assert_eq!(cwds(&a).len(), 3, "esc clears the filter first");
        press(&mut a, "o");
        assert_eq!(cwds(&a), ["/a/alpha"]);
        press(&mut a, "o");
        assert_eq!(cwds(&a).len(), 3);
    }

    #[test]
    fn filter_clamps_cursor() {
        let mut a = app();
        press(&mut a, "G/alpha");
        code(&mut a, KeyCode::Enter);
        assert_eq!(a.cursor, 0);
    }

    #[test]
    fn tick_then_delete_asks_and_returns_effect() {
        let mut a = app();
        press(&mut a, " ");
        press(&mut a, " ");
        assert_eq!(a.selected.len(), 2);
        assert_eq!(a.cursor, 2);
        assert!(press(&mut a, "d").is_empty());
        let Mode::Confirm { question, .. } = &a.mode else { panic!("expected confirm") };
        assert!(question.contains("2 project folder(s)") && question.contains("3 session(s)"), "{question}");
        let eff = press(&mut a, "y");
        let [Effect::DeleteProjects(dirs)] = eff.as_slice() else { panic!("{eff:?}") };
        assert_eq!(dirs.len(), 2);
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn delete_without_ticks_uses_cursor_row_and_n_cancels() {
        let mut a = app();
        press(&mut a, "jd");
        let Mode::Confirm { effect: Effect::DeleteProjects(d), .. } = a.mode.clone() else { panic!() };
        assert_eq!(d, vec![PathBuf::from("/claude/projects/-b-beta")]);
        assert!(press(&mut a, "n").is_empty());
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn p_toggles_purge_config_only_inside_confirm() {
        let mut a = app();
        press(&mut a, "p");
        assert!(!a.purge_config);
        press(&mut a, "dp");
        assert!(a.purge_config);
    }

    #[test]
    fn drill_into_sessions_delete_and_export() {
        let mut a = app();
        press(&mut a, "j");
        code(&mut a, KeyCode::Right);
        assert_eq!(a.view, View::Sessions);
        assert_eq!(a.visible_sessions().len(), 2);
        press(&mut a, " ");
        press(&mut a, "d");
        let Mode::Confirm { effect: Effect::DeleteSessions { ids, .. }, .. } = a.mode.clone() else { panic!() };
        assert_eq!(ids, vec!["b2".to_string()], "sessions are newest first");
        press(&mut a, "n");
        press(&mut a, "e");
        let Mode::Input { text, .. } = &a.mode else { panic!() };
        assert_eq!(text, "b1.md");
        code(&mut a, KeyCode::Enter);
        press(&mut a, "m");
        assert_eq!(a.mode, Mode::Normal, "move is a project-level action");
        code(&mut a, KeyCode::Esc);
        assert_eq!(a.view, View::Projects);
    }

    fn session_app() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        let line = |t: &str, text: &str| format!("{{\"type\":\"{t}\",\"message\":{{\"role\":\"{t}\",\"content\":\"{text}\"}}}}\n");
        std::fs::write(d.path().join("s1.jsonl"), line("user", "hello there") + &line("assistant", "你好")).unwrap();
        let rows = session_rows(d.path());
        (d, App::new(rows))
    }

    fn session_rows(dir: &Path) -> Vec<ProjectRow> {
        let mut r = row("/p", false, vec![sess("s1", "2026-01-01", 5), sess("s0", "2025-01-01", 5)]);
        r.dir = dir.to_path_buf();
        vec![r]
    }

    #[test]
    fn arrows_mirror_enter_and_esc_and_session_opens() {
        let (_d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        assert_eq!(a.view, View::Sessions);
        code(&mut a, KeyCode::Down);
        code(&mut a, KeyCode::Up);
        code(&mut a, KeyCode::Right);
        assert_eq!(a.view, View::Session);
        assert_eq!(a.turns.len(), 2);
        code(&mut a, KeyCode::Left);
        assert_eq!(a.view, View::Sessions);
        code(&mut a, KeyCode::Down);
        code(&mut a, KeyCode::Enter);
        assert!(a.turns.is_empty(), "s0 has no file");
        code(&mut a, KeyCode::Esc);
        assert_eq!((a.view, a.cursor), (View::Sessions, 1), "cursor restored");
        code(&mut a, KeyCode::Left);
        assert_eq!(a.view, View::Projects);
        assert_eq!(code(&mut a, KeyCode::Left), None, "left never quits");
        assert_eq!(a.view, View::Projects);
    }

    #[test]
    fn session_view_scroll_clamps() {
        let (_d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        code(&mut a, KeyCode::Right);
        a.view_dims.set((5, 12));
        press(&mut a, "G");
        assert_eq!(a.scroll.get(), 7);
        press(&mut a, "j");
        assert_eq!(a.scroll.get(), 7);
        code(&mut a, KeyCode::PageUp);
        assert_eq!(a.scroll.get(), 3);
        press(&mut a, "g");
        assert_eq!(a.scroll.get(), 0);
        press(&mut a, "k");
        assert_eq!(a.scroll.get(), 0);
    }

    #[test]
    fn input_edits_text_and_returns_move_effect() {
        let mut a = app();
        press(&mut a, "m");
        for _ in 0.."/a/alpha".len() {
            code(&mut a, KeyCode::Backspace);
        }
        press(&mut a, "/x/y");
        let eff = code(&mut a, KeyCode::Enter);
        assert_eq!(eff, Some(Effect::Move { src: PathBuf::from("/a/alpha"), dst: "/x/y".into() }));
    }

    #[test]
    fn empty_input_and_esc_do_nothing() {
        let mut a = app();
        press(&mut a, "c");
        for _ in 0..20 {
            code(&mut a, KeyCode::Backspace);
        }
        assert_eq!(code(&mut a, KeyCode::Enter), None);
        press(&mut a, "c");
        assert_eq!(code(&mut a, KeyCode::Esc), None);
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn quit_keys() {
        assert_eq!(press(&mut app(), "q"), vec![Effect::Quit]);
        assert_eq!(code(&mut app(), KeyCode::Esc), Some(Effect::Quit));
        let mut a = app();
        assert_eq!(a.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), Some(Effect::Quit));
    }

    fn memory_app() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        let mem = d.path().join("memory");
        std::fs::create_dir_all(&mem).unwrap();
        std::fs::write(mem.join("MEMORY.md"), "- [A](a.md) — first\n").unwrap();
        std::fs::write(mem.join("a.md"), "---\nname: a\ndescription: first\n---\nalpha body\n").unwrap();
        let mut r = row("/p", false, vec![]);
        r.dir = d.path().to_path_buf();
        r.memory = memory::list(&r.dir);
        let mut plain = row("/q", false, vec![sess("q1", "2026-01-01", 1)]);
        plain.dir = d.path().join("none");
        let mut app = App::new(vec![r, plain]);
        app.sort = Sort::Path;
        app.sort_order = SortOrder::Ascending;
        (d, app)
    }

    #[test]
    fn menu_m_opens_memory_and_refuses_without_memory() {
        let (_d, mut a) = memory_app();
        code(&mut a, KeyCode::Down); // /q has no memory
        code(&mut a, KeyCode::Enter);
        press(&mut a, "m");
        assert!(a.status.contains("no auto-memory"));
        assert_eq!(a.view, View::Projects);
        code(&mut a, KeyCode::Up);
        code(&mut a, KeyCode::Enter);
        press(&mut a, "m");
        assert_eq!(a.view, View::Memory);
        assert_eq!(a.visible_memory().len(), 2);
        code(&mut a, KeyCode::Left);
        assert_eq!(a.view, View::Projects);
    }

    #[test]
    fn edit_line_moves_caret_and_edits_in_the_middle() {
        let k = |c| KeyEvent::new(c, KeyModifiers::NONE);
        let (mut t, mut c) = ("ab中d".to_string(), 4);
        edit_line(&mut t, &mut c, k(KeyCode::Left));
        edit_line(&mut t, &mut c, k(KeyCode::Char('X')));
        assert_eq!((t.as_str(), c), ("ab中Xd", 4));
        edit_line(&mut t, &mut c, k(KeyCode::Backspace));
        edit_line(&mut t, &mut c, k(KeyCode::Backspace));
        assert_eq!((t.as_str(), c), ("abd", 2));
        edit_line(&mut t, &mut c, k(KeyCode::Home));
        edit_line(&mut t, &mut c, k(KeyCode::Delete));
        assert_eq!((t.as_str(), c), ("bd", 0));
        edit_line(&mut t, &mut c, k(KeyCode::End));
        assert_eq!(c, 2);
    }

    #[test]
    fn memory_view_reads_edits_deletes_and_exports() {
        let (d, mut a) = memory_app();
        code(&mut a, KeyCode::Enter);
        press(&mut a, "m");
        code(&mut a, KeyCode::Down); // a.md
        assert_eq!(press(&mut a, "e"), vec![Effect::EditMemory(d.path().join("memory/a.md"))]);
        code(&mut a, KeyCode::Enter);
        assert_eq!(a.view, View::MemoryFile);
        assert!(a.memo.as_ref().unwrap().1.contains("alpha body"));
        assert_eq!(press(&mut a, "e"), vec![Effect::EditMemory(d.path().join("memory/a.md"))]);
        code(&mut a, KeyCode::Esc);
        assert_eq!((a.view, a.cursor), (View::Memory, 1));
        press(&mut a, "d");
        let Mode::Confirm { effect, question } = a.mode.clone() else { panic!() };
        assert!(!question.contains("index"), "{question}");
        assert_eq!(effect, Effect::DeleteMemory { dir: d.path().to_path_buf(), files: vec!["a.md".into()] });
        press(&mut a, "p");
        assert!(!a.purge_config, "purge config does not apply to memory");
        press(&mut a, "n");
        press(&mut a, "x");
        let Mode::Input { text, .. } = &a.mode else { panic!() };
        assert_eq!(text, "p-memory.md");
        assert_eq!(code(&mut a, KeyCode::Enter), Some(Effect::ExportMemory { dir: d.path().to_path_buf(), path: "p-memory.md".into() }));
    }

    #[test]
    fn reload_keeps_an_open_memory_file_with_fresh_text() {
        let (d, mut a) = memory_app();
        code(&mut a, KeyCode::Enter);
        press(&mut a, "m");
        code(&mut a, KeyCode::Down);
        code(&mut a, KeyCode::Right);
        std::fs::write(d.path().join("memory/a.md"), "edited\n").unwrap();
        let rows = std::mem::take(&mut a.rows);
        a.reload(rows);
        assert_eq!((a.view, a.memo.as_ref().unwrap().1.as_str()), (View::MemoryFile, "edited\n"));
        std::fs::remove_file(d.path().join("memory/a.md")).unwrap();
        let rows = std::mem::take(&mut a.rows);
        a.reload(rows);
        assert_eq!(a.view, View::Memory);
    }

    #[test]
    fn capital_m_opens_memory_from_projects_and_sessions() {
        let (_d, mut a) = memory_app(); // /p has memory, /q has none
        press(&mut a, "jM");
        assert!(a.status.contains("no auto-memory"));
        assert_eq!(a.view, View::Projects);
        press(&mut a, "kM");
        assert_eq!(a.view, View::Memory);
        press(&mut a, "S");
        assert_eq!(a.view, View::Sessions);
        press(&mut a, "M");
        assert_eq!((a.view, a.rows[a.proj].cwd.clone()), (View::Memory, PathBuf::from("/p")));
    }

    #[test]
    fn going_back_returns_to_the_project_we_opened() {
        let mut a = app(); // alpha, beta, gamma
        press(&mut a, "jj");
        code(&mut a, KeyCode::Right);
        code(&mut a, KeyCode::Left);
        assert_eq!(a.cursor, 2);
        code(&mut a, KeyCode::Enter);
        press(&mut a, "s");
        code(&mut a, KeyCode::Esc);
        assert_eq!(cwds(&a)[a.cursor], "/c/gamma");
        code(&mut a, KeyCode::Right);
        a.sort = Sort::LastUsed;
        a.sort_order = SortOrder::Descending; // project order changes while browsing sessions
        code(&mut a, KeyCode::Left);
        assert_eq!(cwds(&a)[a.cursor], "/c/gamma", "found again after a re-sort");
    }

    #[test]
    fn cursor_label_names_the_row_under_the_cursor() {
        let mut a = app();
        press(&mut a, "j");
        assert_eq!(a.cursor_label().unwrap(), "2/3 › /b/beta");
        code(&mut a, KeyCode::Right);
        assert_eq!(a.cursor_label().unwrap(), "/b/beta › 1/2 b2 title b2");
        press(&mut a, "/zzz");
        assert_eq!(a.cursor_label().unwrap(), "/b/beta › no sessions");
    }

    #[test]
    fn question_mark_in_the_menu_opens_help() {
        let mut a = app();
        code(&mut a, KeyCode::Enter);
        press(&mut a, "?");
        assert_eq!(a.mode, Mode::Help);
    }

    fn turn_hit(dir: &Path, id: &str, turn: usize) -> Hit {
        let snippet = crate::search::Snippet { text: "hello there".into(), ranges: vec![(0, 5)] };
        let project = crate::scan::Project { dir: dir.to_path_buf(), cwd: "/p".into() };
        Hit::Turn { project, session: dir.join(format!("{id}.jsonl")), turn, role: "user", timestamp: None, snippet }
    }

    #[test]
    fn f_asks_for_a_search_scoped_to_where_it_was_pressed() {
        let mut a = app();
        press(&mut a, "F");
        assert!(matches!(a.mode, Mode::Input { kind: InputKind::Search(None), .. }), "{:?}", a.mode);
        press(&mut a, "needle");
        assert_eq!(code(&mut a, KeyCode::Enter), Some(Effect::Search(SearchJob { id: 1, text: "needle".into(), scope: None, memory: true })));
        assert_eq!((a.view, a.results_state), (View::Results, SearchState::Searching));
        assert!(press(&mut a, "sd ").is_empty() && a.mode == Mode::Normal, "no sorting, deleting or ticking here");
        assert!(a.searching());
        assert_eq!(code(&mut a, KeyCode::Esc), None);
        assert_eq!(a.view, View::Projects);
        assert!(!a.searching(), "leaving the results stops the search");
        press(&mut a, "j");
        code(&mut a, KeyCode::Right);
        press(&mut a, "F");
        let Mode::Input { text, .. } = &a.mode else { panic!() };
        assert_eq!(text, "needle", "the last query is offered again");
        let eff = code(&mut a, KeyCode::Enter);
        assert_eq!(eff, Some(Effect::Search(SearchJob { id: 2, text: "needle".into(), scope: Some("/claude/projects/-b-beta".into()), memory: true })));
    }

    #[test]
    fn hits_of_the_current_search_accumulate_and_stale_ones_are_dropped() {
        let (d, mut a) = session_app();
        press(&mut a, "Fhello");
        code(&mut a, KeyCode::Enter);
        a.search_hit(1, turn_hit(d.path(), "s1", 0));
        a.search_hit(1, turn_hit(d.path(), "s1", 1));
        a.search_hit(7, turn_hit(d.path(), "s1", 1));
        a.search_done(7, false);
        assert_eq!((a.results.len(), a.results_state), (2, SearchState::Searching));
        a.search_done(1, true);
        assert_eq!(a.results_state, SearchState::Done { truncated: true });
        a.search_hit(1, turn_hit(d.path(), "s1", 1));
        assert_eq!(a.len(), 2, "nothing arrives after done");
        press(&mut a, "/zzz");
        assert_eq!(a.len(), 0, "the hits can be filtered");
    }

    #[test]
    fn opening_a_hit_reads_the_session_at_the_match_and_esc_goes_back_the_same_way() {
        let (d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        code(&mut a, KeyCode::Down); // s0
        press(&mut a, "Fhello");
        code(&mut a, KeyCode::Enter);
        a.search_hit(1, turn_hit(d.path(), "s1", 1));
        code(&mut a, KeyCode::Enter);
        assert_eq!((a.view, a.reading_id.as_deref(), a.turns.len()), (View::Session, Some("s1"), 2));
        assert_eq!((a.find.as_str(), a.pending_jump.get()), ("hello", Some(Jump::Turn(1))));
        assert_eq!(code(&mut a, KeyCode::Esc), None);
        assert_eq!(a.view, View::Results);
        code(&mut a, KeyCode::Left);
        assert!(!a.searching());
        assert_eq!((a.view, a.cursor), (View::Sessions, 1), "back on s0");
    }

    #[test]
    fn results_restore_the_list_filter_on_the_way_back() {
        let mut a = app();
        press(&mut a, "/beta");
        code(&mut a, KeyCode::Enter);
        press(&mut a, "Fx");
        code(&mut a, KeyCode::Enter);
        assert!(a.filter.is_empty(), "the list filter does not hide hits");
        code(&mut a, KeyCode::Esc);
        assert_eq!((a.view, a.filter.as_str(), cwds(&a)), (View::Projects, "beta", vec!["/b/beta".to_string()]));
    }

    #[test]
    fn results_return_to_a_session_listed_by_its_messages() {
        let (d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        press(&mut a, "/hello");
        code(&mut a, KeyCode::Enter);
        a.search_hit(1, turn_hit(d.path(), "s1", 0));
        a.search_hit(1, turn_hit(d.path(), "s0", 0));
        a.search_done(1, false);
        press(&mut a, "j"); // s0, 2/2
        press(&mut a, "Fhello");
        code(&mut a, KeyCode::Enter);
        press(&mut a, "/zz");
        code(&mut a, KeyCode::Esc); // filtering the hits leaves the list's content matches alone
        code(&mut a, KeyCode::Esc);
        assert_eq!((a.view, a.filter.as_str(), a.cursor), (View::Sessions, "hello", 1));
        assert_eq!(a.visible_sessions().len(), 2);
    }

    #[test]
    fn f_while_the_content_search_runs_keeps_what_it_found() {
        let (d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        press(&mut a, "/hello");
        code(&mut a, KeyCode::Enter);
        a.search_hit(1, turn_hit(d.path(), "s1", 0));
        press(&mut a, "Fhello");
        code(&mut a, KeyCode::Enter);
        assert_eq!(a.content, Some(SearchState::Done { truncated: true }), "stopped early");
        a.search_hit(1, turn_hit(d.path(), "s0", 0));
        code(&mut a, KeyCode::Esc);
        assert_eq!(a.visible_sessions(), vec![0], "late hits of the replaced search are dropped");
    }

    #[test]
    fn sessions_filter_also_lists_sessions_whose_messages_match() {
        let (d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        press(&mut a, "/hello");
        assert!(a.visible_sessions().is_empty(), "no title or id holds it");
        let eff = code(&mut a, KeyCode::Enter);
        assert_eq!(eff, Some(Effect::Search(SearchJob { id: 1, text: "hello".into(), scope: Some(d.path().to_path_buf()), memory: false })));
        a.search_hit(1, turn_hit(d.path(), "s1", 0));
        a.search_done(1, false);
        assert_eq!((a.visible_sessions(), a.content), (vec![0], Some(SearchState::Done { truncated: false })));
        code(&mut a, KeyCode::Enter);
        assert_eq!((a.view, a.find.as_str(), a.pending_jump.get()), (View::Session, "hello", Some(Jump::NextHit)));
        code(&mut a, KeyCode::Esc);
        assert_eq!(a.visible_sessions(), vec![0], "still listed after reading");
        // Editing the filter drops the content matches and stops a search in flight.
        code(&mut a, KeyCode::Enter); // not in Filter mode: reads again
        code(&mut a, KeyCode::Esc);
        press(&mut a, "/");
        code(&mut a, KeyCode::Enter);
        assert!(a.searching());
        press(&mut a, "/x");
        assert!(a.content.is_none() && a.content_ids.is_empty() && !a.searching());
        code(&mut a, KeyCode::Esc);
        code(&mut a, KeyCode::Esc);
        assert_eq!(a.view, View::Projects);
    }

    #[test]
    fn find_while_reading_sets_text_and_jumps() {
        let (_d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        code(&mut a, KeyCode::Right);
        assert!(a.find.is_empty() && a.pending_jump.get().is_none());
        press(&mut a, "n");
        assert!(a.pending_jump.get().is_none(), "n does nothing without find text");
        press(&mut a, "/");
        assert_eq!(a.mode, Mode::Find);
        press(&mut a, "you");
        code(&mut a, KeyCode::Enter);
        assert_eq!((a.find.as_str(), a.pending_jump.take()), ("you", Some(Jump::NextHit)));
        press(&mut a, "N");
        assert_eq!(a.pending_jump.take(), Some(Jump::PrevHit));
        press(&mut a, "/");
        code(&mut a, KeyCode::Esc);
        assert!(a.find.is_empty());
        assert_eq!(a.view, View::Session, "Esc in find only clears it");
    }

    #[test]
    fn refresh_keeps_reading_and_returns_to_where_it_was_opened_from() {
        let (d, mut a) = session_app();
        code(&mut a, KeyCode::Right);
        code(&mut a, KeyCode::Enter);
        a.refresh(session_rows(d.path()));
        assert_eq!(a.view, View::Session, "reading from the list survives a refresh");
        code(&mut a, KeyCode::Esc);
        press(&mut a, "Fhello");
        code(&mut a, KeyCode::Enter);
        a.search_hit(1, turn_hit(d.path(), "s1", 0));
        code(&mut a, KeyCode::Enter);
        a.refresh(session_rows(d.path()));
        assert_eq!((a.view, a.reading_from), (View::Session, View::Results));
        let mut rows = session_rows(d.path());
        rows[0].sessions.retain(|s| s.id != "s1");
        a.refresh(rows);
        assert_eq!((a.view, a.results.len()), (View::Results, 1), "the session is gone: back to the results");
        code(&mut a, KeyCode::Enter);
        a.reload(vec![]);
        assert_eq!(a.view, View::Results, "reload also returns to the results");
    }

    #[test]
    fn reload_drops_ticks_and_keeps_cursor_valid() {
        let mut a = app();
        press(&mut a, "G ");
        a.reload(vec![row("/only", false, vec![])]);
        assert!(a.selected.is_empty());
        assert_eq!(a.cursor, 0);
    }
}
