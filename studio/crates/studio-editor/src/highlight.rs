use std::{ops::Range, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Cpp,
    Rust,
    Python,
    Qml,
    Cmake,
    Json,
    Bash,
    BitBake,
    Systemd,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        if path.file_name()?.to_str()? == "CMakeLists.txt" {
            return Some(Self::Cmake);
        }
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "c" | "cc" | "cpp" | "cxx" | "c++" | "h" | "hh" | "hpp" | "hxx" => Some(Self::Cpp),
            "rs" => Some(Self::Rust),
            "py" | "pyw" => Some(Self::Python),
            "qml" => Some(Self::Qml),
            "cmake" => Some(Self::Cmake),
            "json" => Some(Self::Json),
            "sh" | "bash" => Some(Self::Bash),
            "bb" | "bbappend" | "inc" | "bbclass" | "conf" => Some(Self::BitBake),
            "service" | "socket" | "target" | "timer" | "mount" | "automount" | "device"
            | "path" | "slice" | "scope" | "swap" => Some(Self::Systemd),
            _ => None,
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::Cpp => {
                "alignas auto bool break case char class const constexpr continue default delete do double else enum explicit extern false float for if inline int long namespace new nullptr override private protected public return short signed sizeof static struct switch template this throw true typedef typename union unsigned using virtual void volatile while"
            }
            Self::Rust => {
                "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while"
            }
            Self::Python => {
                "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return True try while with yield"
            }
            Self::Qml => {
                "abstract alias bool component const default else enum false function id if import int let list null on property readonly real required return signal string true var"
            }
            Self::Cmake => {
                "add_custom_command add_executable add_library cmake_minimum_required else elseif endif endforeach endfunction endmacro find_package foreach function if include install macro message option project return set target_compile_definitions target_include_directories target_link_libraries"
            }
            Self::Json => "false null true",
            Self::Bash => {
                "case do done elif else esac export fi for function if in local readonly return select then unset until while"
            }
            Self::BitBake => {
                "addhandler addtask after before deltask do_compile do_configure do_install fetch inherit include python require SUMMARY DESCRIPTION LICENSE SRC_URI DEPENDS RDEPENDS"
            }
            Self::Systemd => {
                "After Before Conflicts Description Environment ExecReload ExecStart ExecStartPre ExecStop Group OnCalendar RemainAfterExit Requires Restart Service Type Unit User WantedBy Wants"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
}

/// Lightweight, lossless tokenization for display.
pub fn highlight(text: &str, language: Language) -> Vec<(Range<usize>, Token)> {
    let mut spans: Vec<(Range<usize>, Token)> = Vec::new();
    let mut index = 0;
    let slash_comments = matches!(language, Language::Cpp | Language::Rust | Language::Qml);
    let hash_comments = matches!(
        language,
        Language::Python | Language::Cmake | Language::Bash | Language::BitBake | Language::Systemd
    );
    while index < text.len() {
        let rest = &text[index..];
        let first = rest.chars().next().expect("remaining text");
        let (length, token) = if (slash_comments && rest.starts_with("//"))
            || (hash_comments && first == '#')
            || (language == Language::Systemd && first == ';')
        {
            (rest.find('\n').unwrap_or(rest.len()), Token::Comment)
        } else if slash_comments && rest.starts_with("/*") {
            (
                rest[2..].find("*/").map_or(rest.len(), |end| end + 4),
                Token::Comment,
            )
        } else if language == Language::Systemd
            && first == '['
            && (index == 0 || text.as_bytes()[index - 1] == b'\n')
            && let Some(end) = rest.find([']', '\n'])
            && rest.as_bytes()[end] == b']'
        {
            (end + 1, Token::Keyword)
        } else if first == '"' || (first == '\'' && language != Language::Json) {
            (quoted_length(rest, first), Token::String)
        } else if first.is_ascii_digit() {
            let end = rest
                .find(|character: char| {
                    !character.is_ascii_alphanumeric() && !matches!(character, '.' | '_')
                })
                .unwrap_or(rest.len());
            (end, Token::Number)
        } else if first.is_alphabetic() || first == '_' {
            let end = rest
                .find(|character: char| !character.is_alphanumeric() && character != '_')
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let is_keyword = language.keywords().split_ascii_whitespace().any(|keyword| {
                keyword == word
                    || (language == Language::Cmake && keyword.eq_ignore_ascii_case(word))
            });
            (
                end,
                if is_keyword {
                    Token::Keyword
                } else {
                    Token::Plain
                },
            )
        } else {
            (first.len_utf8(), Token::Plain)
        };
        if let Some((range, previous)) = spans.last_mut()
            && *previous == token
        {
            range.end += length;
        } else {
            spans.push((index..index + length, token));
        }
        index += length;
    }
    spans
}

fn quoted_length(text: &str, quote: char) -> usize {
    let mut escaped = false;
    for (index, character) in text.char_indices().skip(1) {
        if character == '\n' || (character == quote && !escaped) {
            return index + usize::from(character == quote);
        }
        escaped = character == '\\' && !escaped;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_all_requested_formats_with_lossless_unicode_ranges() {
        for (file, input, marked, token) in [
            ("unit.c", "int strøm = 3; // comment", "int", Token::Keyword),
            ("unit.hpp", "class Thing {};", "class", Token::Keyword),
            ("unit.rs", "let strøm = 3;", "let", Token::Keyword),
            ("unit.py", "# strøm\nreturn 3", "# strøm", Token::Comment),
            (
                "Unit.qml",
                "property string greeting: \"Hei\"",
                "\"Hei\"",
                Token::String,
            ),
            (
                "CMakeLists.txt",
                "SET(MODE \"release\")",
                "SET",
                Token::Keyword,
            ),
            ("unit.json", "{\"flag\": true}", "true", Token::Keyword),
            ("unit.sh", "export MODE=release", "export", Token::Keyword),
            ("unit.bb", "require base.inc", "require", Token::Keyword),
            (
                "unit.bbappend",
                "SRC_URI += \"file://fix.patch\"",
                "SRC_URI",
                Token::Keyword,
            ),
            ("unit.inc", "inherit systemd", "inherit", Token::Keyword),
            (
                "unit.service",
                "[Service]\nExecStart=/usr/bin/example",
                "[Service]",
                Token::Keyword,
            ),
        ] {
            let spans = highlight(input, Language::from_path(Path::new(file)).unwrap());
            assert!(
                spans
                    .iter()
                    .any(|(range, kind)| &input[range.clone()] == marked && *kind == token),
                "{file}"
            );
            assert_eq!(
                spans
                    .into_iter()
                    .map(|(range, _)| &input[range])
                    .collect::<String>(),
                input
            );
        }
        assert_eq!(Language::from_path(Path::new("Cargo.toml")), None);
    }
}
