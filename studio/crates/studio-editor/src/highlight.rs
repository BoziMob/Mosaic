use std::{ops::Range, path::Path, sync::LazyLock};
use syntect::parsing::{
    ParseState, Scope, ScopeStack, SyntaxDefinition, SyntaxReference, SyntaxSet,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    Function,
    Type,
    Variable,
}

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(|| {
    let mut builder = two_face::syntax::extra_newlines().into_builder();
    let bitbake = SyntaxDefinition::load_from_str(
        include_str!("../syntaxes/BitBake.sublime-syntax"),
        true,
        None,
    )
    .expect("bundled BitBake syntax must be valid");
    builder.add(bitbake);
    builder.build()
});

/// License notices for the bundled syntax definitions.
pub fn grammar_notices() -> &'static str {
    static NOTICES: LazyLock<String> = LazyLock::new(|| {
        use std::fmt::Write;

        let mut notices = String::from("BitBake syntax (Driim/bitbake-syntax)\n");
        notices.push_str(include_str!("../syntaxes/LICENSE"));
        notices.push_str("\nSyntax definitions from two-face and bat\n");
        for license in two_face::acknowledgement::listing().for_syntaxes() {
            writeln!(
                notices,
                "\n{}\n{}",
                license.rel_path.display(),
                license.text
            )
            .expect("writing to a string cannot fail");
        }
        notices
    });
    &NOTICES
}

static SCOPES: LazyLock<Vec<(Scope, Token)>> = LazyLock::new(|| {
    use Token::*;
    [
        ("comment", Comment),
        ("punctuation.definition.comment", Comment),
        ("string", String),
        ("punctuation.definition.string", String),
        ("constant.numeric", Number),
        ("entity.name.function", Function),
        ("support.function", Function),
        ("entity.name.type", Type),
        ("entity.name.class", Type),
        ("entity.name.struct", Type),
        ("entity.name.enum", Type),
        ("support.type", Type),
        ("support.class", Type),
        ("variable", Variable),
        ("entity.name.section", Keyword),
        ("entity.section", Keyword),
        ("punctuation.definition.section", Keyword),
        ("keyword.operator", Plain),
        ("keyword", Keyword),
        ("storage", Keyword),
        ("constant.language", Keyword),
    ]
    .into_iter()
    .map(|(scope, token)| (Scope::new(scope).expect("valid scope"), token))
    .collect()
});

fn classify(stack: &ScopeStack) -> Token {
    stack
        .as_slice()
        .iter()
        .rev()
        .find_map(|scope| {
            SCOPES
                .iter()
                .find(|(prefix, _)| prefix.is_prefix_of(*scope))
                .map(|(_, token)| *token)
        })
        .unwrap_or(Token::Plain)
}

fn syntax_for_path<'a>(path: &Path, syntaxes: &'a SyntaxSet) -> Option<&'a SyntaxReference> {
    let name = path.file_name()?.to_str()?;
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    // These files use BitBake and systemd syntax in Mosaic projects.
    let special = match extension.to_ascii_lowercase().as_str() {
        "h" => Some("C++"),
        "bb" | "bbappend" | "bbclass" | "inc" | "conf" => Some("BitBake"),
        "service" | "socket" | "target" | "timer" | "mount" | "automount" | "device" | "path"
        | "slice" | "scope" | "swap" => Some("INI"),
        _ => None,
    };
    match special {
        Some(special) => syntaxes.find_syntax_by_name(special),
        None => syntaxes
            .find_syntax_by_extension(name)
            .or_else(|| syntaxes.find_syntax_by_extension(extension)),
    }
}

fn push(spans: &mut Vec<(Range<usize>, Token)>, range: Range<usize>, token: Token) {
    if range.is_empty() {
        return;
    }
    if let Some((previous, kind)) = spans.last_mut()
        && *kind == token
        && previous.end == range.start
    {
        previous.end = range.end;
    } else {
        spans.push((range, token));
    }
}

fn plain(text: &str) -> Vec<(Range<usize>, Token)> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![(0..text.len(), Token::Plain)]
    }
}

const MAX_LINE_BYTES: usize = 16 * 1024;

