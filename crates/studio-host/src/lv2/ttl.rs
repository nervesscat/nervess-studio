//! A small Turtle reader: enough of the language to read LV2 bundles (`manifest.ttl` and the
//! plugin descriptions it points to) into a list of triples.
//!
//! Supported: `@prefix` / `PREFIX`, `@base` / `BASE`, IRIs (relative ones resolved against the
//! file), prefixed names, `a`, `;` and `,` lists, blank nodes (`[ ... ]` and `_:label`),
//! collections `( ... )`, string literals (short and long, both quotes, escapes) with language
//! tags or datatypes, numbers, booleans and comments. Unknown prefixes are an error, as in
//! Turtle; everything else that does not parse stops the file with an error naming the line.

use std::collections::HashMap;

pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Node {
    Iri(String),
    Blank(u32),
    Literal {
        value: String,
        /// Datatype IRI; numbers get `xsd:integer`, `xsd:decimal` or `xsd:double`.
        datatype: Option<String>,
        lang: Option<String>,
    },
}

impl Node {
    pub fn iri(&self) -> Option<&str> {
        match self {
            Node::Iri(s) => Some(s),
            _ => None,
        }
    }

    pub fn literal(&self) -> Option<&str> {
        match self {
            Node::Literal { value, .. } => Some(value),
            _ => None,
        }
    }

