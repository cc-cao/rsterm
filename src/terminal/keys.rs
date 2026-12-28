use windows_reactor::{CharacterEventInfo, InputModifiers, KeyEventInfo};

/// Encodes a WinUI PreviewKeyDown event into VT/ANSI terminal input bytes.
/// Returns `Some(bytes)` if the key was handled as a control/special key,
/// or `None` if it should be handled by `on_character_received`.
pub fn encode_key_down(info: &KeyEventInfo, app_cursor: bool) -> Option<Vec<u8>> {
    let vk = info.key.0;
    let ctrl = info.modifiers.contains(InputModifiers::CONTROL);
    let alt = info.modifiers.contains(InputModifiers::ALT);
    let shift = info.modifiers.contains(InputModifiers::SHIFT);

    // Handle Ctrl+<letter> and Ctrl+symbols directly here because CharacterReceived
    // may or may not deliver control characters consistently across WinUI controls.
    if ctrl && !alt {
        match vk {
            // Ctrl+C handled by caller if selection exists; otherwise ETX (0x03)
            0x41..=0x5A => {
                // A..Z -> 1..26
                let byte = (vk - 0x40) as u8;
                return Some(vec![byte]);
            }
            0xDB => return Some(vec![0x1B]), // Ctrl+[ -> ESC
            0xDC => return Some(vec![0x1C]), // Ctrl+\
            0xDD => return Some(vec![0x1D]), // Ctrl+]
            0x36 => return Some(vec![0x1E]), // Ctrl+6 / ^
            0xBD => return Some(vec![0x1F]), // Ctrl+- / _
            0x20 => return Some(vec![0x00]), // Ctrl+Space
            _ => {}
        }
    }

    let seq: Option<&[u8]> = match vk {
        0x0D => Some(b"\r"), // Enter
        0x20 => Some(b" "), // Space
        0x08 => {
            if alt {
                Some(b"\x1b\x7f")
            } else {
                Some(b"\x7f") // Backspace
            }
        }
        0x09 => {
            if shift {
                Some(b"\x1b[Z") // Backtab
            } else {
                Some(b"\t")
            }
        }
        0x1B => Some(b"\x1b"), // Escape
        0x26 => Some(if app_cursor { b"\x1bOA" } else { b"\x1b[A" }), // Up
        0x28 => Some(if app_cursor { b"\x1bOB" } else { b"\x1b[B" }), // Down
        0x27 => Some(if app_cursor { b"\x1bOC" } else { b"\x1b[C" }), // Right
        0x25 => Some(if app_cursor { b"\x1bOD" } else { b"\x1b[D" }), // Left
        0x24 => Some(if app_cursor { b"\x1bOH" } else { b"\x1b[H" }), // Home
        0x23 => Some(if app_cursor { b"\x1bOF" } else { b"\x1b[F" }), // End
        0x2D => Some(b"\x1b[2~"), // Insert
        0x2E => Some(b"\x1b[3~"), // Delete
        0x21 => Some(b"\x1b[5~"), // PageUp
        0x22 => Some(b"\x1b[6~"), // PageDown
        0x70 => Some(b"\x1bOP"),  // F1
        0x71 => Some(b"\x1bOQ"),  // F2
        0x72 => Some(b"\x1bOR"),  // F3
        0x73 => Some(b"\x1bOS"),  // F4
        0x74 => Some(b"\x1b[15~"), // F5
        0x75 => Some(b"\x1b[17~"), // F6
        0x76 => Some(b"\x1b[18~"), // F7
        0x77 => Some(b"\x1b[19~"), // F8
        0x78 => Some(b"\x1b[20~"), // F9
        0x79 => Some(b"\x1b[21~"), // F10
        0x7A => Some(b"\x1b[23~"), // F11
        0x7B => Some(b"\x1b[24~"), // F12
        _ => None,
    };

    if let Some(base) = seq {
        let mut out = Vec::with_capacity(base.len() + 4);
        if alt && !base.starts_with(b"\x1b") {
            out.push(0x1B);
        }
        out.extend_from_slice(base);
        // Apply xterm modifier encoding for arrow/nav keys when Ctrl/Shift/Alt held
        if (ctrl || shift || alt) && matches!(vk, 0x21..=0x28 | 0x2D | 0x2E) {
            let mut m = 1u8;
            if shift {
                m += 1;
            }
            if alt {
                m += 2;
            }
            if ctrl {
                m += 4;
            }
            let modified = match vk {
                0x26 => format!("\x1b[1;{m}A"),
                0x28 => format!("\x1b[1;{m}B"),
                0x27 => format!("\x1b[1;{m}C"),
                0x25 => format!("\x1b[1;{m}D"),
                0x24 => format!("\x1b[1;{m}H"),
                0x23 => format!("\x1b[1;{m}F"),
                0x2D => format!("\x1b[2;{m}~"),
                0x2E => format!("\x1b[3;{m}~"),
                0x21 => format!("\x1b[5;{m}~"),
                0x22 => format!("\x1b[6;{m}~"),
                _ => return Some(out),
            };
            return Some(modified.into_bytes());
        }
        return Some(out);
    }

    // Alt+<printable> is emitted here when CharacterReceived skips it
    if alt && !ctrl && (0x20..=0x7E).contains(&vk) {
        let mut ch = vk as u8 as char;
        if !shift && ch.is_ascii_uppercase() {
            ch = ch.to_ascii_lowercase();
        }
        return Some(vec![0x1B, ch as u8]);
    }

    None
}

/// Encodes a WinUI CharacterReceived event (including UTF-16 surrogate pairs for emoji/CJK ext).
pub fn encode_character(
    info: &CharacterEventInfo,
    pending_surrogate: &mut Option<u16>,
) -> Option<Vec<u8>> {
    let unit = info.character;
    // Ignore control chars already sent by encode_key_down
    if unit < 0x20 || unit == 0x7F {
        return None;
    }
    if (0xD800..=0xDBFF).contains(&unit) {
        *pending_surrogate = Some(unit);
        return None;
    }
    let ch = if (0xDC00..=0xDFFF).contains(&unit) {
        let high = pending_surrogate.take()?;
        let code = 0x10000 + (((high as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
        char::from_u32(code)?
    } else {
        *pending_surrogate = None;
        char::from_u32(unit as u32)?
    };
    let mut buf = [0u8; 4];
    Some(ch.encode_utf8(&mut buf).as_bytes().to_vec())
}