/// Highlights a source buffer using the grammar associated with its path.
/// Unsupported files, oversized drafts, and parser errors remain plain text.
/// Ranges are contiguous UTF-8 byte offsets into the unchanged input.
pub fn highlight(text: &str, path: &Path) -> Vec<(Range<usize>, Token)> {
    // Long lines can monopolize the shared worker and produce hundreds of thousands
    // of spans. Keep the whole source plain to preserve multiline grammar state.
    if text.is_empty()
        || text.len() > crate::MAX_TEXT_BYTES
        || text.split('\n').any(|line| line.len() > MAX_LINE_BYTES)
    {
        return plain(text);
    }
    let syntaxes = &*SYNTAXES;
    let Some(syntax) = syntax_for_path(path, syntaxes) else {
        return plain(text);
    };
    let mut parser = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut spans = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let Ok(operations) = parser.parse_line(line, syntaxes) else {
            return plain(text);
        };
        let mut start = 0;
        for (end, operation) in operations {
            if end < start || !line.is_char_boundary(end) {
                return plain(text);
            }
            push(&mut spans, offset + start..offset + end, classify(&stack));
            if stack.apply(&operation).is_err() {
                return plain(text);
            }
            start = end;
        }
        push(
            &mut spans,
            offset + start..offset + line.len(),
            classify(&stack),
        );
        offset += line.len();
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str, path: &str) -> Vec<(Range<usize>, Token)> {
        let spans = highlight(text, Path::new(path));
        let mut end = 0;
        for (range, _) in &spans {
            assert_eq!(range.start, end, "{path}");
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            end = range.end;
        }
        assert_eq!(end, text.len(), "{path}");
        spans
    }

    fn contains(text: &str, spans: &[(Range<usize>, Token)], needle: &str, token: Token) -> bool {
        text.match_indices(needle).any(|(start, _)| {
            spans.iter().any(|(range, kind)| {
                *kind == token && range.start <= start && range.end >= start + needle.len()
            })
        })
    }

    #[test]
    fn common_paths_use_bundled_grammars() {
        for (path, text, needle, token) in [
            (
                "unit.c",
                "int main() { return 3; }",
                "return",
                Token::Keyword,
            ),
            ("unit.hpp", "class Thing {};", "Thing", Token::Type),
            (
                "unit.rs",
                "fn main() { let value = 3; }",
                "let",
                Token::Keyword,
            ),
            ("unit.py", "# strøm\nreturn 3", "# strøm", Token::Comment),
            (
                "Unit.qml",
                "import QtQuick\nItem { property string greeting: \"Hei\" }",
                "\"Hei\"",
                Token::String,
            ),
            (
                "CMakeLists.txt",
                "project(Example)\nset(MODE release)",
                "set",
                Token::Function,
            ),
            (
                "unit.json",
                "{\"flag\": true, \"count\": 3}",
                "3",
                Token::Number,
            ),
            ("unit.sh", "export MODE=release", "export", Token::Keyword),
            (
                "unit.service",
                "[Service]\nExecStart=/usr/bin/example",
                "[Service]",
                Token::Keyword,
            ),
            (
                "Cargo.toml",
                "[package]\nname = \"example\"",
                "\"example\"",
                Token::String,
            ),
            ("README.md", "# Heading\n", "Heading", Token::Keyword),
        ] {
            let spans = check(text, path);
            assert!(contains(text, &spans, needle, token), "{path}: {spans:?}");
        }
    }

    #[test]
    fn prior_extensions_resolve_to_the_expected_grammars() {
        for (extensions, grammar) in [
            ("c", "C"),
            ("cc cpp cxx c++ h hh hpp hxx", "C++"),
            ("rs", "Rust"),
            ("py pyw", "Python"),
            ("qml", "QML"),
            ("cmake", "CMake"),
            ("json", "JSON"),
            ("sh bash", "Bourne Again Shell (bash)"),
            ("bb bbappend bbclass inc conf", "BitBake"),
            (
                "service socket target timer mount automount device path slice scope swap",
                "INI",
            ),
        ] {
            for extension in extensions.split_ascii_whitespace() {
                let path = format!("unit.{extension}");
                assert_eq!(
                    syntax_for_path(Path::new(&path), &SYNTAXES).map(|syntax| syntax.name.as_str()),
                    Some(grammar),
                    "{path}"
                );
            }
        }
        assert_eq!(
            syntax_for_path(Path::new("CMakeLists.txt"), &SYNTAXES)
                .map(|syntax| syntax.name.as_str()),
            Some("CMake")
        );
    }

    #[test]
    fn grammar_notices_include_the_vendored_license() {
        assert!(grammar_notices().contains("Copyright (c) 2016 Dmitriy Falko"));
        assert!(grammar_notices().contains("Syntax definitions from two-face and bat"));
    }

    #[test]
    fn nested_and_multiline_syntax_preserves_unicode_and_line_endings() {
        let text = "/* outer\r\ncomment */\r\nconst char *name = \"strøm\"; // end";
        let spans = check(text, "unit.cpp");
        assert!(contains(text, &spans, "comment", Token::Comment));
        assert!(contains(text, &spans, "strøm", Token::String));
        let text = "value = \"\"\"one\nstrøm\"\"\"\nprint(value)";
        let spans = check(text, "unit.py");
        assert!(contains(text, &spans, "strøm", Token::String));
        assert!(contains(text, &spans, "print", Token::Function));
    }

    #[test]
    fn bitbake_recipe_highlights_embedded_languages() {
        let text = r#"SUMMARY = "Example service"
LICENSE = "MIT"
SRC_URI:append = " file://fix.patch"
inherit systemd
python do_check() {
    value = 42
    bb.note("checking")
}
do_install:append() {
    install -d ${D}${bindir}
    echo "done"
}
"#;
        let spans = check(text, "example.bbappend");
        for (needle, token) in [
            ("SUMMARY", Token::Variable),
            ("Example service", Token::String),
            ("inherit", Token::Keyword),
            ("42", Token::Number),
            ("checking", Token::String),
            ("echo", Token::Function),
        ] {
            assert!(contains(text, &spans, needle, token), "{needle}: {spans:?}");
        }
        for extension in ["bb", "bbappend", "bbclass", "inc", "conf"] {
            assert!(contains(
                "require base.inc",
                &check("require base.inc", &format!("unit.{extension}")),
                "require",
                Token::Keyword
            ));
        }
    }

    #[test]
    fn plain_fallback_and_incomplete_input_are_lossless() {
        assert!(check("", "unit.rs").is_empty());
        for (path, text) in [
            ("unknown.no_syntax", "α\r\nunfinished"),
            ("unit.rs", "let value = \"strøm"),
            ("unit.py", "def incomplete("),
        ] {
            check(text, path);
        }
        for text in [
            "a".repeat(crate::MAX_TEXT_BYTES + 1),
            "a".repeat(MAX_LINE_BYTES + 1),
        ] {
            assert_eq!(check(&text, "unit.rs"), vec![(0..text.len(), Token::Plain)]);
        }
    }
}
