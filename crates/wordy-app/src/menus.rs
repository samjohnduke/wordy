//! The Mac menu bar. macOS greys out a command that nothing in the front
//! window can carry out.

use gpui_kit::component::input;
use gpui_kit::*;

use crate::app::{
    CloseTab, ExportBook, Find, FindNext, FindPrev, FocusSidebar, Minimize, NewItem, NewProject, NextDocument, NextTab,
    OpenProjectFolder, PrevDocument, PrevTab, QuickOpen, Quit, Replace, Save, SearchProject, ShowHome, ShowSettings,
    ShowShortcuts, SpaceManuscript, SpaceNotes, SpaceWorld, ToggleFocusMode, ToggleReference, ToggleSpellcheck,
    ToggleTheme, ToggleTypewriter, Zoom,
};

gpui_kit::actions!(wordy, [Hide, HideOthers, ShowAll]);

/// Call once the key bindings are registered: the menus show them.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.set_global(ForReading(false));
    cx.set_menus(menus(false));
}

/// Whether the menus are the ones for a project shared to read.
struct ForReading(bool);

impl Global for ForReading {}

/// Fit the menus to the project in front.
pub fn show_for(read_only: bool, cx: &mut App) {
    if cx.try_global::<ForReading>().is_some_and(|shown| shown.0 != read_only) {
        cx.set_global(ForReading(read_only));
        cx.set_menus(menus(read_only));
    }
}

fn menus(read_only: bool) -> Vec<Menu> {
    let line = MenuItem::separator;
    vec![
        Menu::new("Wordy").items([
            MenuItem::action("Settings…", ShowSettings),
            line(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            line(),
            MenuItem::action("Hide Wordy", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            line(),
            MenuItem::action("Quit Wordy", Quit),
        ]),
        // The app takes this one when no window does, so macOS never greys it out.
        Menu::new("File").items(
            (!read_only)
                .then(|| MenuItem::action("New Chapter or Page", NewItem))
                .into_iter()
                .chain([
                    MenuItem::action("New Project…", NewProject),
                    MenuItem::action("Open Project…", OpenProjectFolder),
                    line(),
                    MenuItem::action("Close Tab", CloseTab),
                    MenuItem::action("Save", Save),
                    line(),
                    MenuItem::action("Export Book…", ExportBook),
                ]),
        ),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
            line(),
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            line(),
            MenuItem::action("Find…", Find),
            MenuItem::action("Find and Replace…", Replace),
            MenuItem::action("Find Next", FindNext),
            MenuItem::action("Find Previous", FindPrev),
            MenuItem::action("Search Project…", SearchProject),
            line(),
            MenuItem::action("Check Spelling While Typing", ToggleSpellcheck),
        ]),
        Menu::new("View").items([
            MenuItem::action("Reference Pane", ToggleReference),
            MenuItem::action("Focus Mode", ToggleFocusMode),
            MenuItem::action("Typewriter Scrolling", ToggleTypewriter),
            line(),
            MenuItem::action("Switch Light or Dark", ToggleTheme),
        ]),
        Menu::new("Go").items([
            MenuItem::action("Home", ShowHome),
            MenuItem::action("Manuscript", SpaceManuscript),
            MenuItem::action("World", SpaceWorld),
            MenuItem::action("Notes", SpaceNotes),
            line(),
            MenuItem::action("Next Document", NextDocument),
            MenuItem::action("Previous Document", PrevDocument),
            line(),
            MenuItem::action("Sidebar", FocusSidebar),
            MenuItem::action("Quick Open…", QuickOpen),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            line(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PrevTab),
        ]),
        Menu::new("Help").items([MenuItem::action("Keyboard Shortcuts", ShowShortcuts)]),
    ]
}

/// The Edit menu sends the text-field commands. `page` holds a prose editor,
/// which has its own, so pass them on.
pub fn edit_commands<E: InteractiveElement>(page: E, read_only: bool) -> E {
    let page = page
        .on_action(|_: &input::Copy, window, cx| window.dispatch_action(Box::new(wordy_editor::Copy), cx))
        .on_action(|_: &input::SelectAll, window, cx| window.dispatch_action(Box::new(wordy_editor::SelectAll), cx));
    if read_only {
        return page;
    }
    page.on_action(|_: &input::Undo, window, cx| window.dispatch_action(Box::new(wordy_editor::Undo), cx))
        .on_action(|_: &input::Redo, window, cx| window.dispatch_action(Box::new(wordy_editor::Redo), cx))
        .on_action(|_: &input::Cut, window, cx| window.dispatch_action(Box::new(wordy_editor::Cut), cx))
        .on_action(|_: &input::Paste, window, cx| window.dispatch_action(Box::new(wordy_editor::Paste), cx))
}

#[cfg(test)]
mod tests {
    use super::{menus, MenuItem, NewItem};

    #[test]
    fn menus_follow_the_mac_order_and_list_each_command_once() {
        let menus = menus(false);
        let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(names, ["Wordy", "File", "Edit", "View", "Go", "Window", "Help"]);

        let mut commands: Vec<&str> = menus
            .iter()
            .flat_map(|m| &m.items)
            .filter_map(|i| match i {
                MenuItem::Action { action, .. } => Some(action.name()),
                _ => None,
            })
            .collect();
        let listed = commands.len();
        commands.sort();
        commands.dedup();
        assert_eq!(commands.len(), listed);
    }

    #[test]
    fn a_project_shared_to_read_offers_nothing_new_to_write() {
        let has_new = |read_only| {
            let menus = menus(read_only);
            let mut items = menus.iter().flat_map(|m| &m.items);
            items.any(|i| matches!(i, MenuItem::Action { action, .. } if action.partial_eq(&NewItem)))
        };
        assert!(has_new(false));
        assert!(!has_new(true));
    }
}