    /// A numeric (or numeric-looking string) literal as a number.
    pub fn number(&self) -> Option<f64> {
        match self {
            Node::Literal { value, .. } => value.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn lang(&self) -> Option<&str> {
        match self {
            Node::Literal { lang, .. } => lang.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Triple {
    pub subject: Node,
    pub predicate: String,
    pub object: Node,
}

/// Triples read from one or more files. Blank node ids are unique across all files read into
/// the same graph.
#[derive(Debug, Default, Clone)]
pub struct Graph {
    pub triples: Vec<Triple>,
    next_blank: u32,
    /// Triple indexes by subject and by object, so lookups stay fast in big bundles.
    by_subject: HashMap<Node, Vec<usize>>,
    by_object: HashMap<Node, Vec<usize>>,
}

impl Graph {
    /// Reads a Turtle document into the graph. `base` is the document's own IRI (relative IRIs
    /// resolve against it), e.g. `file:///usr/lib/lv2/amp.lv2/manifest.ttl`.
    pub fn parse(&mut self, text: &str, base: &str) -> Result<(), String> {
        let mut p = Parser {
            s: text.as_bytes(),
            at: 0,
            base: base.to_string(),
            prefixes: HashMap::new(),
            graph: self,
            labels: HashMap::new(),
        };
        p.document()
    }

    /// Objects of `subject predicate ?`.
    pub fn objects<'a: 'b, 'b>(
        &'a self,
        subject: &'b Node,
        predicate: &'b str,
    ) -> impl Iterator<Item = &'a Node> + 'b {
        self.by_subject
            .get(subject)
            .map_or(&[][..], |v| v.as_slice())
            .iter()
            .map(|i| &self.triples[*i])
            .filter(move |t| t.predicate == predicate)
            .map(|t| &t.object)
    }

    pub fn object<'a>(&'a self, subject: &Node, predicate: &str) -> Option<&'a Node> {
        self.objects(subject, predicate).next()
    }

    /// Subjects of `? predicate object`.
    pub fn subjects<'a: 'b, 'b>(
        &'a self,
        predicate: &'b str,
        object: &'b Node,
    ) -> impl Iterator<Item = &'a Node> + 'b {
        self.by_object
            .get(object)
            .map_or(&[][..], |v| v.as_slice())
            .iter()
            .map(|i| &self.triples[*i])
            .filter(move |t| t.predicate == predicate)
            .map(|t| &t.subject)
    }

    pub fn has(&self, subject: &Node, predicate: &str, object: &Node) -> bool {
        self.objects(subject, predicate).any(|o| o == object)
    }

    /// A text value: the untagged or English literal if there is one, else any.
    pub fn text(&self, subject: &Node, predicate: &str) -> Option<String> {
        let all: Vec<&Node> = self
            .objects(subject, predicate)
            .filter(|o| o.literal().is_some())
            .collect();
        all.iter()
            .find(|o| o.lang().is_none_or(|l| l == "en" || l.starts_with("en-")))
            .or(all.first())
            .and_then(|o| o.literal())
            .map(str::to_string)
    }

    fn blank(&mut self) -> Node {
        self.next_blank += 1;
        Node::Blank(self.next_blank)
    }

    fn add(&mut self, subject: Node, predicate: String, object: Node) {
        let i = self.triples.len();
        self.by_subject.entry(subject.clone()).or_default().push(i);
        self.by_object.entry(object.clone()).or_default().push(i);
        self.triples.push(Triple {
            subject,
            predicate,
            object,
        });
    }
}

/// Resolves `iri` against `base` (only the forms LV2 bundles use: absolute IRIs, fragments,
/// and paths relative to the base's folder or root).
pub fn resolve(base: &str, iri: &str) -> String {
    let has_scheme = iri.find(':').is_some_and(|i| {
        i > 0
            && iri[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if has_scheme {
        return iri.to_string();
    }
    if iri.is_empty() {
        return base.split('#').next().unwrap_or(base).to_string();
    }
    if iri.starts_with('#') {
        return format!("{}{iri}", base.split('#').next().unwrap_or(base));
    }
    if let Some(rest) = iri.strip_prefix('/') {
        // Scheme and authority of the base, then the absolute path.
        if let Some(i) = base.find("://") {
            let after = &base[i + 3..];
            let host_end = after.find('/').map_or(base.len(), |j| i + 3 + j);
            return format!("{}/{rest}", &base[..host_end]);
        }
        return iri.to_string();
    }
    let dir = match base.rfind('/') {
        Some(i) => &base[..=i],
        None => "",
    };
    let mut parts: Vec<&str> = dir.trim_end_matches('/').split('/').collect();
    let keep = if base.contains("://") { 3 } else { 0 };
    for seg in iri.split('/') {
        match seg {
            "." => {}
            ".." => {
                if parts.len() > keep + 1 {
                    parts.pop();
                }
            }
            s => parts.push(s),
        }
    }
    // A trailing "." or ".." means a folder.
    let mut out = parts.join("/");
    if iri.ends_with("/.") || iri.ends_with("/..") || iri == "." || iri == ".." {
        out.push('/');
    }
    out
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    base: String,
    prefixes: HashMap<String, String>,
    graph: &'a mut Graph,
    labels: HashMap<String, Node>,
}

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_name(c: u8) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == b'-' || c == b'.'
}

impl Parser<'_> {
    fn err<T>(&self, what: &str) -> Result<T, String> {
        let line = 1 + self.s[..self.at.min(self.s.len())]
            .iter()
            .filter(|c| **c == b'\n')
            .count();
        Err(format!("turtle line {line}: {what}"))
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() {
                self.at += 1;
            } else if c == b'#' {
                while self.peek().is_some_and(|c| c != b'\n') {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            self.err(&format!("expected '{}'", c as char))
        }
    }

    fn keyword(&mut self, k: &str) -> bool {
        self.ws();
        let end = self.at + k.len();
        if end <= self.s.len()
            && self.s[self.at..end].eq_ignore_ascii_case(k.as_bytes())
            && self.s.get(end).is_none_or(|c| !is_name(*c) && *c != b':')
        {
            self.at = end;
            true
        } else {
            false
        }
    }

    fn document(&mut self) -> Result<(), String> {
        loop {
            self.ws();
            if self.peek().is_none() {
                return Ok(());
            }
            if self.keyword("@prefix") {
                self.prefix_decl()?;
                self.expect(b'.')?;
            } else if self.keyword("@base") {
                self.base_decl()?;
                self.expect(b'.')?;
            } else if self.keyword("PREFIX") {
                self.prefix_decl()?;
            } else if self.keyword("BASE") {
                self.base_decl()?;
            } else {
                self.triples()?;
                self.expect(b'.')?;
            }
        }
    }

    fn prefix_decl(&mut self) -> Result<(), String> {
        self.ws();
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c != b':' && !c.is_ascii_whitespace())
        {
            self.at += 1;
        }
        let name = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        self.expect(b':')?;
        let iri = self.iri_ref()?;
        self.prefixes.insert(name, iri);
        Ok(())
    }

    fn base_decl(&mut self) -> Result<(), String> {
        let iri = self.iri_ref()?;
        self.base = iri;
        Ok(())
    }

    /// `<...>`, resolved.
    fn iri_ref(&mut self) -> Result<String, String> {
        self.expect(b'<')?;
        let start = self.at;
        while self.peek().is_some_and(|c| c != b'>') {
            self.at += 1;
        }
        if self.peek().is_none() {
            return self.err("unterminated IRI");
        }
        let raw = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        self.at += 1;
        Ok(resolve(&self.base, &unescape_iri(&raw)))
    }

    /// A prefixed name `pre:local` (either part may be empty).
    fn prefixed(&mut self) -> Result<String, String> {
        self.ws();
        let start = self.at;
        while self.peek().is_some_and(|c| is_name(c) && c != b'.') {
            self.at += 1;
        }
        let prefix = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        if self.peek() != Some(b':') {
            return self.err(&format!("expected a prefixed name at '{prefix}'"));
        }
        self.at += 1;
        let local_start = self.at;
        loop {
            match self.peek() {
                Some(c) if is_name(c) && c != b'.' => self.at += 1,
                Some(b':') | Some(b'%') => self.at += 1,
                Some(b'\\') => self.at += 2,
                // A dot inside a local name, not the statement's end.
                Some(b'.')
                    if self
                        .s
                        .get(self.at + 1)
                        .is_some_and(|c| is_name(*c) && *c != b'.') =>
                {
                    self.at += 1
                }
                _ => break,
            }
        }
        let local = String::from_utf8_lossy(&self.s[local_start..self.at]).replace('\\', "");
        match self.prefixes.get(&prefix) {
            Some(ns) => Ok(format!("{ns}{local}")),
            None => self.err(&format!("unknown prefix '{prefix}:'")),
        }
    }

    fn iri(&mut self) -> Result<String, String> {
        self.ws();
        if self.peek() == Some(b'<') {
            self.iri_ref()
        } else {
            self.prefixed()
        }
    }

    fn triples(&mut self) -> Result<(), String> {
        self.ws();
        let subject = match self.peek() {
            Some(b'[') => {
                let node = self.blank_list()?;
                self.ws();
                if self.peek() == Some(b'.') {
                    return Ok(());
                }
                node
            }
            Some(b'(') => self.collection()?,
            Some(b'_') if self.s.get(self.at + 1) == Some(&b':') => self.labelled()?,
            _ => Node::Iri(self.iri()?),
        };
        self.predicate_objects(&subject)
    }

    fn predicate_objects(&mut self, subject: &Node) -> Result<(), String> {
        loop {
            let predicate = if self.keyword("a") {
                RDF_TYPE.to_string()
            } else {
                self.iri()?
            };
            loop {
                let object = self.object()?;
                self.graph.add(subject.clone(), predicate.clone(), object);
                if !self.eat(b',') {
                    break;
                }
            }
            if !self.eat(b';') {
                return Ok(());
            }
            // `;` may repeat or end the list.
            while self.eat(b';') {}
            self.ws();
            if matches!(self.peek(), Some(b'.') | Some(b']') | None) {
                return Ok(());
            }
        }
    }

    fn blank_list(&mut self) -> Result<Node, String> {
        self.expect(b'[')?;
        let node = self.graph.blank();
        if !self.eat(b']') {
            self.predicate_objects(&node)?;
            self.expect(b']')?;
        }
        Ok(node)
    }

    fn labelled(&mut self) -> Result<Node, String> {
        self.at += 2;
        let start = self.at;
        while self.peek().is_some_and(|c| is_name(c) && c != b'.') {
            self.at += 1;
        }
        let label = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        if let Some(n) = self.labels.get(&label) {
            return Ok(n.clone());
        }
        let n = self.graph.blank();
        self.labels.insert(label, n.clone());
        Ok(n)
    }

    fn collection(&mut self) -> Result<Node, String> {
        self.expect(b'(')?;
        let nil = Node::Iri(format!("{RDF}nil"));
        let mut items = Vec::new();
        while !self.eat(b')') {
            if self.peek().is_none() {
                return self.err("unterminated collection");
            }
            items.push(self.object()?);
        }
        let mut list = nil;
        for item in items.into_iter().rev() {
            let cell = self.graph.blank();
            self.graph.add(cell.clone(), format!("{RDF}first"), item);
            self.graph.add(cell.clone(), format!("{RDF}rest"), list);
            list = cell;
        }
        Ok(list)
    }

    fn object(&mut self) -> Result<Node, String> {
        self.ws();
        match self.peek() {
            None => self.err("expected an object"),
            Some(b'[') => self.blank_list(),
            Some(b'(') => self.collection(),
            Some(b'"') | Some(b'\'') => self.string_literal(),
            Some(b'_') if self.s.get(self.at + 1) == Some(&b':') => self.labelled(),
            Some(c) if c.is_ascii_digit() || c == b'+' || c == b'-' || c == b'.' => self.number(),
            Some(b'<') => Ok(Node::Iri(self.iri_ref()?)),
            _ => {
                let value = if self.keyword("true") {
                    Some("true")
                } else if self.keyword("false") {
                    Some("false")
                } else {
                    None
                };
                if let Some(value) = value {
                    return Ok(Node::Literal {
                        value: value.into(),
                        datatype: Some(format!("{XSD}boolean")),
                        lang: None,
                    });
                }
                Ok(Node::Iri(self.prefixed()?))
            }
        }
    }

    fn number(&mut self) -> Result<Node, String> {
        let start = self.at;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.at += 1;
        }
        let mut kind = "integer";
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        if self.peek() == Some(b'.') && self.s.get(self.at + 1).is_some_and(|c| c.is_ascii_digit())
        {
            kind = "decimal";
            self.at += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            kind = "double";
            self.at += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.at += 1;
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.at += 1;
            }
        }
        let value = String::from_utf8_lossy(&self.s[start..self.at]).into_owned();
        if value.parse::<f64>().is_err() {
            return self.err(&format!("bad number '{value}'"));
        }
        Ok(Node::Literal {
            value,
            datatype: Some(format!("{XSD}{kind}")),
            lang: None,
        })
    }

