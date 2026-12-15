//! Turns script text into tokens and resolves line continuation.

use crate::ScriptError;

/// One lexical element of a script.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    Newline,
    Eof,
}

/// A token with the 1-based line and column where it starts.
#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub tok: Tok,
    pub line: usize,
    pub col: usize,
}

impl Tok {
    /// Wording used in "expected X but found Y" messages.
    pub fn describe(&self) -> String {
        match self {
            Tok::Num(n) => format!("number {n}"),
            Tok::Str(s) => format!("string \"{s}\""),
            Tok::Ident(s) => format!("'{s}'"),
            Tok::Op(s) => format!("'{s}'"),
            Tok::Newline => "end of line".to_string(),
            Tok::Eof => "end of script".to_string(),
        }
    }
}

/// Operators and punctuation; two-character forms come first so they win.
const OPS: [&str; 18] = ["+=", "-=", "*=", "/=", "&=", "+", "-", "*", "/", "&", "=", "(", ")", "[", "]", ",", ".", ":"];

/// A newline right after one of these does not end the statement.
const CONTINUES: [&str; 6] = ["+", "-", "*", "/", "&", ","];

fn error<T>(line: usize, col: usize, message: impl Into<String>) -> Result<T, ScriptError> {
    Err(ScriptError { line, col, message: message.into() })
}

/// Splits `source` into tokens. Newlines inside brackets or after a
/// trailing operator are dropped, as are blank lines and comments.
pub(crate) fn lex(source: &str) -> Result<Vec<Token>, ScriptError> {
    let mut out: Vec<Token> = Vec::new();
    let mut open: Vec<(usize, usize, char)> = Vec::new();
    let mut end = (1, 1);
    for (index, text) in source.lines().enumerate() {
        let line = index + 1;
        let chars: Vec<char> = text.chars().collect();
        end = (line, chars.len() + 1);
        let mut i = 0;
        while i < chars.len() {
            let (c, col) = (chars[i], i + 1);
            if c == '#' {
                break;
            }
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            let start = i;
            let tok = if c.is_ascii_digit() {
                let digits = |mut j: usize| {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    j
                };
                let is_digit = |j: usize| chars.get(j).is_some_and(|d| d.is_ascii_digit());
                i = digits(i);
                if chars.get(i) == Some(&'.') && is_digit(i + 1) {
                    i = digits(i + 1);
                }
                if matches!(chars.get(i), Some('e' | 'E')) {
                    let sign = usize::from(matches!(chars.get(i + 1), Some('+' | '-')));
                    if is_digit(i + 1 + sign) {
                        i = digits(i + 1 + sign);
                    }
                }
                let text: String = chars[start..i].iter().collect();
                match text.parse::<f64>() {
                    Ok(n) if n.is_finite() => Tok::Num(n),
                    _ => return error(line, col, format!("number '{text}' is out of range")),
                }
            } else if c.is_alphabetic() || c == '_' {
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                Tok::Ident(chars[start..i].iter().collect())
            } else if c == '"' {
                let Some(len) = chars[i + 1..].iter().position(|&d| d == '"') else {
                    return error(line, col, "string is missing its closing '\"'");
                };
                i += len + 2;
                Tok::Str(chars[start + 1..i - 1].iter().collect())
            } else {
                let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
                let Some(op) = OPS.iter().find(|op| rest.starts_with(**op)) else {
                    return error(line, col, format!("unexpected character '{c}'"));
                };
                i += op.len();
                match c {
                    '(' | '[' => open.push((line, col, c)),
                    ')' | ']' => {
                        open.pop();
                    }
                    _ => {}
                }
                Tok::Op(op)
            };
            out.push(Token { tok, line, col });
        }
        let continues = match out.last().map(|t| &t.tok) {
            None | Some(Tok::Newline) => true,
            Some(Tok::Op(op)) => CONTINUES.contains(op),
            _ => false,
        };
        if open.is_empty() && !continues {
            out.push(Token { tok: Tok::Newline, line, col: chars.len() + 1 });
        }
    }
    if let Some(&(line, col, c)) = open.first() {
        return error(line, col, format!("'{c}' is never closed"));
    }
    out.push(Token { tok: Tok::Eof, line: end.0, col: end.1 });
    Ok(out)
}
