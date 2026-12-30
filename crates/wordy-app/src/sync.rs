//! Sync glue: owns the sync settings and the cloud account, and runs this
//! project's cloud room (one thread holding the websocket). Whatever comes
//! back is applied on the UI thread, so Loro events reach the editors.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use futures::StreamExt as _;
use gpui_kit::*;
use wordy_doc::{storage, Project};
use wordy_sync::cloud::state::note_in_room;
use wordy_sync::cloud::{self, CloudAccount, CloudState, DeviceLink, Inbox, RoomEvent, RoomHandle, RoomOptions};
use wordy_sync::loro::{ExportMode, VersionVector};
use wordy_sync::SyncConfig;

use crate::app::SharedProject;

/// Edits from the cloud wait for this long a pause in typing before they land.
const REMOTE_IDLE: Duration = Duration::from_millis(1200);
/// Past either of these the room's log is folded into a fresh snapshot.
const COMPACT_COUNT: u64 = 500;
const COMPACT_BYTES: u64 = 4 * 1024 * 1024;

pub enum SyncEvent {
    /// Edits from the cloud are waiting and the user has paused: the
    /// workspace calls `apply_cloud` so it can keep the carets in place.
    RemoteReady,
    /// Words arrived from the cloud; they are already in the dictionary file.
    CloudWords,
    /// Files under `assets/` came down from the cloud. These had changed here
    /// too, so our version was kept: its old path and the new one.
    CloudAssets { kept: Vec<(String, String)> },
}

/// Where this project's cloud sync stands, for the Account card and the
/// status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudSyncStatus {
    /// Not turned on for this project (or no account).
    Off,
    Connecting,
    Live {
        /// Devices in the room, this one included.
        devices: usize,
        /// Something is still on its way up or down.
        pending: bool,
        /// Shared with this account as a reader: edits stay local.
        read_only: bool,
        /// Changes came down that can't be applied here.
        stuck: bool,
    },
    /// The socket is down; the room keeps retrying.
    Offline(String),
    /// Given up: the server refused the project.
    Failed(String),
}

struct Push {
    id: u64,
    /// The version it brings the room up to, given those before it.
    vv: VersionVector,
    len: usize,
    snapshot: bool,
    acked: bool,
}

/// This project's live connection to its room.
struct CloudSync {
    room: RoomHandle,
    state: CloudState,
    dir: PathBuf,
    /// Pushes awaiting their ack, oldest first.
    in_flight: VecDeque<Push>,
    inbox: Inbox,
    connected: bool,
    synced: bool,
    log_count: u64,
    log_bytes: u64,
    /// Size of the last snapshot we uploaded (0 if none this session).
    base_bytes: u64,
    presence: Vec<String>,
    error: Option<String>,
    /// A fatal disconnect: the thread has given up.
    stopped: bool,
}

impl CloudSync {
    fn save_state(&mut self) {
        if let Some(seq) = self.inbox.cursor() {
            self.state.last_seq = seq;
            self.state.replayed |= self.synced;
        }
        if let Err(e) = self.state.save(&self.dir) {
            tracing::error!("save cloud state: {e:#}");
        }
    }

    fn status(&self) -> CloudSyncStatus {
        if self.stopped {
            return CloudSyncStatus::Failed(self.error.clone().unwrap_or_default());
        }
        if !self.connected {
            return match &self.error {
                Some(e) => CloudSyncStatus::Offline(e.clone()),
                None => CloudSyncStatus::Connecting,
            };
        }
        if !self.synced {
            return CloudSyncStatus::Connecting;
        }
        CloudSyncStatus::Live {
            devices: self.presence.len().max(1),
            pending: !self.in_flight.is_empty() || !self.inbox.settled(),
            read_only: !self.writer(),
            stuck: self.inbox.stuck(),
        }
    }

    /// Readers pull but never push; the room would close on them.
    fn writer(&self) -> bool {
        !self.state.read_only()
    }
}

/// Where the cloud account link stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudStatus {
    Idle,
    /// Asking the server for a code.
    Starting,
    /// Code issued; waiting for the user to approve it in the browser.
    Waiting {
        user_code: String,
        verify_url: String,
    },
    /// Talking to the server (refresh, unlink, remove).
    Busy(String),
    Failed(String),
}

/// What a background cloud job sends back.
enum CloudMsg {
    Code(DeviceLink),
    Linked(Result<CloudAccount>),
    Account(Result<cloud::Account>, bool),
    Projects(Result<Vec<cloud::RemoteProject>>),
    /// A copy of a server project landed in the folder (or failed).
    Fetched(String, Result<PathBuf>),
    Unlinked(Result<()>),
    Removed(Result<()>),
    Room(RoomEvent),
}

