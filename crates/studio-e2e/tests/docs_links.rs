//! Every relative link in the repository's Markdown resolves: the file (or folder) it names
//! exists, and a `#anchor` into a Markdown page names one of its headings (GitHub's slug) or an
//! explicit `<a id="...">`. The manual is edited by many hands, so a renamed page or heading
//! fails here instead of leaving readers at a dead link.
//!
//! Links that leave the repository (`../../releases`, GitHub-relative pages) and links with a
//! scheme (`https:`, `mailto:`) are not checked.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The Markdown files of the repository, outside build output and dependencies.
fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules" | "dist")
            {
                continue;
            }
            markdown_files(&p, out);
        } else if name.ends_with(".md") {
            out.push(p);
        }
    }
}

/// The text with fenced code blocks and inline code removed (links there are examples).
fn prose(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            out.push('\n');
            continue;
        }
        if fenced {
            out.push('\n');
            continue;
        }
        let mut in_code = false;
        for c in line.chars() {
            if c == '`' {
                in_code = !in_code;
            } else if !in_code {
                out.push(c);
            }
        }
        out.push('\n');
    }
    out
}

/// The targets of `[text](target)` links.
fn links(prose: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = prose;
    while let Some(i) = rest.find("](") {
        rest = &rest[i + 2..];
        if let Some(end) = rest.find(|c: char| c == ')' || c.is_whitespace()) {
            if rest[end..].starts_with(')') {
                out.push(rest[..end].to_string());
            }
            rest = &rest[end..];
        }
    }
    out
}

/// GitHub's anchor for a heading: lower case, punctuation dropped, spaces to hyphens.
fn slug(heading: &str) -> String {
    let mut text = String::new();
    // Link text only: `[label](target)` reads as `label`.
    let mut chars = heading.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ']' && chars.peek() == Some(&'(') {
            for d in chars.by_ref() {
                if d == ')' {
                    break;
                }
            }
            continue;
        }
        text.push(c);
    }
    text.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// Every anchor a page offers: its headings' slugs (repeats numbered) and explicit ids.
fn anchors(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some(i) = rest.find("<a id=\"") {
            rest = &rest[i + 7..];
            if let Some(end) = rest.find('"') {
                out.insert(rest[..end].to_string());
                rest = &rest[end..];
            }
        }
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            let s = slug(&line[hashes..].replace('`', ""));
            let n = seen.entry(s.clone()).or_insert(0);
            out.insert(if *n == 0 {
                s.clone()
            } else {
                format!("{s}-{n}")
            });
            *n += 1;
        }
    }
    out
}

/// `base/rel` with `.` and `..` folded, or `None` when it climbs out of the repository.
fn resolve(root: &Path, base: &Path, rel: &str) -> Option<PathBuf> {
    let mut parts: Vec<Component> = base.strip_prefix(root).ok()?.components().collect();
    for c in Path::new(rel).components() {
        match c {
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::CurDir => {}
            other => parts.push(other),
        }
    }
    Some(parts.iter().fold(root.to_path_buf(), |p, c| p.join(c)))
}

#[test]
fn every_relative_markdown_link_resolves() {
    let root = root();
    let mut files = Vec::new();
    markdown_files(&root, &mut files);
    files.sort();
    assert!(
        files.len() > 50,
        "found only {} Markdown files",
        files.len()
    );

    let mut anchor_cache: HashMap<PathBuf, BTreeSet<String>> = HashMap::new();
    let mut broken = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let dir = file.parent().unwrap();
        for link in links(&prose(&text)) {
            let before_anchor = link.split('#').next().unwrap();
            if before_anchor.contains(':') {
                continue; // https:, mailto:, ...
            }
            let (path, anchor) = match link.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (link.as_str(), None),
            };
            let target = if path.is_empty() {
                file.clone()
            } else {
                match resolve(&root, dir, path) {
                    Some(t) => t,
                    None => continue, // leaves the repository: a GitHub page
                }
            };
            let rel = file.strip_prefix(&root).unwrap().display();
            if !target.exists() {
                broken.push(format!("{rel}: {link} (no such file)"));
                continue;
            }
            if let Some(anchor) = anchor {
                if target.extension().is_some_and(|e| e == "md") && !anchor.is_empty() {
                    let set = anchor_cache.entry(target.clone()).or_insert_with(|| {
                        anchors(&std::fs::read_to_string(&target).unwrap_or_default())
                    });
                    if !set.contains(anchor) {
                        broken.push(format!("{rel}: {link} (no such heading or anchor)"));
                    }
                }
            }
        }
    }
    assert!(
        broken.is_empty(),
        "{} broken links in the docs:\n  {}",
        broken.len(),
        broken.join("\n  ")
    );
}

#[test]
fn slugs_follow_github() {
    assert_eq!(slug(" Choose the audio device"), "choose-the-audio-device");
    assert_eq!(
        slug(" `make dev` or a release build"),
        "make-dev-or-a-release-build"
    );
    assert_eq!(
        slug(" Connect Claude Code (MCP)"),
        "connect-claude-code-mcp"
    );
    assert_eq!(slug(" Plugins (CLAP and VST3)"), "plugins-clap-and-vst3");
    let a = anchors("# A\n## Same\n## Same\n<a id=\"doctor-ui\"></a>\n```\n# not a heading\n```\n");
    assert!(a.contains("same") && a.contains("same-1") && a.contains("doctor-ui"));
    assert!(!a.contains("not-a-heading"));
}
