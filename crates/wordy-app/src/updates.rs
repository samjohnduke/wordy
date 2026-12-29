//! Keeping the app itself up to date: when to look for a new version, what to
//! say about it and restarting into it. `wordy-update` does the work.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use futures::channel::oneshot;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use wordy_update::{current_version, install, Blocked, Feed, Install, Launch, Version};

use crate::prefs::Prefs;
use crate::workspace::Workspace;

pub const DOWNLOAD_PAGE: &str = "https://wordy.samduke.dev/download";
pub const CHANGELOG_PAGE: &str = "https://wordy.samduke.dev/changelog";

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How often to see whether a check is due; a laptop may have slept since.
const WAKE_EVERY: Duration = Duration::from_secs(30 * 60);
/// The window has drawn and taken input by now.
const STARTED_AFTER: Duration = Duration::from_secs(2);
/// Leaves the updater time to notice and exit before its folder goes.
const CLEAN_AFTER: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Downloading(Version),
    Ready(Version),
    Failed(String),
    Blocked(Blocked),
}

impl Status {
    pub fn describe(&self) -> String {
        match self {
            Status::Idle => "No new version is waiting.".into(),
            Status::Checking => "Looking for a new version…".into(),
            Status::UpToDate => "This is the newest version.".into(),
            Status::Downloading(v) => format!("Downloading Wordy {v}. You can keep writing."),
            Status::Ready(v) => format!("Wordy {v} is ready. Your work is saved before it restarts."),
            Status::Failed(why) => format!("That did not work: {why}."),
            Status::Blocked(Blocked::Development) => {
                "This copy was built from source, so it does not update itself.".into()
            }
            Status::Blocked(Blocked::NotMoved) => {
                "Move Wordy to your Applications folder and open it from there to get updates.".into()
            }
            Status::Blocked(Blocked::ReadOnly(folder)) => format!(
                "Wordy cannot change files in {}, so new versions have to be installed by hand.",
                folder.display()
            ),
        }
    }
}

/// What to remember between launches, in `updates.json` beside the prefs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Seconds since 1970.
    checked_at: u64,
    /// A version that did not start here. Not offered again.
    failed: Option<Version>,
}

