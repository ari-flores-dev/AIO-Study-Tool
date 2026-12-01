//! Anki fields are HTML with `<img src>` tags and `[sound:...]` markers. Cards here are
//! lists of blocks, so a field becomes text blocks with images and audio between them.
//! Formatting (bold, colours) is dropped; line breaks are kept.

use study_core::{Block, Side};

/// A piece of a field before media is resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Image(String),
    Sound(String),
}

pub fn pieces(html: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut rest = html;
    let flush = |text: &mut String, out: &mut Vec<Piece>| {
        let t = tidy(&decode_entities(text));
        if !t.is_empty() {
            out.push(Piece::Text(t));
        }
        text.clear();
    };
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[sound:")
            && let Some(end) = after.find(']')
        {
            flush(&mut text, &mut out);
            out.push(Piece::Sound(decode_entities(&after[..end])));
            rest = &after[end + 1..];
            continue;
        }
        if rest.starts_with('<') {
            let Some(end) = rest.find('>') else {
                text.push_str(rest);
                break;
            };
            let tag = &rest[1..end];
            let name = tag
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            rest = &rest[end + 1..];
            match name.as_str() {
                "img" => {
                    if let Some(src) = attr(tag, "src") {
                        flush(&mut text, &mut out);
                        out.push(Piece::Image(decode_entities(&src)));
                    }
                }
                "br" | "div" | "p" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "hr" => {
                    text.push('\n')
                }
                "td" | "th" if tag.starts_with('/') => text.push(' '),
                "style" | "script" if !tag.starts_with('/') => {
                    let close = format!("</{name}");
                    let lower = rest.to_ascii_lowercase();
                    rest = match lower.find(&close) {
                        Some(i) => &rest[i..],
                        None => "",
                    };
                }
                _ => {}
            }
            continue;
        }
        let next = rest
            .find(['<', '['])
            .map(|i| if i == 0 { 1 } else { i })
            .unwrap_or(rest.len());
        let next = (1..=next)
            .rev()
            .find(|&i| rest.is_char_boundary(i))
            .unwrap_or(next);
        text.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    flush(&mut text, &mut out);
    out
}

/// Plain text of a field (for templates' text and search).
pub fn to_text(html: &str) -> String {
    pieces(html)
        .into_iter()
        .filter_map(|p| match p {
            Piece::Text(t) => Some(t),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Turn a field into blocks, resolving media names with `media` (which returns `None` for
/// files that are missing or of an unsupported type; those become a short text note).
pub fn to_side(html: &str, mut media: impl FnMut(&str, bool) -> Option<String>) -> Side {
    pieces(html)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => Block::text(t),
            Piece::Image(name) => match media(&name, true) {
                Some(sha) => Block::Image {
                    media: sha,
                    alt: None,
                    crop: None,
                },
                None => Block::text(format!("[image not imported: {name}]")),
            },
            Piece::Sound(name) => match media(&name, false) {
                Some(sha) => Block::Audio {
                    media: sha,
                    label: None,
                },
                None => Block::text(format!("[sound not imported: {name}]")),
            },
        })
        .collect()
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = lower[at + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let start = tag.len() - after.len() + 1;
            let v = tag[start..].trim_start();
            return Some(match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or("").to_string(),
                _ => v
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()
                    .unwrap_or("")
                    .to_string(),
            });
        }
        from = at + name.len();
    }
    None
}

fn tidy(s: &str) -> String {
    let lines: Vec<String> = s
        .split('\n')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let mut out = String::new();
    let mut blank = 0;
    for l in lines {
        if l.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 1 { "\n\n" } else { "\n" });
        }
        blank = 1;
        out.push_str(&l);
    }
    out
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[..rest.len().min(12)].find(';');
        let decoded = end.and_then(|e| {
            let ent = &rest[1..e];
            let c = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
                _ => None,
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_media_and_text() {
        let p = pieces(
            "<div>Heart&nbsp;<b>anatomy</b></div><img src=\"heart 1.jpg\"><br>[sound:lub.mp3]x &lt; y",
        );
        assert_eq!(
            p,
            vec![
                Piece::Text("Heart anatomy".into()),
                Piece::Image("heart 1.jpg".into()),
                Piece::Sound("lub.mp3".into()),
                Piece::Text("x < y".into()),
            ]
        );
    }

    #[test]
    fn keeps_line_breaks_and_drops_styles() {
        assert_eq!(
            to_text("<style>.x{color:red}</style>line 1<br/>line 2<div>line 3</div>"),
            "line 1\nline 2\nline 3"
        );
        assert_eq!(to_text("&#x4F60;&#22909; caf&eacute;"), "你好 caf&eacute;");
    }

    #[test]
    fn single_quoted_and_unquoted_src() {
        assert_eq!(
            pieces("<IMG class=a SRC='a.png'><img src=b.png>"),
            vec![Piece::Image("a.png".into()), Piece::Image("b.png".into())]
        );
    }

    #[test]
    fn cloze_and_brackets_survive() {
        assert_eq!(
            to_text("{{c1::ATP}} [not a sound] <i>synthase</i>"),
            "{{c1::ATP}} [not a sound] synthase"
        );
    }

    #[test]
    fn missing_media_becomes_a_note() {
        let side = to_side("<img src=gone.png>", |_, _| None);
        assert_eq!(side, vec![Block::text("[image not imported: gone.png]")]);
    }
}