pub struct SyncManager {
    project: SharedProject,
    pub config: SyncConfig,
    pub cloud_status: CloudStatus,
    /// Linked machines as of the last refresh.
    pub cloud_devices: Vec<cloud::Device>,
    /// Projects the account can reach, as of the last refresh.
    pub cloud_projects: Vec<cloud::RemoteProject>,
    /// Ids of the projects this machine already has a folder for.
    pub local_ids: Vec<String>,
    cloud_cancel: Option<Arc<AtomicBool>>,
    /// The project room, while cloud sync is on for this project.
    cloud: Option<CloudSync>,
    /// `cloud.json` says this project syncs (kept across unlink/relink).
    cloud_enabled: bool,
    /// Whether it should sync is not known; see `CloudState::damaged`.
    cloud_damaged: bool,
    /// When the user last typed, for the idle gap before remote edits land.
    last_edit: Option<Instant>,
    apply_scheduled: bool,
    apply_task: Option<Task<()>>,
    _tasks: Vec<Task<()>>,
}

impl SyncManager {
    pub fn new(project: SharedProject, cx: &mut Context<Self>) -> Self {
        let config = SyncConfig::load();
        let state = project.dir().map(|d| CloudState::load(d)).unwrap_or_default();
        project.set_read_only(state.read_only());
        let mut m = Self {
            project,
            config,
            cloud_status: CloudStatus::Idle,
            cloud_devices: Vec::new(),
            cloud_projects: Vec::new(),
            local_ids: Vec::new(),
            cloud_cancel: None,
            cloud: None,
            cloud_enabled: state.enabled,
            cloud_damaged: state.damaged,
            last_edit: None,
            apply_scheduled: false,
            apply_task: None,
            _tasks: Vec::new(),
        };
        if m.config.cloud.is_some() {
            m.refresh_cloud(true, cx);
            m.start_room(cx);
        }
        m
    }

    /// Rename this machine; the name goes to the server on the next link.
    pub fn set_device_name(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() || name == self.config.device_name {
            return;
        }
        self.config.device_name = name.to_string();
        self.save_config();
        cx.notify();
    }

    fn save_config(&self) {
        if let Err(e) = self.config.save() {
            tracing::error!("save sync config: {e:#}");
        }
    }
}

/// Cloud account: linking, refreshing and unlinking. The HTTP calls block,
/// so each runs on its own thread and reports back through a channel.
impl SyncManager {
    pub fn cloud_busy(&self) -> bool {
        matches!(
            self.cloud_status,
            CloudStatus::Starting | CloudStatus::Waiting { .. } | CloudStatus::Busy(_)
        )
    }

    pub fn set_cloud_server(&mut self, url: &str, cx: &mut Context<Self>) {
        let url = url.trim().trim_end_matches('/');
        if url == self.config.cloud_server || self.config.cloud.is_some() {
            return;
        }
        self.config.cloud_server = url.to_string();
        self.save_config();
        cx.notify();
    }

    fn cloud_client(&self) -> cloud::Client {
        cloud::Client::new(&self.config.cloud_server())
    }