impl Memory {
    fn path() -> PathBuf {
        wordy_sync::config::config_dir().join("updates.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let result = serde_json::to_vec_pretty(self)
            .map_err(anyhow::Error::from)
            .and_then(|json| {
                std::fs::create_dir_all(wordy_sync::config::config_dir())?;
                wordy_doc::storage::write_atomic(&Self::path(), &json)
            });
        if let Err(e) = result {
            tracing::warn!("save updates.json: {e:#}");
        }
    }

    fn check_due(&self, now: u64) -> bool {
        // A clock that was set back must not put the next check years away.
        now < self.checked_at || now - self.checked_at >= CHECK_EVERY.as_secs()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct Updater {
    install: Option<Install>,
    status: Status,
    busy: bool,
    memory: Memory,
    workspaces: Vec<WeakEntity<Workspace>>,
}

struct GlobalUpdater(Entity<Updater>);

impl Global for GlobalUpdater {}

pub fn updater(cx: &App) -> Entity<Updater> {
    cx.global::<GlobalUpdater>().0.clone()
}

/// The version a restart would install.
pub fn ready(cx: &App) -> Option<Version> {
    match &updater(cx).read(cx).status {
        Status::Ready(v) => Some(v.clone()),
        _ => None,
    }
}

/// Answer the updater's own command lines. `true` when there was one and the
/// app should not open.
pub fn handle_args() -> bool {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(a) if a == install::VERSION_ARG => println!("wordy {}", current_version()),
        Some(a) if a == install::FINISH_ARG => {
            if let Some(app) = args.next() {
                install::finish(app.as_ref());
            }
        }
        _ => return false,
    }
    true
}

/// Set up updating and return what the last update has to say, if anything.
pub fn init(cx: &mut App) -> Option<String> {
    let mut memory = Memory::load();
    let (install, status) = match Install::locate() {
        Ok(install) => (Some(install), Status::Idle),
        Err(blocked) => (None, Status::Blocked(blocked)),
    };
    let launch = install.as_ref().map(Install::launch).unwrap_or(Launch::Normal);
    let notice = match &launch {
        Launch::Normal => None,
        Launch::Updated => Some(format!("Updated to Wordy {}", current_version())),
        Launch::RolledBack { version, reason } => {
            tracing::error!("Wordy {version} was rolled back: {reason}");
            memory.failed = Some(version.clone());
            memory.save();
            Some(format!(
                "Wordy {version} did not start, so you are back on {}",
                current_version()
            ))
        }
    };
    let entity = cx.new(|_| Updater {
        install,
        status,
        busy: false,
        memory,
        workspaces: Vec::new(),
    });
    cx.set_global(GlobalUpdater(entity.clone()));
    entity.update(cx, |this, cx| this.start(launch, cx));
    notice
}

/// Called by each new window, so a restart can save it and it redraws when
/// there is something to say.
pub fn register(cx: &mut Context<Workspace>) -> Subscription {
    let updater = updater(cx);
    let workspace = cx.weak_entity();
    updater.update(cx, |this, _| {
        this.workspaces.retain(|w| w.upgrade().is_some());
        this.workspaces.push(workspace);
    });
    cx.observe(&updater, |_, _, cx| cx.notify())
}

/// Every open window's workspace.
pub fn workspaces(cx: &App) -> Vec<Entity<Workspace>> {
    let workspaces = &updater(cx).read(cx).workspaces;
    workspaces.iter().filter_map(|w| w.upgrade()).collect()
}

pub fn check_now(cx: &mut App) {
    updater(cx).update(cx, |this, cx| this.check(true, cx));
}

/// Save every open project, then quit and come back as the new version. Stays
/// open if anything cannot be saved.
pub fn restart(cx: &mut App) {
    // The click that asks for this is still being handled by a window.
    cx.defer(|cx| {
        let updater = updater(cx);
        let (install, workspaces) = {
            let this = updater.read(cx);
            (this.install.clone(), this.workspaces.clone())
        };
        let Some(install) = install else { return };
        for workspace in workspaces {
            if !workspace.update(cx, |w, cx| w.save_for_restart(cx)).unwrap_or(true) {
                return;
            }
        }
        match install.begin() {
            Ok(()) => {
                // A second click must not start a second updater.
                updater.update(cx, |this, _| this.install = None);
                cx.quit()
            }
            Err(e) => updater.update(cx, |this, cx| this.set(Status::Failed(format!("{e:#}")), cx)),
        }
    });
}

impl Updater {
    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn can_update(&self) -> bool {
        self.install.is_some()
    }

    fn set(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    fn start(&mut self, launch: Launch, cx: &mut Context<Self>) {
        let Some(install) = self.install.clone() else { return };
        cx.spawn(async move |this, cx| {
            let timer = |d| cx.background_executor().timer(d);
            timer(STARTED_AFTER).await;
            install.report_started();
            timer(CLEAN_AFTER).await;
            let kept = (launch == Launch::Normal)
                .then(|| install.prepared())
                .flatten()
                .filter(|v| *v > current_version());
            match kept {
                Some(version) => {
                    this.update(cx, |this, cx| this.set(Status::Ready(version), cx)).ok();
                }
                None => install.clean(),
            }
            loop {
                let checked = this.update(cx, |this, cx| {
                    if !Prefs::global(cx).manual_updates && this.memory.check_due(now()) {
                        this.check(false, cx);
                    }
                });
                if checked.is_err() {
                    return;
                }
                cx.background_executor().timer(WAKE_EVERY).await;
            }
        })
        .detach();
    }

    /// Look for a newer release and get it ready. `asked` checks report
    /// trouble; the daily ones only log it, since being offline is normal.
    fn check(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(install) = self.install.clone() else { return };
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        let before = self.status.clone();
        if asked || !matches!(before, Status::Ready(_)) {
            self.set(Status::Checking, cx);
        }
        let skip = self.memory.failed.clone().filter(|_| !asked);
        cx.spawn(async move |this, cx| {
            let found = blocking(|| Feed::official()?.latest()).await;
            let status = match found {
                Err(e) => Err(e),
                Ok(latest) => {
                    this.update(cx, |this, _| {
                        this.memory.checked_at = now();
                        this.memory.save();
                    })
                    .ok();
                    match latest.newer_than(&current_version()).cloned() {
                        None => Ok(Status::UpToDate),
                        Some(_) if skip.as_ref() == Some(&latest.version) => Ok(Status::Idle),
                        Some(asset) => {
                            let version = latest.version.clone();
                            if before != Status::Ready(version.clone()) {
                                this.update(cx, |this, cx| this.set(Status::Downloading(version), cx))
                                    .ok();
                            }
                            blocking(move || {
                                let version = latest.version;
                                install.prepare(&version, |to| Feed::official()?.download(&version, &asset, to))?;
                                Ok(Status::Ready(version))
                            })
                            .await
                        }
                    }
                }
            };
            this.update(cx, |this, cx| {
                let status = status.unwrap_or_else(|e| {
                    tracing::warn!("update: {e:#}");
                    match before {
                        Status::Ready(_) if this.install.as_ref().and_then(Install::prepared).is_some() => before,
                        _ if asked => Status::Failed(e.to_string()),
                        _ => Status::Idle,
                    }
                });
                this.busy = false;
                this.set(status, cx);
            })
            .ok();
        })
        .detach();
    }
}

/// Run `work` on a thread of its own: a download may take many minutes, and
/// the executor's few threads also index and export.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.await?
}

#[cfg(test)]
mod tests {
    use super::{Memory, Version, CHECK_EVERY};

    #[test]
    fn checks_once_a_day() {
        let day = CHECK_EVERY.as_secs();
        let memory = Memory {
            checked_at: 10 * day,
            failed: None,
        };
        assert!(!memory.check_due(10 * day + 60));
        assert!(memory.check_due(11 * day));
        assert!(memory.check_due(9 * day), "the clock was set back");
        assert!(Memory::default().check_due(10 * day));
    }

    #[test]
    fn memory_survives_unknown_and_missing_fields() {
        let memory: Memory = serde_json::from_str(r#"{"failed":"0.2.0","later":1}"#).unwrap();
        assert_eq!(memory.failed, Some(Version::new(0, 2, 0)));
        assert_eq!(memory.checked_at, 0);
    }
}
