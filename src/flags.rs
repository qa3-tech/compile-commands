//! Splits flag variables such as `CFLAGS` into words, honoring shell quotes,
//! so `-DNAME="two words"` stays one argument.

#[derive(Debug, Clone, PartialEq)]
pub enum Split {
    Words(Vec<String>),
    UnterminatedQuote,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Quote {
    None,
    Single,
    Double,
}

/// Word being built while scanning.
struct Scan {
    words: Vec<String>,
    current: String,
    in_word: bool,
    quote: Quote,
}

/// Splits on whitespace outside quotes. Single quotes keep text as is; inside
/// double quotes a backslash escapes `"` and `\`; outside quotes a backslash
/// escapes the next character.
#[must_use]
pub fn split(text: &str) -> Split {
    let mut scan = Scan {
        words: Vec::new(),
        current: String::new(),
        in_word: false,
        quote: Quote::None,
    };
    let mut characters = text.chars();

    while let Some(character) = characters.next() {
        match scan.quote {
            Quote::None => scan_unquoted(&mut scan, character, &mut characters),
            Quote::Single => {
                if character == '\'' {
                    scan.quote = Quote::None;
                } else {
                    scan.current.push(character);
                }
            }
            Quote::Double => scan_double_quoted(&mut scan, character, &mut characters),
        }
    }
    if scan.quote != Quote::None {
        return Split::UnterminatedQuote;
    }
    if scan.in_word {
        scan.words.push(scan.current);
    }
    Split::Words(scan.words)
}

fn scan_unquoted(scan: &mut Scan, character: char, characters: &mut std::str::Chars) {
    if character.is_whitespace() {
        if scan.in_word {
            scan.words.push(std::mem::take(&mut scan.current));
            scan.in_word = false;
        }
        return;
    }
    scan.in_word = true;
    match character {
        '\'' => scan.quote = Quote::Single,
        '"' => scan.quote = Quote::Double,
        '\\' => {
            if let Some(escaped) = characters.next() {
                scan.current.push(escaped);
            }
        }
        other => scan.current.push(other),
    }
}

fn scan_double_quoted(scan: &mut Scan, character: char, characters: &mut std::str::Chars) {
    match character {
        '"' => scan.quote = Quote::None,
        '\\' => match characters.next() {
            Some(escaped @ ('"' | '\\')) => scan.current.push(escaped),
            Some(other) => {
                scan.current.push('\\');
                scan.current.push(other);
            }
            None => scan.current.push('\\'),
        },
        other => scan.current.push(other),
    }
}