    /// Run `job` on a thread; its messages arrive in `handle_cloud_msg`.
    fn spawn_cloud(&mut self, cx: &mut Context<Self>, job: impl FnOnce(&dyn Fn(CloudMsg)) + Send + 'static) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<CloudMsg>();
        std::thread::Builder::new()
            .name("wordy-cloud".into())
            .spawn(move || {
                let send = |m: CloudMsg| {
                    let _ = tx.unbounded_send(m);
                };
                job(&send);
            })
            .expect("spawn cloud thread");
        self._tasks.push(cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                if this.update(cx, |m, cx| m.handle_cloud_msg(msg, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Start the device-code flow: the browser opens at the approval page
    /// once the server hands out a code.
    pub fn link_cloud(&mut self, cx: &mut Context<Self>) {
        if self.cloud_busy() || self.config.cloud.is_some() {
            return;
        }
        let keep = Arc::new(AtomicBool::new(true));
        self.cloud_cancel = Some(keep.clone());
        self.cloud_status = CloudStatus::Starting;
        cx.notify();
        let client = self.cloud_client();
        let name = self.config.device_name.clone();
        let version = env!("CARGO_PKG_VERSION").to_string();
        self.spawn_cloud(cx, move |send| {
            let result = client.link(
                &name,
                &version,
                |link| send(CloudMsg::Code(link.clone())),
                || keep.load(Ordering::Relaxed),
            );
            send(CloudMsg::Linked(result));
        });
    }

    pub fn cancel_link(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.cloud_cancel.take() {
            flag.store(false, Ordering::Relaxed);
        }
        if matches!(self.cloud_status, CloudStatus::Starting | CloudStatus::Waiting { .. }) {
            self.cloud_status = CloudStatus::Idle;
            cx.notify();
        }
    }

    /// Re-open the approval page (the user closed the tab).
    pub fn open_verify_url(&self, cx: &mut Context<Self>) {
        if let CloudStatus::Waiting { verify_url, .. } = &self.cloud_status {
            cx.open_url(verify_url);
        }
    }

    /// Fetch who we are and the linked machines. `quiet` swallows network
    /// errors (used at launch and when the Account page opens, when being
    /// offline is normal).
    pub fn refresh_cloud(&mut self, quiet: bool, cx: &mut Context<Self>) {
        let Some(acct) = self.config.cloud.clone() else { return };
        if self.cloud_busy() {
            return;
        }
        if !quiet {
            self.cloud_status = CloudStatus::Busy("Checking the account…".into());
            cx.notify();
        }
        self.local_ids = self.local_project_ids();
        let client = self.cloud_client();
        self.spawn_cloud(cx, move |send| {
            send(CloudMsg::Account(client.account(&acct.token), quiet));
            send(CloudMsg::Projects(client.list_projects(&acct.token)));
        });
    }

    /// The ids of every project folder under the projects root, plus the
    /// open project (which may live elsewhere).
    fn local_project_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = storage::list_projects(&storage::projects_root())
            .iter()
            .filter_map(|d| storage::mirrored_id(d))
            .collect();
        let own = self.project.project.id();
        if !own.is_empty() && !ids.contains(&own) {
            ids.push(own);
        }
        ids
    }

    /// Download a copy of a server project into the projects folder and
    /// open it in a new window. Its cloud sync is on from the start.
    pub fn fetch_cloud_project(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        let Some(acct) = self.config.cloud.clone() else { return };
        if self.cloud_busy() {
            return;
        }
        let root = storage::projects_root();
        if let Err(e) = std::fs::create_dir_all(&root) {
            self.cloud_status = CloudStatus::Failed(format!("Could not create {}: {e}", root.display()));
            cx.notify();
            return;
        }
        let dir = storage::free_project_dir(&root, name);
        self.cloud_status = CloudStatus::Busy(format!("Downloading “{name}” to {}…", dir.display()));
        cx.notify();
        let server = self.config.cloud_server();
        let id = id.to_string();
        let name = name.to_string();
        self.spawn_cloud(cx, move |send| {
            let result = cloud::fetch_project(&server, &acct.token, &id, &name, &dir).map(|()| dir);
            send(CloudMsg::Fetched(id, result));
        });
    }

    /// Forget the account here and end the session on the server. The local
    /// side always succeeds; a server failure is only reported.
    pub fn unlink_cloud(&mut self, cx: &mut Context<Self>) {
        let Some(acct) = self.config.cloud.take() else { return };
        self.cloud = None;
        self.cloud_devices.clear();
        self.cloud_projects.clear();
        self.save_config();
        self.cloud_status = CloudStatus::Busy("Unlinking…".into());
        cx.notify();
        let client = self.cloud_client();
        self.spawn_cloud(cx, move |send| send(CloudMsg::Unlinked(client.unlink(&acct.token))));
    }

    /// Remove another linked machine.
    pub fn remove_cloud_device(&mut self, device_id: &str, cx: &mut Context<Self>) {
        let Some(acct) = self.config.cloud.clone() else { return };
        if self.cloud_busy() {
            return;
        }
        self.cloud_status = CloudStatus::Busy("Removing the computer…".into());
        cx.notify();
        let client = self.cloud_client();
        let id = device_id.to_string();
        self.spawn_cloud(cx, move |send| {
            send(CloudMsg::Removed(client.revoke_device(&acct.token, &id)))
        });
    }

    /// The server said our token is dead: drop it locally.
    fn cloud_revoked(&mut self) {
        self.config.cloud = None;
        self.cloud = None;
        self.cloud_devices.clear();
        self.cloud_projects.clear();
        self.save_config();
        self.cloud_status =
            CloudStatus::Failed("This computer was unlinked on the website. Link it again to sign in.".into());
    }

    fn handle_cloud_msg(&mut self, msg: CloudMsg, cx: &mut Context<Self>) {
        match msg {
            CloudMsg::Code(link) => {
                if !matches!(self.cloud_status, CloudStatus::Starting) {
                    return;
                }
                cx.open_url(&link.verify_url);
                self.cloud_status = CloudStatus::Waiting {
                    user_code: link.user_code,
                    verify_url: link.verify_url,
                };
            }
            CloudMsg::Linked(result) => {
                self.cloud_cancel = None;
                match result {
                    Ok(acct) => {
                        tracing::info!("linked to cloud account {}", acct.email);
                        self.config.cloud = Some(acct);
                        self.save_config();
                        self.cloud_status = CloudStatus::Idle;
                        self.refresh_cloud(false, cx);
                        self.start_room(cx);
                    }
                    Err(e) if e.to_string() == "cancelled" => self.cloud_status = CloudStatus::Idle,
                    Err(e) => {
                        tracing::warn!("cloud link failed: {e:#}");
                        self.cloud_status = CloudStatus::Failed(format!("Linking failed: {e:#}"));
                    }
                }
            }
            CloudMsg::Account(result, quiet) => match result {
                Ok(a) => {
                    if let Some(acct) = self.config.cloud.as_mut() {
                        if acct.email != a.user.email {
                            acct.email = a.user.email.clone();
                            self.save_config();
                        }
                    }
                    self.cloud_devices = a.devices;
                    self.cloud_status = CloudStatus::Idle;
                }
                Err(e) if cloud::is_unauthorized(&e) => self.cloud_revoked(),
                Err(e) => {
                    tracing::warn!("cloud account refresh failed: {e:#}");
                    self.cloud_status = if quiet {
                        CloudStatus::Idle
                    } else {
                        CloudStatus::Failed(format!("Could not reach the server: {e:#}"))
                    };
                }
            },
            CloudMsg::Projects(result) => match result {
                Ok(list) => self.cloud_projects = list,
                // An expired token is reported by the account message.
                Err(e) if cloud::is_unauthorized(&e) => {}
                Err(e) => tracing::warn!("listing cloud projects failed: {e:#}"),
            },
            CloudMsg::Fetched(id, result) => match result {
                Ok(dir) => {
                    if let Some(remote) = self.cloud_projects.iter().find(|p| p.id == id) {
                        let mut state = CloudState::load(&dir);
                        state.role = remote.role.clone();
                        if let Err(e) = state.save(&dir) {
                            tracing::error!("save cloud state: {e:#}");
                        }
                    }
                    self.local_ids.push(id);
                    match crate::projects::open(&dir) {
                        Ok(project) => {
                            self.cloud_status = CloudStatus::Idle;
                            crate::app::open_project_window(project, None, cx);
                        }
                        Err(e) => {
                            self.cloud_status = CloudStatus::Failed(format!(
                                "Downloaded to {}, but it would not open: {e:#}",
                                dir.display()
                            ))
                        }
                    }
                }
                Err(e) if cloud::is_unauthorized(&e) => self.cloud_revoked(),
                Err(e) => self.cloud_status = CloudStatus::Failed(format!("Could not get the copy: {e:#}")),
            },
            CloudMsg::Unlinked(result) => {
                self.cloud_status = match result {
                    Ok(()) => CloudStatus::Idle,
                    Err(e) => CloudStatus::Failed(format!(
                        "Unlinked here, but the server could not be told ({e:#}). Remove this computer on the website too."
                    )),
                };
            }
            CloudMsg::Removed(result) => match result {
                Ok(()) => {
                    self.cloud_status = CloudStatus::Idle;
                    self.refresh_cloud(false, cx);
                }
                Err(e) if cloud::is_unauthorized(&e) => self.cloud_revoked(),
                Err(e) => self.cloud_status = CloudStatus::Failed(format!("{e:#}")),
            },
            CloudMsg::Room(ev) => self.handle_room_event(ev, cx),
        }
        cx.notify();
    }
}

/// Cloud sync of this project: the room thread holds the socket; here we
/// decide what to push (after each save), when to apply what came down
/// (after a pause in typing) and when to fold the log into a snapshot.
impl SyncManager {
    /// Cloud sync can be turned on: the project has a folder and an account.
    pub fn cloud_syncable(&self) -> bool {
        self.config.cloud.is_some() && self.project.dir().is_some() && !self.project.project.id().is_empty()
    }

    pub fn cloud_enabled(&self) -> bool {
        self.cloud_enabled
    }

    pub fn cloud_damaged(&self) -> bool {
        self.cloud_damaged
    }

    pub fn cloud_sync_status(&self) -> CloudSyncStatus {
        match &self.cloud {
            Some(c) => c.status(),
            None => CloudSyncStatus::Off,
        }
    }

    /// A few words for the status bar; nothing when cloud sync is off or has
    /// stopped (see `sync_problem`).
    pub fn cloud_sync_short(&self) -> Option<&'static str> {
        Some(match self.cloud_sync_status() {
            CloudSyncStatus::Off => return None,
            CloudSyncStatus::Connecting => "connecting",
            CloudSyncStatus::Live { pending: true, .. } => "syncing",
            CloudSyncStatus::Live { .. } => "synced",
            CloudSyncStatus::Offline(_) => "offline",
            CloudSyncStatus::Failed(_) => return None,
        })
    }

    /// What is wrong with syncing this project, when the writer has to act.
    pub fn sync_problem(&self) -> Option<&'static str> {
        sync_problem(
            self.cloud_enabled,
            self.cloud_damaged,
            self.config.cloud.is_some(),
            &self.cloud_sync_status(),
        )
    }

    /// Turn cloud sync on or off for this project (remembered in `cloud.json`).
    pub fn set_cloud_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(dir) = self.project.dir().cloned() else { return };
        let mut state = match &self.cloud {
            Some(c) => c.state.clone(),
            None => CloudState::load(&dir),
        };
        state.enabled = on;
        state.damaged = false;
        if let Err(e) = state.save(&dir) {
            tracing::error!("save cloud state: {e:#}");
        }
        self.cloud_enabled = on;
        self.cloud_damaged = false;
        self.project.set_read_only(state.read_only());
        if on {
            self.start_room(cx);
        } else {
            self.cloud = None;
        }
        cx.notify();
    }

