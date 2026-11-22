//! A small, forgiving HTML reader for the source adapters: tags, attributes, text. It builds a
//! flat tree (no recursion, bounded size), skips scripts, styles and comments, and never fails:
//! a page it cannot make sense of gives a tree that matches nothing.

const MAX_NODES: usize = 200_000;

/// Elements that have no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

#[derive(Debug, Clone, Default)]
pub struct Node {
    /// Lower-case tag name; empty for a text node.
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    /// A text node's (entity-decoded) text.
    pub text: String,
    pub parent: usize,
    pub children: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Doc {
    nodes: Vec<Node>,
}

impl Doc {
    pub fn parse(src: &str) -> Doc {
        let mut nodes = vec![Node::default()];
        let mut open: Vec<usize> = vec![0];
        let b = src.as_bytes();
        let mut i = 0;
        let mut text_start = 0;
        let flush = |nodes: &mut Vec<Node>, open: &[usize], from: usize, to: usize| {
            if to > from && nodes.len() < MAX_NODES {
                let t = decode(&src[from..to]);
                if !t.trim().is_empty() {
                    let parent = *open.last().unwrap();
                    let id = nodes.len();
                    nodes.push(Node {
                        text: t,
                        parent,
                        ..Node::default()
                    });
                    nodes[parent].children.push(id);
                }
            }
        };
        while i < b.len() {
            if b[i] != b'<' {
                i += 1;
                continue;
            }
            let rest = &src[i..];
            if rest.starts_with("<!--") {
                flush(&mut nodes, &open, text_start, i);
                i += rest.find("-->").map_or(rest.len(), |e| e + 3);
                text_start = i;
                continue;
            }
            // A tag starts with a letter or `/` + letter; a lone `<` is text.
            let next = b.get(i + 1).copied().unwrap_or(0);
            let closing = next == b'/';
            let name_at = if closing { i + 2 } else { i + 1 };
            if !b.get(name_at).is_some_and(|c| c.is_ascii_alphabetic()) {
                if next == b'!' || next == b'?' {
                    flush(&mut nodes, &open, text_start, i);
                    i += rest.find('>').map_or(rest.len(), |e| e + 1);
                    text_start = i;
                } else {
                    i += 1;
                }
                continue;
            }
            flush(&mut nodes, &open, text_start, i);
            let (tag, attrs, end, self_closed) = read_tag(src, name_at);
            i = end;
            text_start = i;
            if closing {
                if let Some(pos) = open.iter().rposition(|&n| nodes[n].tag == tag) {
                    if pos > 0 {
                        open.truncate(pos);
                    }
                }
                continue;
            }
            if nodes.len() >= MAX_NODES {
                continue;
            }
            // Raw-text elements: skip to the matching end tag.
            if tag == "script" || tag == "style" {
                let lower = src[i..].to_ascii_lowercase();
                let end_tag = format!("</{tag}");
                i += lower.find(&end_tag).unwrap_or(lower.len());
                text_start = i;
                continue;
            }
            // A new cell, row or item closes the one before it.
            let closes: &[&str] = match tag.as_str() {
                "td" | "th" => &["td", "th"],
                "tr" => &["td", "th", "tr"],
                "li" => &["li"],
                "p" => &["p"],
                "option" => &["option"],
                _ => &[],
            };
            if !closes.is_empty() {
                // Only up to the nearest enclosing table, list or section.
                while let Some(&top) = open.last() {
                    let t = nodes[top].tag.as_str();
                    if closes.contains(&t) {
                        open.pop();
                    } else {
                        break;
                    }
                }
            }
            let parent = *open.last().unwrap();
            let id = nodes.len();
            nodes.push(Node {
                tag: tag.clone(),
                attrs,
                parent,
                ..Node::default()
            });
            nodes[parent].children.push(id);
            if !self_closed && !VOID.contains(&tag.as_str()) && open.len() < 512 {
                open.push(id);
            }
        }
        flush(&mut nodes, &open, text_start, b.len());
        Doc { nodes }
    }

    pub fn root(&self) -> usize {
        0
    }

    pub fn node(&self, n: usize) -> &Node {
        &self.nodes[n]
    }

    /// The elements named `tag` below `from`, in document order.
    pub fn find_all(&self, from: usize, tag: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.nodes[from].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if self.nodes[n].tag == tag {
                out.push(n);
            }
            stack.extend(self.nodes[n].children.iter().rev());
        }
        out
    }

    /// The first element named `tag` below `from`.
    pub fn find(&self, from: usize, tag: &str) -> Option<usize> {
        self.find_all(from, tag).into_iter().next()
    }

    pub fn attr(&self, n: usize, name: &str) -> Option<&str> {
        self.nodes[n]
            .attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has_class(&self, n: usize, class: &str) -> bool {
        self.attr(n, "class")
            .is_some_and(|c| c.split_whitespace().any(|w| w == class))
    }

    /// The text below `n`, whitespace collapsed.
    pub fn text(&self, n: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            let node = &self.nodes[x];
            if node.tag.is_empty() {
                out.push_str(&node.text);
                out.push(' ');
            }
            stack.extend(node.children.iter().rev());
        }
        squash(&out)
    }

