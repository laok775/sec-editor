use std::{ops::Range, path::Path};

use cpui::{Color, Font, Painter};
use cpui_render::FontSystem;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Syntax {
    IniEnv,
    Yaml,
}

pub fn for_path(path: &Path) -> Option<Syntax> {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    if path.file_name().is_some_and(|name| name == ".env")
        || extension.eq_ignore_ascii_case("ini")
        || extension.eq_ignore_ascii_case("env")
    {
        Some(Syntax::IniEnv)
    } else if extension.eq_ignore_ascii_case("yaml") || extension.eq_ignore_ascii_case("yml") {
        Some(Syntax::Yaml)
    } else {
        None
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Kind {
    Plain,
    Name,
    Operator,
    Literal,
    Number,
    Comment,
}

pub fn paint(
    p: &mut Painter<'_>,
    fonts: &FontSystem,
    font: Font,
    at: (f32, f32),
    line: &str,
    visible: Range<usize>,
    syntax: Syntax,
) {
    let theme = *p.theme();
    let dark = theme.is_dark();
    let comment = if dark { 0x8c9098 } else { 0x646772 };
    let name = if dark { 0xc77dbb } else { 0x871094 };
    let literal = if dark { 0x6aab73 } else { 0x057414 };
    let number = if dark { 0x2aacb8 } else { 0x1750eb };
    let operator = if dark { 0xcf8e6d } else { 0x0033b3 };

    // Draw tokens separately only when the line has LTR ordering. Keep complex bidirectional
    // lines and unusually long lines on the renderer's single-run path.
    if line.len() > 4096 || !line.is_ascii() {
        p.text(font, at, &line[visible], theme.foreground);
        return;
    }
    let mut x = at.0;
    let mut remaining = visible.len();
    for (text, kind) in tokens(line, syntax, visible) {
        let color = match kind {
            Kind::Plain => theme.foreground,
            Kind::Name => Color::hex(name),
            Kind::Operator => Color::hex(operator),
            Kind::Literal => Color::hex(literal),
            Kind::Number => Color::hex(number),
            Kind::Comment => Color::hex(comment),
        };
        p.text(font, (x, at.1), text, color);
        remaining -= text.len();
        if remaining > 0 {
            x += fonts.measure(font, text);
        }
    }
}

// Classify the whole line before clipping it to a wrapped row.
fn tokens(line: &str, syntax: Syntax, visible: Range<usize>) -> impl Iterator<Item = (&str, Kind)> {
    let [item, key, separator, raw, comment] = match syntax {
        Syntax::IniEnv => ini_fields(line),
        Syntax::Yaml => yaml_fields(line),
    };
    let value = raw.trim();
    let kind = if syntax == Syntax::IniEnv && separator.is_empty() {
        Kind::Plain
    } else if value.starts_with(['"', '\''])
        || (syntax == Syntax::Yaml
            && ["true", "false", "null", "~"]
                .iter()
                .any(|s| value.eq_ignore_ascii_case(s)))
    {
        Kind::Literal
    } else if value.parse::<f64>().is_ok() {
        Kind::Number
    } else {
        Kind::Plain
    };
    let mut byte = 0;
    [
        (item, Kind::Operator),
        (key, Kind::Name),
        (separator, Kind::Operator),
        (raw, kind),
        (comment, Kind::Comment),
    ]
    .into_iter()
    .filter_map(move |(text, kind)| {
        let from = visible.start.max(byte);
        byte += text.len();
        let to = visible.end.min(byte);
        (from < to).then(|| (&line[from..to], kind))
    })
}

fn ini_fields(line: &str) -> [&str; 5] {
    let trimmed = line.trim_start();
    if trimmed.starts_with(['#', ';']) {
        ["", "", "", "", line]
    } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
        ["", line, "", "", ""]
    } else if let Some(equal) = line.find('=') {
        let (value, comment) = split_value(&line[equal + 1..]);
        ["", &line[..equal], "=", value, comment]
    } else {
        ["", "", "", line, ""]
    }
}

// One block-style YAML item per line. Only a separated '-' or ':' is structural.
fn yaml_fields(line: &str) -> [&str; 5] {
    let trimmed = line.trim_start();
    let (item, rest) = if let Some(tail) = trimmed.strip_prefix('-')
        && (tail.is_empty() || tail.starts_with(char::is_whitespace))
    {
        line.split_at(line.len() - tail.len())
    } else {
        ("", line)
    };
    let mut colon = None;
    let mut comment = rest.len();
    let mut quote = None;
    let mut whitespace = true;
    let mut chars = rest.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if let Some(q) = quote {
            if (q == '"' && ch == '\\')
                || (q == '\'' && ch == '\'' && chars.peek().is_some_and(|&(_, c)| c == '\''))
            {
                chars.next();
            } else if ch == q {
                quote = None;
            }
        } else if whitespace && matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if whitespace && ch == '#' {
            comment = i;
            break;
        } else if ch == ':'
            && colon.is_none()
            && chars.peek().is_none_or(|&(_, c)| c.is_whitespace())
        {
            colon = Some(i);
        }
        whitespace = ch.is_whitespace();
    }
    let (body, tail) = rest.split_at(comment);
    if let Some(i) = colon {
        [item, &body[..i], ":", &body[i + 1..], tail]
    } else {
        [item, "", "", body, tail]
    }
}

