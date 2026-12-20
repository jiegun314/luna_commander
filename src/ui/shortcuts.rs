use crate::state::actions::AppAction;
use egui::{Key, Modifiers};

/// High-level keyboard actions dispatched to the active pane or search panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    SwitchPane,
    MoveCursor(isize),
    PageUp,
    PageDown,
    Home,
    End,
    ToggleSelectAndAdvance,
    SelectAll,
    EnterSelected,
    GoParent,
    RefreshActive,
    OpenRename,
    App(AppAction),
    OpenSearch,
    CloseSearch,
    SearchMove(isize),
    SearchJump { opposite: bool },
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    OpenFilter,
    EditPath,
    OpenMultiRename,
}

/// Collects keyboard shortcuts before pane widgets consume navigation keys.
///
/// Enforces focus layers:
/// 1. Modal dialog or open menu popup -> block all underlying pane and search shortcuts.
/// 2. Focused text input (`egui_wants_keyboard_input`) -> `Cmd/Ctrl+F` opens/focuses search;
///    `Esc` blurs focus (and closes search if open); block pane shortcuts.
/// 3. Search results list focused -> route `Up`/`Down`/`Enter`/`Shift+Enter`/`Esc` to search
///    and block underlying pane `Tab`/`F5`–`F8`/navigation keys.
/// 4. Active pane file table -> standard dual-pane navigation and file operations.
pub fn collect_shortcuts(
    ctx: &egui::Context,
    modal_open: bool,
    search_open: bool,
    search_results_focused: bool,
) -> Vec<ShortcutAction> {
    if modal_open || egui::Popup::is_any_open(ctx) {
        return Vec::new();
    }

    if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
        return vec![ShortcutAction::OpenSearch];
    }

    if search_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        return vec![ShortcutAction::CloseSearch];
    }

    if ctx.egui_wants_keyboard_input() {
        return Vec::new();
    }

    if search_open && search_results_focused {
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            // Consume Tab so focus does not leak to underlying dual panes.
            let _ = i.consume_key(Modifiers::NONE, Key::Tab);
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                actions.push(ShortcutAction::SearchMove(-1));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                actions.push(ShortcutAction::SearchMove(1));
            }
            if i.consume_key(Modifiers::SHIFT, Key::Enter) {
                actions.push(ShortcutAction::SearchJump { opposite: true });
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                actions.push(ShortcutAction::SearchJump { opposite: false });
            }
        });
        return actions;
    }

    let mut actions = Vec::new();
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Tab) {
            actions.push(ShortcutAction::SwitchPane);
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            actions.push(ShortcutAction::MoveCursor(-1));
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            actions.push(ShortcutAction::MoveCursor(1));
        }
        if i.consume_key(Modifiers::NONE, Key::PageUp) {
            actions.push(ShortcutAction::PageUp);
        }
        if i.consume_key(Modifiers::NONE, Key::PageDown) {
            actions.push(ShortcutAction::PageDown);
        }
        if i.consume_key(Modifiers::NONE, Key::Home) {
            actions.push(ShortcutAction::Home);
        }
        if i.consume_key(Modifiers::NONE, Key::End) {
            actions.push(ShortcutAction::End);
        }
        if i.consume_key(Modifiers::NONE, Key::Space) || i.consume_key(Modifiers::NONE, Key::Insert)
        {
            actions.push(ShortcutAction::ToggleSelectAndAdvance);
        }
        if i.consume_key(Modifiers::COMMAND, Key::A) {
            actions.push(ShortcutAction::SelectAll);
        }
        if i.consume_key(Modifiers::NONE, Key::Enter) {
            actions.push(ShortcutAction::EnterSelected);
        }
        if i.consume_key(Modifiers::NONE, Key::Backspace) {
            actions.push(ShortcutAction::GoParent);
        }
        if i.consume_key(Modifiers::COMMAND, Key::R) {
            actions.push(ShortcutAction::RefreshActive);
        }
        if i.consume_key(Modifiers::COMMAND, Key::T) {
            actions.push(ShortcutAction::NewTab);
        }
        if i.consume_key(Modifiers::COMMAND, Key::W) {
            actions.push(ShortcutAction::CloseTab);
        }
        if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab) {
            actions.push(ShortcutAction::PrevTab);
        } else if i.consume_key(Modifiers::COMMAND, Key::Tab) {
            actions.push(ShortcutAction::NextTab);
        }
        if i.consume_key(Modifiers::COMMAND, Key::G) || i.consume_key(Modifiers::NONE, Key::Slash) {
            actions.push(ShortcutAction::OpenFilter);
        }
        if i.consume_key(Modifiers::COMMAND, Key::L) {
            actions.push(ShortcutAction::EditPath);
        }
        if i.consume_key(Modifiers::NONE, Key::F3) || i.consume_key(Modifiers::CTRL, Key::Q) {
            actions.push(ShortcutAction::App(AppAction::QuickView));
        }
        if i.consume_key(Modifiers::NONE, Key::F4) {
            actions.push(ShortcutAction::App(AppAction::OpenExternal));
        }
        if i.consume_key(Modifiers::COMMAND, Key::M) {
            actions.push(ShortcutAction::OpenMultiRename);
        }
        if i.consume_key(Modifiers::NONE, Key::F5) {
            actions.push(ShortcutAction::App(AppAction::CopyOrExtract));
        }
        if i.consume_key(Modifiers::NONE, Key::F6) {
            actions.push(ShortcutAction::App(AppAction::Move));
        }
        if i.consume_key(Modifiers::NONE, Key::F7) {
            actions.push(ShortcutAction::App(AppAction::CreateDir));
        }
        if i.consume_key(Modifiers::NONE, Key::F2) || i.consume_key(Modifiers::SHIFT, Key::F6) {
            actions.push(ShortcutAction::OpenRename);
        }
        if i.consume_key(Modifiers::NONE, Key::F8) || i.consume_key(Modifiers::NONE, Key::Delete) {
            actions.push(ShortcutAction::App(AppAction::TrashDelete));
        }
        if i.consume_key(Modifiers::SHIFT, Key::Delete) {
            actions.push(ShortcutAction::App(AppAction::PermanentDelete));
        }
        if i.consume_key(Modifiers::SHIFT, Key::F4) {
            actions.push(ShortcutAction::App(AppAction::CreateFile));
        }
        if i.consume_key(Modifiers::COMMAND, Key::C) {
            actions.push(ShortcutAction::App(AppAction::ClipboardCopyFiles));
        }
        if i.consume_key(Modifiers::COMMAND, Key::X) {
            actions.push(ShortcutAction::App(AppAction::ClipboardCutFiles));
        }
        if i.consume_key(Modifiers::COMMAND, Key::V) {
            actions.push(ShortcutAction::App(AppAction::ClipboardPasteFiles));
        }
        if i.consume_key(Modifiers::NONE, Key::F9) {
            actions.push(ShortcutAction::App(AppAction::OpenTerminal));
        }
        if i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
            actions.push(ShortcutAction::App(AppAction::HistoryBack));
        }
        if i.consume_key(Modifiers::ALT, Key::ArrowRight) {
            actions.push(ShortcutAction::App(AppAction::HistoryForward));
        }
        if i.consume_key(Modifiers::COMMAND, Key::D) {
            actions.push(ShortcutAction::App(AppAction::OpenHotlist));
        }
        if i.consume_key(Modifiers::ALT, Key::Enter) {
            actions.push(ShortcutAction::App(AppAction::OpenProperties));
        }
        if i.consume_key(Modifiers::ALT, Key::F5) {
            actions.push(ShortcutAction::App(AppAction::CreateArchive));
        }
    });

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_press_input(key: Key) -> egui::RawInput {
        egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn collect_shortcuts_blocks_pane_keys_when_modal_open_or_search_focused() {
        let ctx = egui::Context::default();
        for key in [Key::Tab, Key::Space, Key::Backspace, Key::F5, Key::F6, Key::F8] {
            let mut out = ctx.run_ui(key_press_input(key), |ui| {
                let modal_actions = collect_shortcuts(ui.ctx(), true, false, false);
                assert!(modal_actions.is_empty(), "modal should block {key:?}");

                let search_actions = collect_shortcuts(ui.ctx(), false, true, true);
                assert!(
                    search_actions.is_empty(),
                    "focused search results should block {key:?}"
                );
            });
            out.textures_delta.clear();
        }

        // Without modal or search focus, Tab switches panes normally
        let mut out = ctx.run_ui(key_press_input(Key::Tab), |ui| {
            let actions = collect_shortcuts(ui.ctx(), false, false, false);
            assert_eq!(actions, vec![ShortcutAction::SwitchPane]);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn collect_shortcuts_closes_search_on_esc_regardless_of_results_focus() {
        let ctx = egui::Context::default();
        for results_focused in [false, true] {
            let mut out = ctx.run_ui(key_press_input(Key::Escape), |ui| {
                let actions = collect_shortcuts(ui.ctx(), false, true, results_focused);
                assert_eq!(actions, vec![ShortcutAction::CloseSearch]);
            });
            out.textures_delta.clear();
        }
    }
}
