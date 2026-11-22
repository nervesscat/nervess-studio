//! robots.txt: which paths the scraper may fetch, and the delay a site asks for.
//!
//! The rules of the group that names this client, else of `*`; the longest matching rule wins and
//! `Allow` beats `Disallow` at equal length (RFC 9309). `*` and a trailing `$` work in patterns.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Robots {
    /// `(allow, pattern)`.
    rules: Vec<(bool, String)>,
    /// `Crawl-delay`, seconds.
    pub crawl_delay: Option<f64>,
    /// Everything is off limits (the file could not be read).
    deny_all: bool,
}

impl Robots {
    /// No restrictions: a site without a robots.txt.
    pub fn allow_all() -> Robots {
        Robots::default()
    }

    /// Nothing may be fetched: robots.txt could not be read (a server error), so the site's
    /// wishes are not known.
    pub fn deny_all() -> Robots {
        Robots {
            deny_all: true,
            ..Robots::default()
        }
    }

    /// Parses a robots.txt for the client whose product token is `agent` (lower-case).
    pub fn parse(text: &str, agent: &str) -> Robots {
        struct Group {
            agents: Vec<String>,
            rules: Vec<(bool, String)>,
            delay: Option<f64>,
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut last_was_agent = false;
        // A byte order mark in front of the first line (editors on Windows write one).
        let text = text.trim_start_matches('\u{feff}');
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if !last_was_agent || groups.is_empty() {
                        groups.push(Group {
                            agents: Vec::new(),
                            rules: Vec::new(),
                            delay: None,
                        });
                    }
                    groups
                        .last_mut()
                        .unwrap()
                        .agents
                        .push(v.to_ascii_lowercase());
                    last_was_agent = true;
                    continue;
                }
                "allow" | "disallow" => {
                    if let Some(g) = groups.last_mut() {
                        // An empty Disallow allows everything: it adds no rule.
                        if !v.is_empty() {
                            g.rules.push((k == "allow", v.to_string()));
                        }
                    }
                }
                "crawl-delay" => {
                    if let (Some(g), Ok(d)) = (groups.last_mut(), v.parse::<f64>()) {
                        if d.is_finite() && d >= 0.0 {
                            g.delay = Some(d);
                        }
                    }
                }
                _ => {}
            }
            last_was_agent = false;
        }
        let pick = |named: bool| {
            groups.iter().find(|g| {
                g.agents.iter().any(|a| {
                    if named {
                        !a.is_empty() && a != "*" && agent.contains(a.as_str())
                    } else {
                        a == "*"
                    }
                })
            })
        };
        match pick(true).or_else(|| pick(false)) {
            Some(g) => Robots {
                rules: g.rules.clone(),
                crawl_delay: g.delay,
                deny_all: false,
            },
            None => Robots::allow_all(),
        }
    }

    /// Whether the client may fetch this path (with its query).
    pub fn allowed(&self, path_and_query: &str) -> bool {
        if self.deny_all {
            return false;
        }
        let mut best: Option<(usize, bool)> = None;
        for (allow, pat) in &self.rules {
            if matches(pat, path_and_query) {
                let len = pat.len();
                let better = match best {
                    None => true,
                    Some((l, a)) => len > l || (len == l && *allow && !a),
                };
                if better {
                    best = Some((len, *allow));
                }
            }
        }
        best.is_none_or(|(_, a)| a)
    }
}

/// Whether `pattern` (a prefix, with `*` and an optional closing `$`) matches the start of `s`.
fn matches(pattern: &str, s: &str) -> bool {
    let (pat, anchored) = pattern
        .strip_suffix('$')
        .map_or((pattern, false), |p| (p, true));
    let parts: Vec<&str> = pat.split('*').collect();
    if !s.starts_with(parts[0]) {
        return false;
    }
    let mut pos = parts[0].len();
    let last = parts.len() - 1;
    for (i, part) in parts.iter().enumerate().skip(1) {
        if i == last && anchored {
            return s.len() >= pos + part.len() && s.ends_with(part);
        }
        match s[pos..].find(part) {
            Some(p) => pos += p + part.len(),
            None => return false,
        }
    }
    !anchored || pos == s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENT: &str = "nervess-studio-soundbanks";

    #[test]
    fn the_group_for_this_client_wins_over_star() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /\n\nUser-agent: nervess-studio-soundbanks\nDisallow: /private\n",
            AGENT,
        );
        assert!(r.allowed("/bank.html"));
        assert!(!r.allowed("/private/x"));
        let star = Robots::parse("User-agent: *\nDisallow: /search\nCrawl-delay: 5\n", AGENT);
        assert!(star.allowed("/pianos/"));
        assert!(!star.allowed("/search?q=1"));
        assert_eq!(star.crawl_delay, Some(5.0));
    }

    #[test]
    fn longest_rule_wins_and_allow_beats_disallow_at_a_tie() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /a\nAllow: /a/open\nDisallow: /*.zip$\nAllow: /t\nDisallow: /t\n",
            AGENT,
        );
        assert!(!r.allowed("/a/closed"));
        assert!(r.allowed("/a/open/x"));
        assert!(!r.allowed("/files/bank.zip"));
        assert!(r.allowed("/files/bank.zip.txt"));
        assert!(r.allowed("/t"));
    }

    #[test]
    fn an_empty_disallow_and_a_missing_file_allow_everything() {
        assert!(Robots::parse("User-agent: *\nDisallow:\n", AGENT).allowed("/x"));
        assert!(Robots::parse("", AGENT).allowed("/x"));
        assert!(Robots::allow_all().allowed("/x"));
        assert!(!Robots::deny_all().allowed("/x"));
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_the_rules() {
        let r = Robots::parse("\u{feff}User-agent: *\nDisallow: /\n", AGENT);
        assert!(!r.allowed("/x"));
    }

    #[test]
    fn several_agents_share_a_group() {
        let r = Robots::parse(
            "User-agent: foo\nUser-agent: nervess-studio-soundbanks\nDisallow: /x\n",
            AGENT,
        );
        assert!(!r.allowed("/x"));
    }
}