    fn start_room(&mut self, cx: &mut Context<Self>) {
        if self.cloud.is_some() || !self.cloud_enabled || !self.cloud_syncable() {
            return;
        }
        let Some(acct) = self.config.cloud.clone() else { return };
        let Some(dir) = self.project.dir().cloned() else { return };
        let mut state = CloudState::load(&dir);
        if state.damaged {
            self.cloud_enabled = false;
            self.cloud_damaged = true;
            return;
        }
        state.match_project(&self.project.project.doc.oplog_vv());
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<CloudMsg>();
        let room = RoomHandle::start(
            RoomOptions {
                server: self.config.cloud_server(),
                token: acct.token,
                project_id: self.project.project.id(),
                project_name: self.project.project.name(),
                assets_dir: dir.join("assets"),
                since: state.last_seq,
                dictionary: self.project.load_dictionary(),
            },
            move |ev| {
                let _ = tx.unbounded_send(CloudMsg::Room(ev));
            },
        );
        self._tasks.push(cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                if this.update(cx, |m, cx| m.handle_cloud_msg(msg, cx)).is_err() {
                    break;
                }
            }
        }));
        self.cloud = Some(CloudSync {
            room,
            inbox: Inbox::new(state.last_seq),
            state,
            dir,
            in_flight: VecDeque::new(),
            connected: false,
            synced: false,
            log_count: 0,
            log_bytes: 0,
            base_bytes: 0,
            presence: Vec::new(),
            error: None,
            stopped: false,
        });
    }

    fn handle_room_event(&mut self, ev: RoomEvent, cx: &mut Context<Self>) {
        let Some(c) = self.cloud.as_mut() else { return };
        match ev {
            RoomEvent::Connected { role } => {
                c.connected = true;
                c.state.role = role;
                c.save_state();
                self.project.set_read_only(c.state.read_only());
                c.error = None;
                c.in_flight.clear();
            }
            RoomEvent::Reset => {
                tracing::warn!("cloud room was reset; sending what it lacks");
                c.state.set_vv(&VersionVector::new());
                c.inbox.restart();
            }
            RoomEvent::Updates(batch) => {
                c.inbox.receive(batch);
                self.schedule_apply(cx);
            }
            RoomEvent::Synced {
                head,
                log_count,
                log_bytes,
            } => {
                c.synced = true;
                c.log_count = log_count;
                c.log_bytes = log_bytes;
                c.inbox.reached(head);
                c.save_state();
                self.push_cloud();
                self.maybe_compact();
            }
            RoomEvent::Pushed { seq, push } => {
                c.inbox.reached(seq);
                let mut pushed = c.state.vv();
                for Push { vv, len, snapshot, .. } in arrived(&mut c.in_flight, push) {
                    pushed.merge(&vv);
                    if snapshot {
                        c.log_count = 1;
                        c.log_bytes = len as u64;
                        c.base_bytes = len as u64;
                    } else {
                        c.log_count += 1;
                        c.log_bytes += len as u64;
                    }
                }
                c.state.set_vv(&pushed);
                c.save_state();
                self.maybe_compact();
            }
            RoomEvent::Dictionary(words) => {
                let have = self.project.load_dictionary();
                let mut added = false;
                for w in words {
                    if !have.contains(&w) {
                        self.project.append_dictionary_word(&w);
                        added = true;
                    }
                }
                if added {
                    cx.emit(SyncEvent::CloudWords);
                }
            }
            RoomEvent::Assets {
                downloaded,
                uploaded,
                kept,
            } => {
                if !downloaded.is_empty() || !uploaded.is_empty() {
                    tracing::info!("cloud assets: {} down, {} up", downloaded.len(), uploaded.len());
                }
                if !downloaded.is_empty() {
                    cx.emit(SyncEvent::CloudAssets { kept });
                }
            }
            RoomEvent::Presence(names) => c.presence = names,
            RoomEvent::Role(role) => {
                c.state.role = role;
                c.save_state();
                self.project.set_read_only(c.state.read_only());
                self.push_cloud();
            }
            RoomEvent::Warning(w) => tracing::warn!("cloud: {w}"),
            RoomEvent::Disconnected {
                reason,
                fatal,
                unauthorized,
                ..
            } => {
                c.connected = false;
                c.synced = false;
                c.in_flight.clear();
                c.presence.clear();
                c.error = Some(reason);
                c.stopped = fatal;
                if unauthorized {
                    self.cloud_revoked();
                }
            }
        }
        cx.notify();
    }

    /// The workspace reports typing so remote edits wait for a pause.
    pub fn note_edit(&mut self) {
        self.last_edit = Some(Instant::now());
    }

    /// How long until pending remote edits may land; None when there are none.
    fn idle_wait(&self) -> Option<Duration> {
        let c = self.cloud.as_ref()?;
        if !c.inbox.has_waiting() {
            return None;
        }
        Some(
            self.last_edit
                .map(|t| REMOTE_IDLE.saturating_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO),
        )
    }

    fn schedule_apply(&mut self, cx: &mut Context<Self>) {
        if self.apply_scheduled {
            return;
        }
        self.apply_scheduled = true;
        self.apply_task = Some(cx.spawn(async move |this, cx| loop {
            let wait = this.update(cx, |m, _| m.idle_wait()).unwrap_or(None);
            match wait {
                Some(d) if !d.is_zero() => cx.background_executor().timer(d).await,
                Some(_) => {
                    this.update(cx, |m, cx| {
                        m.apply_scheduled = false;
                        cx.emit(SyncEvent::RemoteReady);
                    })
                    .ok();
                    break;
                }
                None => {
                    this.update(cx, |m, _| m.apply_scheduled = false).ok();
                    break;
                }
            }
        }));
    }

    /// Import what the room delivered and save. The workspace calls
    /// this from `RemoteReady` after noting where its carets are. Returns
    /// how the save went, or `None` if nothing here changed.
    pub fn apply_cloud(&mut self) -> Option<Result<()>> {
        let c = self.cloud.as_mut()?;
        if !c.inbox.has_waiting() {
            return None;
        }
        let p = &self.project.project;
        let mut pushed = c.state.vv();
        let changed = apply_updates(p, &mut c.inbox, &mut pushed);
        c.state.set_vv(&pushed);
        if !changed {
            c.save_state();
            self.push_cloud();
            self.maybe_compact();
            return None;
        }
        let saved = p.save();
        match &saved {
            Ok(()) => self.project_saved(),
            Err(_) => c.save_state(),
        }
        Some(saved)
    }

    /// The project is on disk: what the room sent counts as received, and
    /// new local edits go up.
    pub fn project_saved(&mut self) {
        if let Some(c) = self.cloud.as_mut() {
            c.inbox.saved();
            c.save_state();
        }
        self.push_cloud();
        self.maybe_compact();
    }

    /// Send what the room does not have yet; a no-op while the replay is
    /// still coming in or remote edits wait.
    fn push_cloud(&mut self) {
        let Some(c) = self.cloud.as_mut() else { return };
        if !c.synced || c.inbox.has_waiting() || !c.writer() {
            return;
        }
        let project = &self.project.project;
        let mut from = c.state.vv();
        if let Some(push) = c.in_flight.back() {
            from.merge(&push.vv);
        }
        match unsent(project, &from) {
            Ok(Some(b)) => {
                let len = b.len();
                c.in_flight.push_back(Push {
                    id: c.room.push(b),
                    vv: project.doc.oplog_vv(),
                    len,
                    snapshot: false,
                    acked: false,
                });
            }
            Ok(None) => {}
            Err(e) => tracing::error!("export for the cloud: {e:#}"),
        }
    }

    /// Upload a snapshot as the room's new base once the log has grown
    /// past the thresholds and everything is settled on both sides.
    fn maybe_compact(&mut self) {
        let Some(c) = self.cloud.as_mut() else { return };
        if !c.synced || !c.in_flight.is_empty() || !c.inbox.settled() || c.log_count < 2 || !c.writer() {
            return;
        }
        let bytes_limit = COMPACT_BYTES.max(2 * c.base_bytes);
        if c.log_count <= COMPACT_COUNT && c.log_bytes <= bytes_limit {
            return;
        }
        let p = &self.project.project;
        if !p.is_saved() || p.doc.oplog_vv() != c.state.vv() {
            return;
        }
        match p.export_snapshot() {
            Ok(b) => {
                let len = b.len();
                tracing::info!("compacting the cloud log at {} ({len} bytes)", c.inbox.delivered());
                c.in_flight.push_back(Push {
                    id: c.room.upload_snapshot(b, c.inbox.delivered()),
                    vv: p.doc.oplog_vv(),
                    len,
                    snapshot: true,
                    acked: false,
                });
            }
            Err(e) => tracing::error!("snapshot for the cloud: {e:#}"),
        }
    }

    pub fn cloud_add_words(&self, words: Vec<String>) {
        if let Some(c) = &self.cloud {
            c.room.add_words(words);
        }
    }

    /// Something under `assets/` may have changed: let the room look.
    pub fn cloud_rescan_assets(&self) {
        if let Some(c) = &self.cloud {
            c.room.rescan_assets();
        }
    }
}

