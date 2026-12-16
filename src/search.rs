use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;

use crate::export::load_turns;
use crate::memory::{self, MemoryFile};
use crate::scan::{Project, list_all_projects, list_projects, resolve, session_files};
use crate::stats::analyze_session;
use crate::style;

pub struct Opts {
    pub claude_dir: PathBuf,
    pub query: Query,
    /// Only sessions of this directory and below; `None` searches everything.
    pub path: Option<PathBuf>,
    /// Stop after this many matching messages.
    pub limit: usize,
    /// Also search the auto-memory files (one hit per file).
    pub memory: bool,
}

/// Whitespace-separated terms that must all occur (AND); `"..."` keeps spaces in a term.
#[derive(Debug, Clone)]
pub struct Query {
    /// Already case-folded when `ignore_case`.
    terms: Vec<String>,
    ignore_case: bool,
}

/// One case-folded char per char, so char positions stay the same as in the original text.
fn fold(s: &str) -> String {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// Part of a matching line, with the char ranges (end exclusive) to highlight.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub text: String,
    pub ranges: Vec<(usize, usize)>,
}

impl Query {
    /// `None` when there is nothing to search for.
    pub fn parse(text: &str, ignore_case: bool) -> Option<Query> {
        let (mut terms, mut cur, mut quoted) = (Vec::new(), String::new(), false);
        for c in text.chars() {
            if c == '"' {
                quoted = !quoted;
            } else if c.is_whitespace() && !quoted {
                terms.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        }
        terms.push(cur);
        let terms: Vec<String> =
            terms.into_iter().filter(|t| !t.is_empty()).map(|t| if ignore_case { fold(&t) } else { t }).collect();
        (!terms.is_empty()).then_some(Query { terms, ignore_case })
    }

    /// Smart case: ignore case unless the text has an uppercase letter.
    pub fn smart(text: &str) -> Option<Query> {
        Query::parse(text, !text.chars().any(char::is_uppercase))
    }

    fn folded<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        if self.ignore_case { fold(text).into() } else { text.into() }
    }

    /// Every term occurs somewhere in `text`.
    pub fn matches(&self, text: &str) -> bool {
        let text = self.folded(text);
        self.terms.iter().all(|t| text.contains(t.as_str()))
    }

    /// Char ranges (end exclusive) of every occurrence of every term in `line`, sorted and merged.
    pub fn ranges(&self, line: &str) -> Vec<(usize, usize)> {
        let line = self.folded(line);
        let mut all: Vec<(usize, usize)> = Vec::new();
        for t in &self.terms {
            let len = t.chars().count();
            for (b, _) in line.match_indices(t.as_str()) {
                let start = line[..b].chars().count();
                all.push((start, start + len));
            }
        }
        all.sort();
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (s, e) in all {
            match out.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => out.push((s, e)),
            }
        }
        out
    }

    /// The first line holding the first term, cut down around it (tabs become spaces).
    pub fn snippet(&self, text: &str) -> Option<Snippet> {
        let first = &self.terms[0];
        let (line, idx) = text.lines().find_map(|l| {
            let f = self.folded(l);
            f.find(first.as_str()).map(|b| (l, f[..b].chars().count()))
        })?;
        let chars: Vec<char> = line.chars().collect();
        let klen = first.chars().count();
        let (start, end) = (idx.saturating_sub(40), (idx + klen + 60).min(chars.len()));
        let mut text: String = chars[start..end].iter().collect();
        if start > 0 {
            text.insert(0, '…');
        }
        if end < chars.len() {
            text.push('…');
        }
        let text = text.replace('\t', " ");
        let ranges = self.ranges(&text);
        Some(Snippet { text, ranges })
    }
}

/// One search result, in the order `scan` finds them.
#[derive(Debug, Clone)]
pub enum Hit {
    Memory { project: Project, file: MemoryFile, snippet: Snippet },
    Turn {
        project: Project,
        session: PathBuf,
        /// Index into `export::load_turns(&session)`.
        turn: usize,
        role: &'static str,
        timestamp: Option<String>,
        snippet: Snippet,
    },
}