    fn string_literal(&mut self) -> Result<Node, String> {
        let q = self.peek().unwrap();
        let long = self.s.get(self.at + 1) == Some(&q) && self.s.get(self.at + 2) == Some(&q);
        self.at += if long { 3 } else { 1 };
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return self.err("unterminated string");
            };
            if long {
                if c == q
                    && self.s.get(self.at + 1) == Some(&q)
                    && self.s.get(self.at + 2) == Some(&q)
                {
                    self.at += 3;
                    break;
                }
            } else if c == q {
                self.at += 1;
                break;
            } else if c == b'\n' {
                return self.err("newline in a short string");
            }
            if c == b'\\' {
                self.at += 1;
                let Some(e) = self.peek() else {
                    return self.err("unterminated escape");
                };
                self.at += 1;
                match e {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'u' | b'U' => {
                        let n = if e == b'u' { 4 } else { 8 };
                        let hex = self
                            .s
                            .get(self.at..self.at + n)
                            .map(|h| String::from_utf8_lossy(h).into_owned())
                            .unwrap_or_default();
                        self.at += n;
                        let ch = u32::from_str_radix(&hex, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .unwrap_or('\u{FFFD}');
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    other => out.push(other),
                }
                continue;
            }
            out.push(c);
            self.at += 1;
        }
        let value = String::from_utf8_lossy(&out).into_owned();
        let (mut datatype, mut lang) = (None, None);
        if self.peek() == Some(b'@') {
            self.at += 1;
            let start = self.at;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'-')
            {
                self.at += 1;
            }
            lang = Some(String::from_utf8_lossy(&self.s[start..self.at]).to_ascii_lowercase());
        } else if self.s.get(self.at..self.at + 2) == Some(b"^^") {
            self.at += 2;
            datatype = Some(self.iri()?);
        }
        Ok(Node::Literal {
            value,
            datatype,
            lang,
        })
    }
}

