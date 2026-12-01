//! CSV files and Quizlet's text export.
//!
//! Quizlet has no public API, so its sets come in through "Export", which copies text with a
//! chosen separator between term and definition (tab, comma or custom) and between rows
//! (new line, semicolon or custom). CSV files use the same parser with quoting turned on.
//! Images in Quizlet sets don't come along this way; they can be added after import.

use serde::{Deserialize, Serialize};

use crate::Draft;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Separator {
    Tab,
    Comma,
    Semicolon,
    NewLine,
    Custom(String),
}

impl Separator {
    fn as_str(&self) -> &str {
        match self {
            Separator::Tab => "\t",
            Separator::Comma => ",",
            Separator::Semicolon => ";",
            Separator::NewLine => "\n",
            Separator::Custom(s) => s,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelimitedOptions {
    pub field: Separator,
    pub row: Separator,
    /// Honour "double quotes" around fields that contain separators, as CSV does.
    pub quoted: bool,
    pub has_header: bool,
}

/// A guess at how text is separated, for pre-filling the import screen.
pub fn sniff(text: &str) -> DelimitedOptions {
    let first: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(20)
        .collect();
    let count = |c: char| first.iter().filter(|l| l.contains(c)).count();
    let field = if count('\t') * 2 >= first.len().max(1) {
        Separator::Tab
    } else if count(';') > count(',') {
        Separator::Semicolon
    } else {
        Separator::Comma
    };
    let quoted = field != Separator::Tab || text.contains("\"\t") || text.contains("\t\"");
    DelimitedOptions {
        quoted,
        has_header: looks_like_header(first.first().copied().unwrap_or("")),
        field,
        row: Separator::NewLine,
    }
}

fn looks_like_header(line: &str) -> bool {
    let l = line.to_lowercase();
    ["front", "back", "term", "definition", "question", "answer"]
        .iter()
        .filter(|w| l.contains(*w))
        .count()
        >= 2
}

/// Split text into rows of fields. Empty rows are dropped; the header row, if any, is
/// returned separately.
pub fn parse(text: &str, o: &DelimitedOptions) -> (Option<Vec<String>>, Vec<Vec<String>>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = match (&o.field, &o.row, o.quoted) {
        (Separator::Tab | Separator::Comma | Separator::Semicolon, Separator::NewLine, true) => {
            let delim = o.field.as_str().as_bytes()[0];
            let mut rdr = csv::ReaderBuilder::new()
                .delimiter(delim)
                .has_headers(false)
                .flexible(true)
                .from_reader(text.as_bytes());
            rdr.records()
                .filter_map(|r| r.ok())
                .map(|r| r.iter().map(clean).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        }
        _ => {
            let row = o.row.as_str();
            let field = o.field.as_str();
            let rows: Vec<&str> = if row == "\n" {
                text.lines().collect()
            } else {
                text.split(row).collect()
            };
            rows.into_iter()
                .map(|r| {
                    if field.is_empty() {
                        vec![clean(r)]
                    } else {
                        r.split(field).map(clean).collect()
                    }
                })
                .collect()
        }
    };
    rows.retain(|r| r.iter().any(|f| !f.is_empty()));
    let header = if o.has_header && !rows.is_empty() {
        Some(rows.remove(0))
    } else {
        None
    };
    (header, rows)
}

fn clean(s: &str) -> String {
    s.trim_matches(|c: char| c == '\r' || c.is_whitespace())
        .to_string()
}

/// Which columns become what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMap {
    pub front: usize,
    pub back: usize,
    /// Space-separated tags.
    pub tags: Option<usize>,
}

impl Default for ColumnMap {
    fn default() -> Self {
        ColumnMap {
            front: 0,
            back: 1,
            tags: None,
        }
    }
}

pub fn to_drafts(rows: &[Vec<String>], map: &ColumnMap, source: &str) -> Vec<Draft> {
    rows.iter()
        .filter_map(|r| {
            let get = |i: usize| r.get(i).map(String::as_str).unwrap_or("");
            let front = get(map.front);
            if front.is_empty() {
                return None;
            }
            // Quizlet and Anki exports write line breaks inside a field as <br>.
            let unbreak = |s: &str| s.replace("<br>", "\n").replace("<br/>", "\n");
            let mut d = Draft::text(unbreak(front), unbreak(get(map.back)));
            if let Some(t) = map.tags {
                d.tags = get(t).split_whitespace().map(str::to_string).collect();
            }
            d.source = Some(source.to_string());
            Some(d)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(field: Separator, row: Separator, quoted: bool) -> DelimitedOptions {
        DelimitedOptions {
            field,
            row,
            quoted,
            has_header: false,
        }
    }

    #[test]
    fn quizlet_default_export() {
        let text = "perro\tdog\ngato\tcat\n\n";
        let (_, rows) = parse(text, &opts(Separator::Tab, Separator::NewLine, false));
        assert_eq!(rows, vec![vec!["perro", "dog"], vec!["gato", "cat"]]);
    }

    #[test]
    fn quizlet_custom_separators() {
        let text = "ATP - energy carrier;;; DNA - genetic code, double helix;;;";
        let o = opts(
            Separator::Custom(" - ".into()),
            Separator::Custom(";;;".into()),
            false,
        );
        let (_, rows) = parse(text, &o);
        assert_eq!(
            rows,
            vec![
                vec!["ATP", "energy carrier"],
                vec!["DNA", "genetic code, double helix"]
            ]
        );
    }

    #[test]
    fn csv_with_quotes_header_and_tags() {
        let text = "\u{feff}Front,Back,Tags\r\n\"Na+, K+ pump\",\"3 Na out,\n2 K in\",physio cell\r\nheart,4 chambers,\r\n";
        let o = sniff(text);
        assert_eq!(o.field, Separator::Comma);
        assert!(o.has_header && o.quoted);
        let (header, rows) = parse(text, &o);
        assert_eq!(header.unwrap(), vec!["Front", "Back", "Tags"]);
        assert_eq!(
            rows[0],
            vec!["Na+, K+ pump", "3 Na out,\n2 K in", "physio cell"]
        );
        let drafts = to_drafts(
            &rows,
            &ColumnMap {
                tags: Some(2),
                ..Default::default()
            },
            "csv:cards.csv",
        );
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[0].tags, vec!["physio", "cell"]);
        assert_eq!(drafts[1].source.as_deref(), Some("csv:cards.csv"));
    }

    #[test]
    fn sniffs_tabs_and_semicolons() {
        assert_eq!(sniff("a\tb\nc\td").field, Separator::Tab);
        assert_eq!(sniff("a;b\nc;d").field, Separator::Semicolon);
    }

    #[test]
    fn rows_without_front_are_skipped() {
        let rows = vec![vec!["".to_string(), "x".to_string()], vec!["y".to_string()]];
        let d = to_drafts(&rows, &ColumnMap::default(), "t");
        assert_eq!(d.len(), 1);
        assert!(d[0].back.is_empty());
    }
}