fn sync_problem(enabled: bool, damaged: bool, signed_in: bool, status: &CloudSyncStatus) -> Option<&'static str> {
    match status {
        _ if damaged => Some("Sync off: its settings were damaged"),
        _ if !enabled => None,
        _ if !signed_in => Some("Sync off: sign in again"),
        CloudSyncStatus::Failed(_) => Some("Sync off: no access to this project"),
        CloudSyncStatus::Live { stuck: true, .. } => Some("Some changes from another computer can't be read"),
        _ => None,
    }
}

/// Note that the room has push `id`, and take out what that settles: a push
/// only counts once everything it builds on has arrived too.
fn arrived(in_flight: &mut VecDeque<Push>, id: Option<u64>) -> Vec<Push> {
    if let Some(push) = in_flight.iter_mut().find(|p| Some(p.id) == id) {
        push.acked = true;
    }
    let settled = in_flight.iter().take_while(|p| p.acked).count();
    in_flight.drain(..settled).collect()
}

/// What a room that has `from` still lacks. Nothing while some edits are not on
/// disk: were they lost in a crash, the room would never send them back to us.
fn unsent(project: &Project, from: &VersionVector) -> Result<Option<Vec<u8>>> {
    if !project.is_saved() || *from >= project.doc.oplog_vv() {
        return Ok(None);
    }
    let mode = if from.is_empty() {
        ExportMode::Snapshot
    } else {
        ExportMode::updates(from)
    };
    Ok(Some(project.doc.export(mode)?))
}

