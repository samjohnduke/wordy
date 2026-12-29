//! Which project the app starts with, and the window that stands in for it
//! when it will not open.

use std::path::{Path, PathBuf};

use anyhow::Result;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, StyledExt as _, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::storage;

use crate::app;
use crate::lock::InUse;
use crate::projects::{self, Opened};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Startup {
    Open(PathBuf),
    Create { dir: PathBuf, name: String },
}

impl Startup {
    /// The folder given on the command line (`wordy <dir>`, created if it
    /// does not exist yet), else the project opened last on this machine
    /// (`recent`, from prefs), else the project under `root` whose file was
    /// written most recently, else a new "My Novel".
    pub fn choose(arg: Option<PathBuf>, recent: &[PathBuf], root: &Path) -> Self {
        if let Some(dir) = arg {
            if holds_project(&dir) {
                return Self::Open(dir);
            }
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("My Novel");
            let name = name.to_string();
            return Self::Create { dir, name };
        }
        // A folder that was moved or deleted since is skipped, not an error.
        let last = recent.iter().find(|d| holds_project(d)).cloned();
        match last.or_else(|| storage::most_recent_project(root)) {
            Some(dir) => Self::Open(dir),
            None => Self::Create {
                dir: root.join("My Novel"),
                name: "My Novel".into(),
            },
        }
    }

    pub fn open(&self) -> Result<Opened> {
        match self {
            Self::Open(dir) => {
                tracing::info!("opening {}", dir.display());
                projects::open(dir)
            }
            Self::Create { dir, name } => {
                tracing::info!("creating {}", dir.display());
                projects::create(dir, name)
            }
        }
    }

    fn dir(&self) -> &Path {
        match self {
            Self::Open(dir) | Self::Create { dir, .. } => dir,
        }
    }

    fn explain(&self, error: &anyhow::Error) -> Explanation {
        match self {
            Self::Open(dir) if error.is::<InUse>() => Explanation {
                title: format!("“{}” is already open", projects::project_name(dir)),
                body: "Another copy of Wordy has it open. Close it there, then try again.".into(),
                backups: None,
                details: None,
            },
            Self::Open(dir) => Explanation {
                title: format!("“{}” could not be opened", projects::project_name(dir)),
                body: "Its files may be damaged, or on a disk that is not connected. Nothing has been deleted.".into(),
                backups: (!storage::backups(dir).is_empty()).then(|| {
                    format!(
                        "Wordy’s automatic backups of it are in {}",
                        dir.join(storage::BACKUP_DIR).display()
                    )
                }),
                details: Some(format!("{error:#}")),
            },
            Self::Create { dir, name } => Explanation {
                title: format!("“{name}” could not be created"),
                body: format!("Check that you can save files in {}", dir.display()),
                backups: None,
                details: Some(format!("{error:#}")),
            },
        }
    }
}

/// A project whose main file is missing can still be opened from a backup.
fn holds_project(dir: &Path) -> bool {
    storage::snapshot_path(dir).exists() || !storage::backups(dir).is_empty()
}

#[derive(Debug, PartialEq, Eq)]
struct Explanation {
    title: String,
    body: String,
    backups: Option<String>,
    details: Option<String>,
}

pub struct ProblemWindow {
    startup: Startup,
    error: anyhow::Error,
}

impl ProblemWindow {
    pub fn show(startup: Startup, error: anyhow::Error, cx: &mut App) -> Result<()> {
        tracing::error!("could not open a project: {error:#}");
        let bounds = Bounds::centered(None, size(px(600.), px(360.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(300.))),
            app_id: Some(app::APP_ID.into()),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| Self { startup, error }))?;
        cx.activate(true);
        Ok(())
    }

    /// Replace this window with the project's own, or say what went wrong.
    fn open(&mut self, startup: Startup, project: Result<Opened>, window: &mut Window, cx: &mut Context<Self>) {
        match project.and_then(|p| app::open_first_window(p, None, cx)) {
            Ok(()) => window.remove_window(),
            Err(e) => {
                tracing::error!("could not open a project: {e:#}");
                if holds_project(startup.dir()) {
                    self.startup = startup;
                }
                self.error = e;
                cx.notify();
            }
        }
    }

    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let startup = self.startup.clone();
        let project = startup.open();
        self.open(startup, project, window, cx);
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(dir) = paths.into_iter().next() {
                        let project = projects::open_or_create_in(&dir);
                        this.open(Startup::Open(dir), project, window, cx);
                    }
                }
                Ok(Err(e)) => {
                    this.error = e.context("Could not open a folder dialog");
                    cx.notify();
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn render_other_projects(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let failed = self.startup.dir().to_path_buf();
        Button::new("problem-other")
            .label("Open another project")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, cx| {
                for known in projects::known_projects(cx) {
                    if known.dir == failed {
                        continue;
                    }
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(known.name).on_click(move |_, window, cx| {
                        let startup = Startup::Open(known.dir.clone());
                        let project = startup.open();
                        this.update(cx, |t, cx| t.open(startup, project, window, cx)).ok();
                    }));
                }
                let this = this.clone();
                menu.item(PopupMenuItem::new("Open a folder…").on_click(move |_, window, cx| {
                    this.update(cx, |t, cx| t.pick_folder(window, cx)).ok();
                }))
            })
    }
}