fn split_value(value: &str) -> (&str, &str) {
    let mut quote = None;
    let mut escaped = false;
    let mut whitespace = true;
    for (index, ch) in value.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' && quote == Some('"') {
            escaped = true;
        } else if quote.is_some() {
            if quote == Some(ch) {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if matches!(ch, '#' | ';') && whitespace {
            return value.split_at(index);
        }
        whitespace = ch.is_whitespace();
    }
    (value, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_follows_the_file_type() {
        for name in ["a.yaml", "file.YmL", ".config.YAML"] {
            assert_eq!(for_path(Path::new(name)), Some(Syntax::Yaml));
        }
        for name in [".env", "test.ENV", "local.ini"] {
            assert_eq!(for_path(Path::new(name)), Some(Syntax::IniEnv));
        }
        assert_eq!(for_path(Path::new("a.yaml.txt")), None);
    }

    #[test]
    fn yaml_separators_respect_quotes_and_whitespace() {
        assert_eq!(
            yaml_fields("  - 'a: # b': \"x \\\" # y\" # end"),
            ["  -", " 'a: # b'", ":", " \"x \\\" # y\" ", "# end"]
        );
        assert_eq!(
            yaml_fields("k: 'it''s # quoted' # end"),
            ["", "k", ":", " 'it''s # quoted' ", "# end"]
        );
        assert_eq!(
            yaml_fields("- https://example.invalid:80/x#fragment # note"),
            ["-", "", "", " https://example.invalid:80/x#fragment ", "# note"]
        );
        assert_eq!(yaml_fields("key:"), ["", "key", ":", "", ""]);
        assert_eq!(yaml_fields("-12"), ["", "", "", "-12", ""]);
        assert_eq!(
            yaml_fields("x: a ; b # c"),
            ["", "x", ":", " a ; b ", "# c"]
        );
    }

    #[test]
    fn ini_and_env_keep_their_own_delimiters() {
        assert_eq!(
            ini_fields("k='a # b' ; note"),
            ["", "k", "=", "'a # b' ", "; note"]
        );
        assert_eq!(ini_fields("x: 1"), ["", "", "", "x: 1", ""]);
        assert_eq!(ini_fields("[group]"), ["", "[group]", "", "", ""]);
        assert_eq!(
            tokens("a=3;4", Syntax::IniEnv, 2..5).next(),
            Some(("3;4", Kind::Plain))
        );
    }

    #[test]
    fn wrapped_slices_keep_the_full_line_token_colors() {
        let line = "  - enabled: true # on";
        let selected = tokens(line, Syntax::Yaml, 2..20).collect::<Vec<_>>();
        assert_eq!(
            selected,
            [
                ("-", Kind::Operator),
                (" enabled", Kind::Name),
                (":", Kind::Operator),
                (" true ", Kind::Literal),
                ("# ", Kind::Comment),
            ]
        );
        assert_eq!(
            tokens("- 123", Syntax::Yaml, 3..4).next(),
            Some(("2", Kind::Number))
        );
        assert_eq!(tokens(line, Syntax::Yaml, 4..4).count(), 0);
    }
}