/// Import what is in the inbox and count it as `pushed`; whatever fails stays
/// there. Returns whether the project changed.
fn apply_updates(project: &Project, inbox: &mut Inbox, pushed: &mut VersionVector) -> bool {
    inbox.apply(|updates| {
        let before = project.doc.oplog_vv();
        let failed = project.import_many(updates).unwrap_or_else(|e| {
            tracing::error!("apply cloud updates: {e:#}");
            (0..updates.len()).collect()
        });
        if !failed.is_empty() {
            tracing::warn!("holding {} cloud update(s) that could not be applied", failed.len());
        }
        for (i, update) in updates.iter().enumerate() {
            if !failed.contains(&i) {
                note_in_room(pushed, update);
            }
        }
        let changed = project.doc.oplog_vv() != before;
        (failed, changed)
    })
}

impl EventEmitter<SyncEvent> for SyncManager {}

#[cfg(test)]
mod tests {
    use super::{apply_updates, arrived, sync_problem, unsent, CloudSyncStatus, Push};
    use wordy_doc::{NodeKind, Project, Space};
    use wordy_sync::cloud::Inbox;
    use wordy_sync::loro::{ExportMode, VersionVector};

    #[test]
    fn only_edits_on_disk_go_up() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Project::create(&tmp.path().join("Novel"), "Novel").unwrap();
        let nothing = VersionVector::new();
        let first = unsent(&p, &nothing).unwrap().expect("a new project goes up whole");
        let theirs = tempfile::tempdir().unwrap();
        std::fs::write(wordy_doc::storage::snapshot_path(theirs.path()), first).unwrap();
        let theirs = Project::open(theirs.path()).unwrap();

