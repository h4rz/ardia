use ardia_engine::KeyChord;
use ardia_state::windows::WindowKind;

const MAC_ESCAPE_KEY_CODE: u16 = 53;
const VIRTUAL_ESCAPE_KEY_CODE: u16 = 0x1b;

fn escape_key_code(backend: ardia_engine::EngineBackend) -> u16 {
    match backend {
        ardia_engine::EngineBackend::Mac => MAC_ESCAPE_KEY_CODE,
        ardia_engine::EngineBackend::Mock if cfg!(target_os = "macos") => MAC_ESCAPE_KEY_CODE,
        _ => VIRTUAL_ESCAPE_KEY_CODE,
    }
}

pub(super) fn page_escape_feeds_recovery(
    backend: ardia_engine::EngineBackend,
    has_gpui: bool,
    chrome_recoverable: bool,
) -> bool {
    has_gpui && chrome_recoverable && backend != ardia_engine::EngineBackend::Windows
}

pub(super) fn is_unmodified_escape(
    backend: ardia_engine::EngineBackend,
    event: &ardia_engine::KeyEvent,
) -> bool {
    if event.kind != ardia_engine::KeyEventKind::Down || event.is_repeat {
        return false;
    }
    let blocked = ardia_engine::Modifiers::COMMAND
        | ardia_engine::Modifiers::OPTION
        | ardia_engine::Modifiers::CONTROL
        | ardia_engine::Modifiers::SHIFT;
    if (event.modifiers.0 & blocked.0) != 0 {
        return false;
    }
    event.key_code == escape_key_code(backend) || event.characters_ignoring_modifiers == "\u{1b}"
}

pub fn mac_safe_mode_chord() -> KeyChord {
    use ardia_engine::Modifiers;
    KeyChord::new(
        "r",
        Modifiers::COMMAND | Modifiers::OPTION | Modifiers::SHIFT,
    )
    .normalized()
}

pub fn is_mac_safe_mode_key(event: &ardia_engine::KeyEvent) -> bool {
    event.kind == ardia_engine::KeyEventKind::Down
        && !event.is_repeat
        && event.chord() == mac_safe_mode_chord()
}

pub fn popups_open_as_tabs_in(enabled: bool, front: Option<WindowKind>) -> bool {
    enabled && front != Some(WindowKind::LittleArdia)
}
