//! Reads the dependency files GCC and Clang write when the user's flags
//! include `-MMD` or `-MD`:
//! `object.o: source.c header.h \` with continued lines.

/// Files the object depends on, in order, from the first rule.
#[must_use]
pub fn parse(text: &str) -> Vec<String> {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let Some(first_rule) = joined.lines().find(|line| !line.trim().is_empty()) else {
        return Vec::new();
    };
    match rule_separator(first_rule) {
        Some(index) => split_words(&first_rule[index + 1..]),
        None => Vec::new(),
    }
}

/// Position of the colon that ends the target: one followed by whitespace or
/// the end of the line, so a Windows drive such as `C:\` is skipped.
fn rule_separator(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    (0..bytes.len()).find(|&index| {
        bytes[index] == b':' && bytes.get(index + 1).is_none_or(u8::is_ascii_whitespace)
    })
}

/// Splits on whitespace; `\ ` is a space inside a name and `$$` is `$`.
fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut characters = text.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            '\\' if characters.peek() == Some(&' ') => {
                current.push(' ');
                characters.next();
            }
            '$' if characters.peek() == Some(&'$') => {
                current.push('$');
                characters.next();
            }
            whitespace if whitespace.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}