        let sent = p.doc.oplog_vv();
        assert!(unsent(&p, &sent).unwrap().is_none());
        let root = p.root(Space::Manuscript);
        p.create_node(root, NodeKind::Chapter, "One").unwrap();
        assert!(unsent(&p, &sent).unwrap().is_none());
        assert!(
            unsent(&p, &nothing).unwrap().is_none(),
            "nor for a room that starts over"
        );

        p.save().unwrap();
        theirs.import_bytes(&unsent(&p, &sent).unwrap().unwrap()).unwrap();
        assert_eq!(theirs.children(root).len(), 1);
    }

    #[test]
    fn an_answer_only_counts_for_its_own_push() {
        let push = |id| Push {
            id,
            vv: VersionVector::new(),
            len: 0,
            snapshot: false,
            acked: false,
        };
        let mut in_flight = [push(4), push(5)].into();
        let mut settles = |id| -> Vec<u64> { arrived(&mut in_flight, id).iter().map(|p| p.id).collect() };
        assert_eq!(settles(Some(3)), [0; 0], "sent before the connection dropped");
        assert_eq!(settles(None), [0; 0]);
        assert_eq!(settles(Some(5)), [0; 0], "the room may still lack the one before");
        assert_eq!(settles(Some(4)), [4, 5]);
    }

    fn copy_of(p: &Project, dir: &std::path::Path) -> Project {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(wordy_doc::storage::snapshot_path(dir), p.export_snapshot().unwrap()).unwrap();
        Project::open(dir).unwrap()
    }

    #[test]
    fn only_a_real_change_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let ours = Project::create(&tmp.path().join("Ours"), "Novel").unwrap();
        let theirs = copy_of(&ours, &tmp.path().join("Theirs"));
        let third = copy_of(&ours, &tmp.path().join("Third"));
        let root = ours.root(Space::Manuscript);
        let mut inbox = Inbox::new(0);
        let mut pushed = VersionVector::new();

        inbox.receive(vec![(1, ours.export_snapshot().unwrap())]);
        assert!(
            !apply_updates(&ours, &mut inbox, &mut pushed),
            "all of it is here already"
        );
        assert_eq!(inbox.cursor(), Some(1));

        theirs.create_node(root, NodeKind::Chapter, "Lost on the way").unwrap();
        let lost = theirs.doc.oplog_vv();
        theirs.create_node(root, NodeKind::Chapter, "Builds on it").unwrap();
        third.create_node(root, NodeKind::Chapter, "Stands alone").unwrap();
        third.import_bytes(&theirs.export_snapshot().unwrap()).unwrap();
        inbox.receive(vec![(2, third.doc.export(ExportMode::updates(&lost)).unwrap())]);
        assert!(apply_updates(&ours, &mut inbox, &mut pushed), "a part landed");
        assert_eq!(ours.children(root).len(), 1);
        assert_eq!(inbox.cursor(), None, "and has to be saved");
        inbox.saved();
        assert_eq!(inbox.cursor(), Some(1), "the rest is still missing");
    }

    #[test]
    fn our_own_repairs_still_go_up() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut ours, mut theirs) = (
            Project::create(&tmp.path().join("Ours"), "Novel").unwrap(),
            Project::create(&tmp.path().join("Theirs"), "Novel").unwrap(),
        );
        let main = |p: &Project| p.root(Space::Manuscript);
        if main(&ours) < main(&theirs) {
            std::mem::swap(&mut ours, &mut theirs);
        }
        let scene = ours.create_node(main(&ours), NodeKind::Scene, "Ours").unwrap();
        ours.save().unwrap();
        let mut pushed = ours.doc.oplog_vv();
        let room = copy_of(&ours, &tmp.path().join("Room"));

        // Their folders win, so ours has to move its scene into them.
        let mut inbox = Inbox::new(1);
        inbox.receive(vec![(2, theirs.export_snapshot().unwrap())]);
        assert!(apply_updates(&ours, &mut inbox, &mut pushed));
        ours.save().unwrap();
        assert_eq!(ours.children(main(&theirs)), [scene]);

        let sent = unsent(&ours, &pushed).unwrap().expect("the room lacks the move");
        room.doc.import(&theirs.export_snapshot().unwrap()).unwrap();
        room.doc.import(&sent).unwrap();
        assert_eq!(room.doc.oplog_vv(), ours.doc.oplog_vv());
        assert_eq!(room.doc.get_deep_value(), ours.doc.get_deep_value());
    }

    #[test]
    fn only_a_project_that_should_sync_says_what_is_wrong() {
        let off = CloudSyncStatus::Off;
        let refused = CloudSyncStatus::Failed("no access (HTTP 403)".into());
        assert_eq!(sync_problem(false, false, false, &off), None, "never signed in");
        assert_eq!(sync_problem(false, false, true, &off), None, "not synced");
        assert_eq!(sync_problem(true, false, false, &off), Some("Sync off: sign in again"));
        assert_eq!(
            sync_problem(true, false, true, &refused),
            Some("Sync off: no access to this project")
        );
        for signed_in in [false, true] {
            let problem = sync_problem(false, true, signed_in, &off);
            assert_eq!(problem, Some("Sync off: its settings were damaged"));
        }
        let offline = CloudSyncStatus::Offline("no network".into());
        assert_eq!(sync_problem(true, false, true, &offline), None, "comes back by itself");
        assert_eq!(sync_problem(true, false, true, &CloudSyncStatus::Connecting), None);
        let live = |stuck| CloudSyncStatus::Live {
            devices: 1,
            pending: stuck,
            read_only: false,
            stuck,
        };
        assert_eq!(sync_problem(true, false, true, &live(false)), None);
        assert_eq!(
            sync_problem(true, false, true, &live(true)),
            Some("Some changes from another computer can't be read")
        );
    }
}