fn unescape_iri(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_string();
    }
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let n = match chars.next() {
                Some('u') => 4,
                Some('U') => 8,
                Some(other) => {
                    out.push(other);
                    continue;
                }
                None => break,
            };
            let hex: String = chars.by_ref().take(n).collect();
            if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                out.push(ch);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A `file://` IRI for a path (percent-encoding the few characters that need it).
pub fn file_iri(path: &std::path::Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '#' => out.push_str("%23"),
            '%' => out.push_str("%25"),
            c => out.push(c),
        }
    }
    out
}

/// The path of a `file://` IRI (undoing percent-encoding), or `None` for other schemes.
pub fn iri_path(iri: &str) -> Option<std::path::PathBuf> {
    let rest = iri.strip_prefix("file://")?;
    // `file://localhost/x` and `file:///x`.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut bytes = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16) {
                bytes.push(v);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&bytes).into_owned();
    // `/C:/x` on Windows.
    #[cfg(windows)]
    let s = s
        .strip_prefix('/')
        .filter(|r| r.get(1..2) == Some(":"))
        .map(str::to_string)
        .unwrap_or(s);
    Some(std::path::PathBuf::from(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMP: &str = r#"
@prefix doap: <http://usefulinc.com/ns/doap#> .
@prefix lv2:  <http://lv2plug.in/ns/lv2core#> .
@prefix rdf:  <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
PREFIX units: <http://lv2plug.in/ns/extensions/units#>

# The amp.
<http://lv2plug.in/plugins/eg-amp>
	a lv2:Plugin ,
		lv2:AmplifierPlugin ;
	lv2:binary <amp.so> ;
	doap:name "Simple Amplifier" ,
		"Einfacher Verstärker"@de ;
	doap:license <http://opensource.org/licenses/isc> ;
	lv2:optionalFeature lv2:hardRTCapable ;
	lv2:port [
		a lv2:InputPort ,
			lv2:ControlPort ;
		lv2:index 0 ;
		lv2:symbol "gain" ;
		lv2:name "Gain" ;
		lv2:default 0.0 ;
		lv2:minimum -90.0 ;
		lv2:maximum 24.0e0 ;
		units:unit units:db ;
		lv2:scalePoint [ rdfs:label "+5" ; rdf:value 5.0 ] , [
			rdfs:label "0" ;
			rdf:value 0.0
		] ;
	] , [
		a lv2:AudioPort , lv2:OutputPort ;
		lv2:index 1 ;
		lv2:symbol "out" ;
		lv2:name """Out
put""" ;
	] .

_:x rdfs:comment 'single \'quoted\' \u00e9' ; rdfs:seeAlso ( 1 2 ) ; lv2:enabled true .
"#;

    #[test]
    fn reads_an_lv2_plugin_description() {
        let mut g = Graph::default();
        g.parse(AMP, "file:///usr/lib/lv2/amp.lv2/amp.ttl").unwrap();
        let lv2 = "http://lv2plug.in/ns/lv2core#";
        let amp = Node::Iri("http://lv2plug.in/plugins/eg-amp".into());
        assert!(g.has(&amp, RDF_TYPE, &Node::Iri(format!("{lv2}Plugin"))));
        assert!(g.has(&amp, RDF_TYPE, &Node::Iri(format!("{lv2}AmplifierPlugin"))));
        assert_eq!(
            g.object(&amp, &format!("{lv2}binary")).unwrap().iri(),
            Some("file:///usr/lib/lv2/amp.lv2/amp.so")
        );
        assert_eq!(
            g.text(&amp, "http://usefulinc.com/ns/doap#name").as_deref(),
            Some("Simple Amplifier")
        );
        let ports: Vec<&Node> = g.objects(&amp, &format!("{lv2}port")).collect();
        assert_eq!(ports.len(), 2);
        let gain = ports[0];
        assert_eq!(
            g.text(gain, &format!("{lv2}symbol")).as_deref(),
            Some("gain")
        );
        assert_eq!(
            g.object(gain, &format!("{lv2}minimum")).unwrap().number(),
            Some(-90.0)
        );
        assert_eq!(
            g.object(gain, &format!("{lv2}maximum")).unwrap().number(),
            Some(24.0)
        );
        assert_eq!(g.objects(gain, &format!("{lv2}scalePoint")).count(), 2);
        assert_eq!(
            g.text(ports[1], &format!("{lv2}name")).as_deref(),
            Some("Out\nput")
        );

        let comment = g
            .triples
            .iter()
            .find(|t| t.predicate.ends_with("#comment"))
            .unwrap();
        assert_eq!(comment.object.literal(), Some("single 'quoted' é"));
        let list = g
            .triples
            .iter()
            .find(|t| t.predicate.ends_with("#seeAlso"))
            .unwrap();
        let first = g.object(&list.object, &format!("{RDF}first")).unwrap();
        assert_eq!(first.number(), Some(1.0));
        assert!(g.triples.iter().any(|t| t.object.literal() == Some("true")));
    }

    #[test]
    fn errors_name_the_line() {
        let mut g = Graph::default();
        let e = g
            .parse("\n\n<a> nope:b <c> .", "file:///x.ttl")
            .unwrap_err();
        assert!(e.contains("line 3") && e.contains("nope"), "{e}");
        assert!(g.parse("<a> <b> \"open", "file:///x.ttl").is_err());
    }

    #[test]
    fn resolves_relative_iris_and_file_paths() {
        let base = "file:///usr/lib/lv2/amp.lv2/manifest.ttl";
        assert_eq!(
            resolve(base, "amp.so"),
            "file:///usr/lib/lv2/amp.lv2/amp.so"
        );
        assert_eq!(
            resolve(base, "../x.lv2/y.ttl"),
            "file:///usr/lib/lv2/x.lv2/y.ttl"
        );
        assert_eq!(
            resolve(base, "#p"),
            "file:///usr/lib/lv2/amp.lv2/manifest.ttl#p"
        );
        assert_eq!(resolve(base, "urn:x"), "urn:x");
        assert_eq!(resolve(base, "/etc/z"), "file:///etc/z");
        let p = std::path::Path::new("/a b/c#d.lv2");
        assert_eq!(file_iri(p), "file:///a%20b/c%23d.lv2");
        #[cfg(unix)]
        assert_eq!(iri_path(&file_iri(p)).unwrap(), p);
        assert_eq!(iri_path("http://x"), None);
    }
}