    /// Like [`Doc::text`], with each link's address after its words: `words (https://...)`.
    /// A licence statement often is the link.
    pub fn text_with_links(&self, n: usize) -> String {
        let mut out = String::new();
        // Pending: (node, is the end marker of a link whose href is to be written)
        let mut stack: Vec<(usize, bool)> = vec![(n, false)];
        while let Some((x, end)) = stack.pop() {
            let node = &self.nodes[x];
            if end {
                if let Some(h) = self.attr(x, "href") {
                    out.push_str(" (");
                    out.push_str(h);
                    out.push_str(") ");
                }
                continue;
            }
            if node.tag.is_empty() {
                out.push_str(&node.text);
                out.push(' ');
            }
            if node.tag == "a" {
                stack.push((x, true));
            }
            for c in node.children.iter().rev() {
                stack.push((*c, false));
            }
        }
        squash(&out)
    }

    /// The nodes after `n` in document order, until the end of the page.
    pub fn following(&self, n: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = n;
        loop {
            let parent = self.nodes[cur].parent;
            let sibs = &self.nodes[parent].children;
            if let Some(p) = sibs.iter().position(|&c| c == cur) {
                for &s in &sibs[p + 1..] {
                    out.push(s);
                    out.extend(self.descendants(s));
                }
            }
            if parent == 0 {
                break;
            }
            cur = parent;
        }
        out
    }

    fn descendants(&self, n: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.nodes[n].children.iter().rev().copied().collect();
        while let Some(x) = stack.pop() {
            out.push(x);
            stack.extend(self.nodes[x].children.iter().rev());
        }
        out
    }
}

/// Reads a tag from the name at `at`: (lower-case name, attributes, index after `>`, `/>` seen).
fn read_tag(src: &str, at: usize) -> (String, Vec<(String, String)>, usize, bool) {
    let b = src.as_bytes();
    let mut i = at;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    let name = src[at..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut self_closed = false;
    while i < b.len() {
        match b[i] {
            b'>' => {
                i += 1;
                break;
            }
            b'/' => {
                self_closed = b.get(i + 1) == Some(&b'>');
                i += 1;
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                let s = i;
                while i < b.len()
                    && !b[i].is_ascii_whitespace()
                    && !matches!(b[i], b'=' | b'>' | b'/')
                {
                    i += 1;
                }
                let key = src[s..i].to_ascii_lowercase();
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                let mut val = String::new();
                if b.get(i) == Some(&b'=') {
                    i += 1;
                    while i < b.len() && b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if let Some(&q) = b.get(i).filter(|c| matches!(c, b'"' | b'\'')) {
                        i += 1;
                        let s = i;
                        while i < b.len() && b[i] != q {
                            i += 1;
                        }
                        val = decode(&src[s..i]);
                        i += 1;
                    } else {
                        let s = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        val = decode(&src[s..i]);
                    }
                }
                if !key.is_empty() {
                    attrs.push((key, val));
                }
            }
        }
    }
    (name, attrs, i.min(b.len()), self_closed)
}

/// The common entities, and numeric ones.
pub fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => ent
                .strip_prefix('#')
                .and_then(|n| {
                    n.strip_prefix(['x', 'X'])
                        .map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
                })
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Collapses runs of whitespace to one space and trims.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_text_and_links() {
        let d = Doc::parse(
            "<html><body><!-- <div>no</div> --><h3 id=a>Title &amp; more</h3>\
             <p>Under <a href=\"http://x.org/l\">the licence</a>.<p>Second<br>line\
             <script>var a='<p>x</p>';</script></body></html>",
        );
        let h3 = d.find(0, "h3").unwrap();
        assert_eq!(d.text(h3), "Title & more");
        assert_eq!(d.attr(h3, "id"), Some("a"));
        let ps = d.find_all(0, "p");
        assert_eq!(ps.len(), 2, "an open <p> ends at the next one");
        assert_eq!(
            d.text_with_links(ps[0]),
            "Under the licence (http://x.org/l) ."
        );
        assert_eq!(d.text(ps[1]), "Second line");
        assert_eq!(d.find_all(0, "div").len(), 0, "comments are skipped");
    }

    #[test]
    fn table_rows_survive_missing_end_tags() {
        let d = Doc::parse("<table><tr><td>a<td>b<tr><td>c<td>d</table>");
        let rows = d.find_all(0, "tr");
        assert_eq!(rows.len(), 2);
        let cells: Vec<_> = d
            .find_all(rows[1], "td")
            .iter()
            .map(|&c| d.text(c))
            .collect();
        assert_eq!(cells, ["c", "d"]);
    }

    #[test]
    fn garbage_does_not_panic() {
        for s in [
            "",
            "<",
            "<<<>>>",
            "<a href=\"x",
            "</p></p>",
            "&#xZZ; &amp",
            "<a <b>",
        ] {
            let _ = Doc::parse(s).text(0);
        }
        let deep = "<div>".repeat(5000);
        assert!(Doc::parse(&deep).find_all(0, "div").len() <= 5000);
    }
}
