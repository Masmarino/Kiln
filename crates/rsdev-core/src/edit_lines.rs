//! Les gestes sur des lignes entières : commenter, dupliquer, déplacer, supprimer.
//!
//! Tout est en octets. Une sélection qui finit au début d'une ligne ne prend pas cette ligne.

use std::{ops::Range, path::Path};

/// Ce qu'il faut remplacer, par quoi, et la sélection à poser ensuite.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// Les lignes entières touchées par la sélection, sans le saut de ligne final.
fn block(text: &str, selection: &Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let mut last = selection.end;
    if last > selection.start && text[..last].ends_with('\n') {
        last -= 1;
    }
    let end = text[last..].find('\n').map_or(text.len(), |i| last + i);
    start..end
}

/// Ce qui ouvre et ferme un commentaire de ligne pour ce fichier.
pub fn comment_marks(path: &Path) -> Option<(&'static str, &'static str)> {
    if matches!(
        crate::language::language_for(path),
        "dockerfile" | "make" | "cmake" | "ruby" | "elixir" | "graphql"
    ) {
        return Some(("#", ""));
    }
    let name = path.file_name()?.to_str()?;
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or(name);
    Some(match extension {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "java" | "kt" | "go" | "c" | "h"
        | "cpp" | "hpp" | "cc" | "swift" | "scss" | "less" | "proto" | "php" | "cs" | "zig"
        | "scala" => ("//", ""),
        "py" | "sh" | "zsh" | "bash" | "toml" | "yaml" | "yml" | "rb" | "Makefile"
        | "Dockerfile" | "env" | "properties" | ".gitignore" | ".env" => ("#", ""),
        "sql" | "lua" => ("--", ""),
        "html" | "htm" | "xml" | "svg" | "md" | "vue" => ("<!--", "-->"),
        "css" => ("/*", "*/"),
        _ => return None,
    })
}

/// Commente les lignes, ou les décommente si toutes le sont déjà.
pub fn toggle_comment(text: &str, selection: Range<usize>, (open, close): (&str, &str)) -> Change {
    let range = block(text, &selection);
    let lines: Vec<&str> = text[range.clone()].split('\n').collect();
    let written = || lines.iter().filter(|l| !l.trim().is_empty());
    let indent = written()
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let commented = written().count() > 0
        && written().all(|l| l.trim_start().starts_with(open) && l.trim_end().ends_with(close));
    let changed: Vec<String> = lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                return (*line).to_owned();
            }
            if commented {
                let at = line.len() - line.trim_start().len();
                let inner = &line[at + open.len()..];
                let inner = inner.strip_prefix(' ').unwrap_or(inner);
                let inner = match close {
                    "" => inner,
                    close => {
                        let inner = inner.trim_end();
                        let inner = inner.strip_suffix(close).unwrap_or(inner);
                        inner.strip_suffix(' ').unwrap_or(inner)
                    }
                };
                format!("{}{inner}", &line[..at])
            } else {
                let end = match close {
                    "" => String::new(),
                    close => format!(" {close}"),
                };
                format!("{}{open} {}{end}", &line[..indent], &line[indent..])
            }
        })
        .collect();
    let new = changed.join("\n");
    let selection = if selection.is_empty() {
        // Sans sélection, le curseur passe à la ligne suivante : on commente en série.
        let next = range.start + new.len() + usize::from(range.end < text.len());
        next..next
    } else {
        range.start..range.start + new.len()
    };
    Change {
        range,
        text: new,
        selection,
    }
}

pub fn duplicate(text: &str, selection: Range<usize>) -> Change {
    let range = block(text, &selection);
    let lines = &text[range.clone()];
    let by = lines.len() + 1;
    Change {
        range: range.end..range.end,
        text: format!("\n{lines}"),
        selection: selection.start + by..selection.end + by,
    }
}

pub fn delete(text: &str, selection: Range<usize>) -> Change {
    let mut range = block(text, &selection);
    if range.end < text.len() {
        range.end += 1;
    } else if range.start > 0 {
        range.start -= 1;
    }
    let at = range.start;
    Change {
        range,
        text: String::new(),
        selection: at..at,
    }
}

/// Échange les lignes avec leur voisine du dessus ou du dessous ; `None` au bord du fichier.
pub fn move_lines(text: &str, selection: Range<usize>, down: bool) -> Option<Change> {
    let range = block(text, &selection);
    let moved = &text[range.clone()];
    let (whole, new, start) = if down {
        // Le dernier saut de ligne du fichier ne fait pas une ligne à échanger.
        if range.end + 1 >= text.len() {
            return None;
        }
        let after = block(text, &(range.end + 1..range.end + 1));
        let other = &text[after.clone()];
        (
            range.start..after.end,
            format!("{other}\n{moved}"),
            range.start + other.len() + 1,
        )
    } else {
        if range.start == 0 {
            return None;
        }
        let before = block(text, &(range.start - 1..range.start - 1));
        let other = &text[before.clone()];
        (
            before.start..range.end,
            format!("{moved}\n{other}"),
            before.start,
        )
    };
    let shift = |at: usize| (at + start).saturating_sub(range.start);
    Some(Change {
        range: whole,
        text: new,
        selection: shift(selection.start)..shift(selection.end),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, change: &Change) -> String {
        let mut out = text.to_owned();
        out.replace_range(change.range.clone(), &change.text);
        out
    }

    #[test]
    fn comments_go_and_come_back() {
        let text = "fn a() {\n    x();\n\n        y();\n}\n";
        let range = 9..text.len() - 2;
        let on = toggle_comment(text, range, ("//", ""));
        let commented = apply(text, &on);
        assert_eq!(commented, "fn a() {\n    // x();\n\n    //     y();\n}\n");
        let off = toggle_comment(&commented, on.selection, ("//", ""));
        assert_eq!(apply(&commented, &off), text);

        let html = toggle_comment("  <p/>", 0..0, ("<!--", "-->"));
        assert_eq!(html.text, "  <!-- <p/> -->");
        assert_eq!(
            toggle_comment(&html.text, 0..0, ("<!--", "-->")).text,
            "  <p/>"
        );
    }

    #[test]
    fn lines_are_duplicated_moved_and_deleted() {
        let text = "un\ndeux\ntrois\n";
        let change = duplicate(text, 4..4);
        assert_eq!(apply(text, &change), "un\ndeux\ndeux\ntrois\n");
        assert_eq!(change.selection, 9..9);

        let down = move_lines(text, 4..4, true).unwrap();
        assert_eq!(apply(text, &down), "un\ntrois\ndeux\n");
        assert_eq!(down.selection, 10..10);
        let up = move_lines(text, 4..4, false).unwrap();
        assert_eq!(apply(text, &up), "deux\nun\ntrois\n");
        assert_eq!(up.selection, 1..1);
        assert_eq!(move_lines(text, 0..0, false), None);
        assert_eq!(move_lines(text, 9..9, true), None);

        assert_eq!(apply(text, &delete(text, 4..4)), "un\ntrois\n");
        assert_eq!(apply("un\ndeux", &delete("un\ndeux", 4..4)), "un");
    }
}