impl Render for ProblemWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Explanation {
            title,
            body,
            backups,
            details,
        } = self.startup.explain(&self.error);
        let dir = self.startup.dir().to_path_buf();
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(div().px_2().text_sm().child("Wordy")))
            .child(
                v_flex()
                    .id("problem")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .gap_3()
                    .child(div().text_lg().font_semibold().child(title))
                    .child(div().text_sm().child(body))
                    .children(backups.map(|b| div().text_sm().child(b)))
                    .children(details.map(|d| div().text_xs().text_color(muted).child(d))),
            )
            .child(
                h_flex()
                    .p_6()
                    .gap_2()
                    .child(
                        Button::new("problem-retry")
                            .primary()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, window, cx| this.try_again(window, cx))),
                    )
                    .child(self.render_other_projects(cx))
                    .when(dir.exists(), |d| {
                        d.child(
                            Button::new("problem-reveal")
                                .label(SHOW_IN_FILE_MANAGER)
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                    }),
            )
    }
}

const SHOW_IN_FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in File Explorer"
} else {
    "Show in file manager"
};

#[cfg(test)]
mod tests {
    use super::{Explanation, InUse, Startup};
    use std::path::{Path, PathBuf};
    use wordy_doc::{storage, Project};

    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.push((path.clone(), Vec::new()));
                out.extend(files(&path));
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn starts_with_the_argument_then_recent_then_newest_then_a_new_one() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Wordy");
        let new = Startup::Create {
            dir: root.join("My Novel"),
            name: "My Novel".into(),
        };
        let gone = tmp.path().join("Gone");
        assert_eq!(Startup::choose(None, std::slice::from_ref(&gone), &root), new);

        let newest = root.join("Newest");
        Project::create(&newest, "Newest").unwrap();
        assert_eq!(Startup::choose(None, &[], &root), Startup::Open(newest));

        let last = tmp.path().join("Last");
        Project::create(&last, "Last").unwrap();
        assert_eq!(
            Startup::choose(None, &[gone.clone(), last.clone()], &root),
            Startup::Open(last.clone())
        );
        assert_eq!(
            Startup::choose(Some(last.clone()), &[], &root),
            Startup::Open(last.clone())
        );
        assert_eq!(
            Startup::choose(Some(gone.clone()), &[last], &root),
            Startup::Create {
                dir: gone,
                name: "Gone".into()
            }
        );
    }

    #[test]
    fn a_damaged_project_is_explained_and_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Draft");
        drop(Project::create(&dir, "Draft").unwrap());
        std::fs::write(storage::snapshot_path(&dir), b"damaged").unwrap();
        let startup = Startup::choose(None, std::slice::from_ref(&dir), tmp.path());
        assert_eq!(startup, Startup::Open(dir.clone()));

        let before = files(&dir);
        let error = startup.open().err().unwrap();
        let Explanation { title, backups, .. } = startup.explain(&error);
        assert_eq!(title, "“Draft” could not be opened");
        assert_eq!(backups, None);
        assert_eq!(files(&dir), before);

        std::fs::write(dir.join(storage::BACKUP_DIR).join("project-1.loro"), b"also damaged").unwrap();
        let before = files(&dir);
        let error = startup.open().err().unwrap();
        let backups = startup.explain(&error).backups.unwrap();
        assert!(
            backups.contains(&dir.join("snapshots").display().to_string()),
            "{backups}"
        );
        assert_eq!(files(&dir), before);
    }

    #[test]
    fn a_project_in_use_is_not_called_damaged() {
        let startup = Startup::Open("/books/Draft".into());
        let explanation = startup.explain(&InUse.into());
        assert_eq!(explanation.title, "“Draft” is already open");
        assert_eq!(explanation.details, None);
    }

    #[test]
    fn a_project_with_only_backups_left_still_opens() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Draft");
        drop(Project::create(&dir, "Draft").unwrap());
        storage::backup(&dir).unwrap();
        std::fs::remove_file(storage::snapshot_path(&dir)).unwrap();
        let startup = Startup::choose(Some(dir.clone()), &[], tmp.path());
        assert_eq!(startup, Startup::Open(dir));
        assert!(startup.open().unwrap().project.recovered_from().is_some());
    }
}
