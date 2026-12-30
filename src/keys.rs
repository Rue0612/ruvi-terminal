//! The keys that an agent writes, in Vim's notation: `ihello<Esc>:w<CR>`.

/// Most characters of one call's keys.
pub const MAX_KEYS_LEN: usize = 4096;
const ESC: u8 = 0x1b;

/// The bytes that a terminal sends for `keys`, in a new part after each `Esc`:
/// together with the next key it would mean `Alt`. `app_cursor` is whether the
/// program asked for the other form of the arrows.
///
/// # Errors
/// The name in angle brackets that is no key.
pub fn bytes_of(keys: &str, app_cursor: bool) -> Result<Vec<Vec<u8>>, String> {
    if keys.len() > MAX_KEYS_LEN {
        return Err(format!("keys can have up to {MAX_KEYS_LEN} bytes"));
    }
    let mut parts = Vec::new();
    let mut bytes = Vec::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            let end = rest.find('>').ok_or("write <lt> for the character <")?;
            let name = &rest[1..end];
            let key = named(name, app_cursor)
                .ok_or_else(|| format!("<{name}> is no key; write <lt> for the character <"))?;
            let is_escape = key.ends_with(&[ESC]);
            bytes.extend(key);
            if is_escape {
                parts.push(std::mem::take(&mut bytes));
            }
            rest = &rest[end + 1..];
        } else {
            let mut utf8 = [0; 4];
            bytes.extend(ch.encode_utf8(&mut utf8).bytes());
            rest = &rest[ch.len_utf8()..];
        }
    }
    if !bytes.is_empty() {
        parts.push(bytes);
    }
    Ok(parts)
}

/// The key called `name`, with its modifiers in front (`C-`, `A-`, `S-`).
fn named(name: &str, app_cursor: bool) -> Option<Vec<u8>> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut key = name;
    loop {
        let (flag, rest) = match key.as_bytes() {
            [b'C' | b'c', b'-', _, ..] => (&mut ctrl, &key[2..]),
            [b'A' | b'a' | b'M' | b'm', b'-', _, ..] => (&mut alt, &key[2..]),
            [b'S' | b's', b'-', _, ..] => (&mut shift, &key[2..]),
            _ => break,
        };
        if std::mem::replace(flag, true) {
            return None;
        }
        key = rest;
    }
    let modifiers = u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    if let Some(special) = special(&key.to_ascii_lowercase(), modifiers, app_cursor) {
        return Some(special);
    }
    let plain = plain(key, ctrl, shift)?;
    let mut bytes = if alt { vec![ESC] } else { Vec::new() };
    bytes.extend(plain);
    Some(bytes)
}

/// Keys that send an escape sequence, which carries the modifiers.
fn special(key: &str, modifiers: u8, app_cursor: bool) -> Option<Vec<u8>> {
    let letter = |last: char| match modifiers {
        0 if app_cursor => format!("\x1bO{last}"),
        0 => format!("\x1b[{last}"),
        _ => format!("\x1b[1;{}{last}", modifiers + 1),
    };
    let function = |last: char| match modifiers {
        0 => format!("\x1bO{last}"),
        _ => format!("\x1b[1;{}{last}", modifiers + 1),
    };
    let number = |code: u8| match modifiers {
        0 => format!("\x1b[{code}~"),
        _ => format!("\x1b[{code};{}~", modifiers + 1),
    };
    let sequence = match key {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "del" | "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        "tab" if modifiers == 1 => "\x1b[Z".to_owned(),
        _ => return None,
    };
    Some(sequence.into_bytes())
}

/// Keys that send characters. `None` when a terminal can't send that one.
fn plain(key: &str, ctrl: bool, shift: bool) -> Option<Vec<u8>> {
    let ch = match key.to_ascii_lowercase().as_str() {
        "cr" | "enter" | "return" => '\r',
        "esc" => char::from(ESC),
        "tab" => '\t',
        "bs" | "backspace" => '\x7f',
        "space" => ' ',
        "lt" => '<',
        "bar" => '|',
        "bslash" => '\\',
        _ => {
            let mut chars = key.chars();
            let only = chars.next()?;
            // `<x>` alone is a mistake: that key is written `x`.
            if chars.next().is_some() || !(ctrl || shift || key.is_ascii()) {
                return None;
            }
            only
        }
    };
    let ch = if shift { ch.to_ascii_uppercase() } else { ch };
    if !ctrl {
        return Some(ch.to_string().into_bytes());
    }
    let code = match ch {
        ' ' => 0,
        '@'..='_' | 'a'..='z' => u8::try_from(ch).ok()? & 0x1f,
        '?' => 0x7f,
        _ => return None,
    };
    Some(vec![code])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(keys: &str) -> String {
        String::from_utf8(bytes_of(keys, false).unwrap().concat()).unwrap()
    }

    #[test]
    fn text_and_named_keys_mix() {
        assert_eq!(sent("ihé<Esc>:w<CR>"), "ihé\x1b:w\r");
        assert_eq!(sent("a <lt>b> <Space><Tab><BS>"), "a <b>  \t\x7f");
    }

    #[test]
    fn modifiers_change_what_is_sent() {
        assert_eq!(sent("<C-w><c-Space><A-x><C-A-x>"), "\x17\0\x1bx\x1b\x18");
        assert_eq!(sent("<S-Tab><C-Right><S-F1>"), "\x1b[Z\x1b[1;5C\x1b[1;2P");
    }

    #[test]
    fn a_new_part_starts_after_escape_only() {
        let parts = bytes_of("a<Esc>:w<Up><A-x><Esc>", false).unwrap();
        assert_eq!(parts, [&b"a\x1b"[..], b":w\x1b[A\x1bx\x1b"]);
        assert_eq!(bytes_of("", false).unwrap(), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn arrows_follow_the_program() {
        assert_eq!(bytes_of("<Up>", true).unwrap().concat(), b"\x1bOA");
        assert_eq!(sent("<Up><PageDown><F5>"), "\x1b[A\x1b[6~\x1b[15~");
    }

    #[test]
    fn what_is_no_key_is_refused() {
        for keys in ["<Nope>", "a < b", "<>", "<C->", "<C-C-a>", "<C-é>", "<C-1>"] {
            assert!(bytes_of(keys, false).is_err(), "{keys}");
        }
        assert!(bytes_of(&"a".repeat(MAX_KEYS_LEN + 1), false).is_err());
    }
}