/// A memory file that matched, with the snippet of its first matching line.
pub type MemoryHit = (Project, MemoryFile, Snippet);

/// Memory files of the projects at or below `base` holding every term of `q`.
pub fn memory_hits(claude_dir: &Path, base: Option<&Path>, q: &Query) -> Result<Vec<MemoryHit>> {
    let mut out = Vec::new();
    let skip = |p: &Project| base.is_some_and(|b| !p.cwd.starts_with(b));
    let _ = scan_memory(claude_dir, &skip, q, &|| false, &mut |h| {
        if let Hit::Memory { project, file, snippet } = h {
            out.push((project, file, snippet));
        }
        ControlFlow::Continue(())
    })?;
    Ok(out)
}

/// The memory half of `scan`; `Break` when it was stopped.
fn scan_memory(
    claude_dir: &Path,
    skip: &dyn Fn(&Project) -> bool,
    q: &Query,
    cancelled: &dyn Fn() -> bool,
    on_hit: &mut dyn FnMut(Hit) -> ControlFlow<()>,
) -> Result<ControlFlow<()>> {
    for p in list_all_projects(claude_dir)? {
        if skip(&p) {
            continue;
        }
        if cancelled() {
            return Ok(ControlFlow::Break(()));
        }
        for file in memory::list(&p.dir) {
            let text = std::fs::read_to_string(&file.path).unwrap_or_default();
            if !q.matches(&text) {
                continue;
            }
            let Some(snippet) = q.snippet(&text) else { continue };
            if on_hit(Hit::Memory { project: p.clone(), file, snippet }).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Feeds every hit to `on_hit`: memory files first (when `memory`), then messages, session by session.
/// `base` keeps projects whose directory is at or below it; `scope_dir` keeps only the
/// project whose folder under `<claude>/projects` is exactly that. `on_hit` returning
/// `Break` stops the scan; so does `cancel` turning true, checked before each project's
/// memory and each session file so a scan with few hits can still stop promptly.
pub fn scan(
    claude_dir: &Path,
    base: Option<&Path>,
    scope_dir: Option<&Path>,
    q: &Query,
    memory: bool,
    cancel: Option<&AtomicBool>,
    mut on_hit: impl FnMut(Hit) -> ControlFlow<()>,
) -> Result<()> {
    let skip = |p: &Project| base.is_some_and(|b| !p.cwd.starts_with(b)) || scope_dir.is_some_and(|d| p.dir != d);
    let cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    if memory && scan_memory(claude_dir, &skip, q, &cancelled, &mut on_hit)?.is_break() {
        return Ok(());
    }
    for p in list_projects(claude_dir)? {
        if skip(&p) {
            continue;
        }
        for f in session_files(&p.dir) {
            if cancelled() {
                return Ok(());
            }
            for (i, t) in load_turns(&f).into_iter().enumerate() {
                if !q.matches(&t.text) {
                    continue;
                }
                let Some(snippet) = q.snippet(&t.text) else { continue };
                let hit = Hit::Turn { project: p.clone(), session: f.clone(), turn: i, role: t.role, timestamp: t.timestamp, snippet };
                if on_hit(hit).is_break() {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// The snippet text with every range painted bold yellow.
fn highlight(s: &Snippet) -> String {
    let chars: Vec<char> = s.text.chars().collect();
    let (mut out, mut pos) = (String::new(), 0);
    for &(a, b) in &s.ranges {
        out.extend(&chars[pos..a]);
        out.push_str(&style::bold_yellow(&chars[a..b].iter().collect::<String>()));
        pos = b;
    }
    out.extend(&chars[pos..]);
    out
}

/// Prints a session header (id, title, directory) and its hit lines.
fn print_session((file, cwd, lines): (PathBuf, PathBuf, Vec<String>)) {
    let s = analyze_session(&file);
    println!(
        "{}  {}  {}",
        style::yellow(&s.id[..s.id.len().min(8)]),
        style::bold(s.title.as_deref().unwrap_or("(untitled)")),
        style::cyan(&cwd.display().to_string())
    );
    for l in lines {
        println!("{l}");
    }
}

pub fn run(o: &Opts) -> Result<()> {
    let base = o.path.as_deref().map(resolve).transpose()?;
    let (mut hits, mut sessions_hit, mut memory_hit) = (0, 0, 0);
    // The session being collected: its file, directory and hit lines.
    let mut group: Option<(PathBuf, PathBuf, Vec<String>)> = None;
    scan(&o.claude_dir, base.as_deref(), None, &o.query, o.memory, None, |hit| {
        if hits >= o.limit {
            return ControlFlow::Break(());
        }
        match hit {
            Hit::Memory { project, file, snippet } => {
                if memory_hit == 0 {
                    println!("{}", style::bold_cyan("Memory"));
                }
                println!("{}  {}", style::yellow(&file.file), style::cyan(&project.cwd.display().to_string()));
                println!("  {}", highlight(&snippet));
                memory_hit += 1;
            }
            Hit::Turn { project, session, role, timestamp, snippet, .. } => {
                if group.as_ref().is_none_or(|g| g.0 != session) {
                    match group.take() {
                        Some(g) => print_session(g),
                        None if memory_hit > 0 => println!(),
                        None => {}
                    }
                    sessions_hit += 1;
                    group = Some((session, project.cwd, Vec::new()));
                }
                let who = if role == "user" { "user" } else { "assistant" };
                let when = timestamp.map(|s| s.chars().take(16).collect::<String>().replace('T', " ")).unwrap_or_default();
                let line = format!("  {} {}  {}", style::dim(&format!("{who:<9}")), style::dim(&when), highlight(&snippet));
                if let Some(g) = group.as_mut() {
                    g.2.push(line);
                }
            }
        }
        hits += 1;
        if hits >= o.limit { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    })?;
    match group {
        Some(g) => print_session(g),
        None if memory_hit > 0 && hits < o.limit => println!(),
        None => {}
    }
    if hits >= o.limit {
        println!("{}", style::dim(&format!("(stopped at {} matches; raise --limit to see more)", o.limit)));
    }
    if hits == 0 {
        println!("{}", style::dim("(no matches)"));
    } else if hits < o.limit {
        let mem = if memory_hit > 0 { format!(" and {memory_hit} memory file(s)") } else { String::new() };
        println!("{}", style::dim(&format!("{hits} match(es) in {sessions_hit} session(s){mem}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str, ignore_case: bool) -> Query {
        Query::parse(text, ignore_case).unwrap()
    }

    #[test]
    fn parse_splits_words_and_keeps_quoted_phrases() {
        assert_eq!(q(r#"foo "bar baz"  qux"#, false).terms, ["foo", "bar baz", "qux"]);
        assert_eq!(q("Foo", true).terms, ["foo"]);
        assert!(Query::parse("   ", false).is_none());
        assert!(Query::parse(r#""""#, false).is_none());
    }

    #[test]
    fn matches_needs_every_term() {
        let query = q("needle hay", false);
        assert!(query.matches("hay\nwith a needle"));
        assert!(!query.matches("only a needle"));
        assert!(q(r#""the needle""#, false).matches("find the needle"));
        assert!(!q(r#""the needle""#, false).matches("the big needle"));
    }

    #[test]
    fn smart_case_ignores_case_only_for_lowercase_queries() {
        assert!(Query::smart("needle").unwrap().matches("NEEDLE"));
        assert!(!Query::smart("Needle").unwrap().matches("needle"));
        assert!(Query::smart("Needle").unwrap().matches("a Needle"));
    }

    #[test]
    fn ranges_are_char_based_and_merged() {
        assert_eq!(q("ab bc", false).ranges("xabcx abq"), [(1, 4), (6, 8)]);
        assert_eq!(q("關鍵 字", false).ranges("找到關鍵字和字"), [(2, 5), (6, 7)]);
        assert_eq!(q("needle", true).ranges("A NEEDLE"), [(2, 8)]);
        // 'İ' lowercases to two chars; positions must still count it as one.
        assert_eq!(q("istanbul", true).ranges("İstanbul x"), [(0, 8)]);
        assert_eq!(q("x", true).ranges("İİ x"), [(3, 4)]);
    }

    #[test]
    fn snippet_finds_first_term_and_trims_context() {
        let s = q("quick fox", true).snippet("first line\nthe Quick brown fox").unwrap();
        assert_eq!(s, Snippet { text: "the Quick brown fox".into(), ranges: vec![(4, 9), (16, 19)] });
        assert!(q("quick", false).snippet("the Quick brown fox").is_none());
        let long = format!("{}needle{}", "a".repeat(100), "b".repeat(100));
        let s = q("needle", false).snippet(&long).unwrap();
        assert!(s.text.starts_with('…') && s.text.ends_with('…'));
        assert_eq!(s.ranges, [(41, 47)]);
        let s = q("關鍵字", false).snippet("找到這個關鍵字在這裡").unwrap();
        assert_eq!(s.ranges, [(4, 7)]);
        let s = q("bul", true).snippet("İstanbul x").unwrap();
        assert_eq!(s, Snippet { text: "İstanbul x".into(), ranges: vec![(5, 8)] });
    }

    /// `<root>/.claude` with projects `a` and `b`; each has a memory note and one session.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = crate::scan::resolve(tmp.path()).unwrap();
        let claude = root.join(".claude");
        for name in ["a", "b"] {
            let cwd = root.join(name);
            std::fs::create_dir_all(&cwd).unwrap();
            let dir = claude.join("projects").join(crate::encode::encode_path(&cwd));
            std::fs::create_dir_all(dir.join("memory")).unwrap();
            std::fs::write(dir.join("memory").join("note.md"), format!("---\nname: n\n---\nUse the Needle\nin {name}\n")).unwrap();
            let line = |role: &str, text: &str| {
                serde_json::json!({ "type": role, "cwd": cwd, "timestamp": "2026-01-02T03:04:05Z", "message": { "content": text } })
                    .to_string()
            };
            let body = [line("user", "find the needle"), line("assistant", "no hay here"), line("user", "needle and hay")].join("\n");
            std::fs::write(dir.join(format!("{name}0000-session.jsonl")), body).unwrap();
        }
        (tmp, root, claude)
    }

    #[test]
    fn memory_hits_need_every_term_and_respect_path_and_case() {
        let (_tmp, root, claude) = fixture();
        assert_eq!(memory_hits(&claude, None, &q("needle", true)).unwrap().len(), 2);
        assert!(memory_hits(&claude, None, &q("needle", false)).unwrap().is_empty());
        // Terms on different lines of the same file still match.
        let only_a = memory_hits(&claude, Some(&root.join("a")), &q(r#"Needle "in a""#, false)).unwrap();
        assert_eq!(only_a.len(), 1);
        assert_eq!(only_a[0].2.text, "Use the Needle");
    }

    #[test]
    fn scan_reports_turns_within_scope_and_stops_on_break() {
        let (_tmp, root, claude) = fixture();
        let query = q("needle hay", false);
        let mut found = Vec::new();
        scan(&claude, None, None, &query, false, None, |h| {
            if let Hit::Turn { turn, role, .. } = h {
                found.push((turn, role));
            }
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(found, [(2, "user"), (2, "user")]);

        let dir_b = claude.join("projects").join(crate::encode::encode_path(&root.join("b")));
        let mut projects = Vec::new();
        scan(&claude, None, Some(&dir_b), &q("needle", true), true, None, |h| {
            projects.push(match h {
                Hit::Memory { project, .. } | Hit::Turn { project, .. } => project.dir,
            });
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(projects.len(), 3);
        assert!(projects.iter().all(|d| *d == dir_b));

        let mut n = 0;
        scan(&claude, None, None, &q("needle", false), true, None, |_| {
            n += 1;
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(n, 1);

        let cancel = AtomicBool::new(true);
        let mut n = 0;
        scan(&claude, None, None, &q("needle", true), true, Some(&cancel), |_| {
            n += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn hit_is_send() {
        fn send<T: Send>() {}
        send::<Hit>();
    }
}
