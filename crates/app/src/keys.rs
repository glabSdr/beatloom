//! Global keyboard dispatcher: one routing table from (active editor, focus, key) to an action.
//!
//! Focus contract: while a text field has focus, no DAW shortcut fires — Ctrl+C / Ctrl+V / Ctrl+A
//! keep their text meaning. (Our `Input` / `Select` components also stop key propagation, so the
//! root handler normally never sees those keys; the table enforces it regardless.)
//! Space is always transport play / stop, never navigation.

/// The editor tab that owns the canvas shortcuts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Editor {
    Rack,
    PianoRoll,
    Playlist,
}

/// What has keyboard focus.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    /// A text input / textarea / select: text shortcuts only.
    Text,
    /// An editor canvas or any other non-text element.
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum KeyName {
    /// A printable key, lower-cased.
    Char(String),
    Space,
    Escape,
    Delete,
    Backspace,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowLeft,
    ArrowRight,
    F1,
    F9,
    F10,
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeyPress {
    pub key: KeyName,
    /// Ctrl, or Cmd on macOS.
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    // Global
    PlayStop,
    /// Deselect / cancel a drag; stops the transport when there is nothing to cancel.
    Escape,
    Save,
    SaveAs,
    Undo,
    Redo,
    Record,
    Open,
    Export,
    New,
    ShowRack,
    ShowPiano,
    ShowPlaylist,
    ToggleSongMode,
    Metronome,
    Help,
    /// Show / hide the mixer panel (F9, FL Studio convention).
    ToggleMixer,
    /// Show / hide the fretboard panel (F10; no other F10 binding, no native menu to steal it).
    ToggleFretboard,
    // Editor scope (playlist, piano roll)
    Copy,
    Cut,
    Paste,
    Duplicate,
    SelectAll,
    Delete,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomFit,
    Home,
    End,
    PageBack,
    PageForward,
    // Playlist only
    Split,
    SplitGrid,
    /// Edit cursor ± one snap step (Left / Right) or ± one bar (Ctrl+Left / Ctrl+Right).
    CursorBack,
    CursorForward,
    CursorBarBack,
    CursorBarForward,
}

impl KeyPress {
    fn ch(&self, c: &str) -> bool {
        matches!(&self.key, KeyName::Char(k) if k == c)
    }
}

/// The routing table.
pub fn route(editor: Editor, focus: Focus, k: &KeyPress) -> Option<Action> {
    use Action::*;
    if focus == Focus::Text {
        return None;
    }
    let (c, s, a) = (k.ctrl, k.shift, k.alt);
    // Global shortcuts.
    let global = match &k.key {
        KeyName::Space if !c && !a => Some(PlayStop),
        KeyName::Escape => Some(Escape),
        KeyName::F1 => Some(Help),
        KeyName::F9 => Some(ToggleMixer),
        KeyName::F10 => Some(ToggleFretboard),
        _ if c && k.ch("s") => Some(if s { SaveAs } else { Save }),
        _ if c && k.ch("z") => Some(if s { Redo } else { Undo }),
        _ if c && k.ch("y") => Some(Redo),
        _ if c && k.ch("r") => Some(Record),
        _ if c && k.ch("o") => Some(Open),
        _ if c && k.ch("e") => Some(Export),
        _ if c && k.ch("n") => Some(New),
        _ if !c && !a && k.ch("1") => Some(ShowRack),
        _ if !c && !a && k.ch("2") => Some(ShowPiano),
        _ if !c && !a && k.ch("3") => Some(ShowPlaylist),
        _ if !c && !a && k.ch("l") => Some(ToggleSongMode),
        _ if !c && !a && k.ch("m") => Some(Metronome),
        _ if !c && k.ch("?") => Some(Help),
        _ => None,
    };
    if global.is_some() {
        return global;
    }
    if editor == Editor::Rack {
        return None;
    }
    // Editor scope.
    let scoped = match &k.key {
        KeyName::Delete | KeyName::Backspace if !c => Some(Delete),
        KeyName::Home if !c => Some(Home),
        KeyName::End if !c => Some(End),
        KeyName::PageUp if !c => Some(PageBack),
        KeyName::PageDown if !c => Some(PageForward),
        _ if c && !a && k.ch("c") => Some(Copy),
        _ if c && !a && k.ch("x") => Some(Cut),
        _ if c && !a && k.ch("v") => Some(Paste),
        _ if c && !a && k.ch("d") => Some(Duplicate),
        _ if c && !a && k.ch("a") => Some(SelectAll),
        _ if c && (k.ch("=") || k.ch("+")) => Some(ZoomIn),
        _ if c && (k.ch("-") || k.ch("_")) => Some(ZoomOut),
        _ if c && k.ch("0") => Some(ZoomReset),
        _ if c && k.ch("1") => Some(ZoomFit),
        _ => None,
    };
    if scoped.is_some() {
        return scoped;
    }
    match editor {
        Editor::Playlist if k.key == KeyName::ArrowLeft && !a => Some(if c { CursorBarBack } else { CursorBack }),
        Editor::Playlist if k.key == KeyName::ArrowRight && !a => Some(if c { CursorBarForward } else { CursorForward }),
        Editor::Playlist if !c && !a && k.ch("s") => Some(Split),
        Editor::Playlist if !c && !a && k.ch("g") => Some(SplitGrid),
        _ => None,
    }
}

/// Convert a Dioxus key event into the table's terms.
pub fn key_press(e: &dioxus::prelude::KeyboardEvent) -> KeyPress {
    use dioxus::prelude::{Key, ModifiersInteraction};
    let m = e.modifiers();
    let key = match e.key() {
        Key::Character(c) if c == " " => KeyName::Space,
        Key::Character(c) => KeyName::Char(c.to_lowercase()),
        Key::Escape => KeyName::Escape,
        Key::Delete => KeyName::Delete,
        Key::Backspace => KeyName::Backspace,
        Key::Home => KeyName::Home,
        Key::End => KeyName::End,
        Key::PageUp => KeyName::PageUp,
        Key::PageDown => KeyName::PageDown,
        Key::ArrowLeft => KeyName::ArrowLeft,
        Key::ArrowRight => KeyName::ArrowRight,
        Key::F1 => KeyName::F1,
        Key::F9 => KeyName::F9,
        Key::F10 => KeyName::F10,
        _ => KeyName::Other,
    };
    KeyPress { key, ctrl: m.ctrl() || m.meta(), shift: m.shift(), alt: m.alt() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn k(key: &str, ctrl: bool, shift: bool) -> KeyPress {
        let key = match key {
            "Space" => KeyName::Space,
            "Esc" => KeyName::Escape,
            "Del" => KeyName::Delete,
            "Backspace" => KeyName::Backspace,
            "Home" => KeyName::Home,
            "End" => KeyName::End,
            "PgUp" => KeyName::PageUp,
            "PgDn" => KeyName::PageDown,
            "Left" => KeyName::ArrowLeft,
            "Right" => KeyName::ArrowRight,
            "F9" => KeyName::F9,
            "F10" => KeyName::F10,
            c => KeyName::Char(c.to_string()),
        };
        KeyPress { key, ctrl, shift, alt: false }
    }

    #[test]
    fn routing_table() {
        use Editor::*;
        let o = Focus::Other;
        let rows: &[(Editor, &str, bool, bool, Option<Action>)] = &[
            // Space is transport everywhere, never navigation.
            (Playlist, "Space", false, false, Some(PlayStop)),
            (PianoRoll, "Space", false, false, Some(PlayStop)),
            (Rack, "Space", false, false, Some(PlayStop)),
            // Clipboard set, per editor.
            (Playlist, "c", true, false, Some(Copy)),
            (Playlist, "x", true, false, Some(Cut)),
            (Playlist, "v", true, false, Some(Paste)),
            (Playlist, "d", true, false, Some(Duplicate)),
            (Playlist, "a", true, false, Some(SelectAll)),
            (PianoRoll, "c", true, false, Some(Copy)),
            (PianoRoll, "x", true, false, Some(Cut)),
            (PianoRoll, "v", true, false, Some(Paste)),
            (PianoRoll, "d", true, false, Some(Duplicate)),
            (Playlist, "Del", false, false, Some(Delete)),
            (PianoRoll, "Backspace", false, false, Some(Delete)),
            (Playlist, "Esc", false, false, Some(Escape)),
            // The channel rack has no canvas clipboard.
            (Rack, "c", true, false, None),
            (Rack, "v", true, false, None),
            // Navigation keys.
            (Playlist, "=", true, false, Some(ZoomIn)),
            (Playlist, "+", true, true, Some(ZoomIn)),
            (PianoRoll, "-", true, false, Some(ZoomOut)),
            (Playlist, "0", true, false, Some(ZoomReset)),
            (Playlist, "1", true, false, Some(ZoomFit)),
            (Playlist, "Home", false, false, Some(Home)),
            (PianoRoll, "End", false, false, Some(End)),
            (Playlist, "PgUp", false, false, Some(PageBack)),
            (Playlist, "PgDn", false, false, Some(PageForward)),
            (Rack, "Home", false, false, None),
            // Plain digits still switch views; Ctrl+1 is "fit".
            (Playlist, "1", false, false, Some(ShowRack)),
            (Playlist, "3", false, false, Some(ShowPlaylist)),
            // Globals keep working.
            (Playlist, "s", true, false, Some(Save)),
            (Playlist, "s", true, true, Some(SaveAs)),
            (PianoRoll, "z", true, false, Some(Undo)),
            (PianoRoll, "z", true, true, Some(Redo)),
            (Rack, "r", true, false, Some(Record)),
            // Playlist-only item keys.
            (Playlist, "s", false, false, Some(Split)),
            (Playlist, "g", false, false, Some(SplitGrid)),
            (PianoRoll, "s", false, false, None),
            // Edit cursor keys (playlist).
            (Playlist, "Left", false, false, Some(CursorBack)),
            (Playlist, "Right", false, false, Some(CursorForward)),
            (Playlist, "Left", true, false, Some(CursorBarBack)),
            (Playlist, "Right", true, false, Some(CursorBarForward)),
            (PianoRoll, "Left", false, false, None),
            // F9 toggles the mixer from every editor (no other F9 binding exists).
            (Rack, "F9", false, false, Some(ToggleMixer)),
            (Playlist, "F9", false, false, Some(ToggleMixer)),
            (PianoRoll, "F9", false, false, Some(ToggleMixer)),
            (Rack, "Right", false, false, None),
            // F10 toggles the fretboard from every editor.
            (Rack, "F10", false, false, Some(ToggleFretboard)),
            (Playlist, "F10", false, false, Some(ToggleFretboard)),
            (PianoRoll, "F10", false, false, Some(ToggleFretboard)),
        ];
        for (ed, key, ctrl, shift, want) in rows {
            assert_eq!(route(*ed, o, &k(key, *ctrl, *shift)), *want, "{ed:?} {key} ctrl={ctrl} shift={shift}");
        }
    }

    #[test]
    fn text_focus_suppresses_every_daw_shortcut() {
        for ed in [Editor::Playlist, Editor::PianoRoll, Editor::Rack] {
            for (key, ctrl) in [("c", true), ("v", true), ("x", true), ("a", true), ("Space", false), ("Del", false), ("1", false), ("s", true), ("Home", false)] {
                assert_eq!(route(ed, Focus::Text, &k(key, ctrl, false)), None, "{ed:?} {key}");
            }
        }
    }
}
