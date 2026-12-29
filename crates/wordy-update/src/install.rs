//! Replacing the app on disk.
//!
//! Everything happens in a hidden folder beside the app, so each step that
//! touches the app itself is a rename on one filesystem. The folder holds:
//!
//! - `new/`: the unpacked, checked build, and `version` naming it
//! - `previous/`: the build that was replaced
//! - `starting`: the swap is done and the new build has not reported in yet.
//!   Reporting in removes it, so tidying up early cannot look like a crash.
//! - `failed`: it did not, so `previous` was put back; says why

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use semver::Version;

/// Prints `wordy <version>` and exits. A downloaded build has to answer this
/// before it is offered, which shows it can run on this machine at all.
pub const VERSION_ARG: &str = "--version";
/// `--finish-update <app>` runs [`finish`] instead of the app.
pub const FINISH_ARG: &str = "--finish-update";

const VERSION_TIMEOUT: Duration = Duration::from_secs(60);
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// Why this copy of Wordy cannot replace itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// Run from a checkout.
    Development,
    /// macOS runs a freshly downloaded app from a read-only copy until it is
    /// moved in Finder.
    NotMoved,
    /// The folder belongs to the system or another user.
    ReadOnly(PathBuf),
}

/// What an earlier run left for this launch to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Normal,
    Updated,
    RolledBack { version: Version, reason: String },
}

/// The installed app: `Wordy.app` on macOS, the executable elsewhere.
#[derive(Debug, Clone)]
pub struct Install {
    app: PathBuf,
}

impl Install {
    pub fn locate() -> Result<Self, Blocked> {
        let exe = std::env::current_exe().map_err(|_| Blocked::Development)?;
        let exe = exe.canonicalize().unwrap_or(exe);
        if cfg!(debug_assertions) || in_target_dir(&exe) {
            return Err(Blocked::Development);
        }
        Self::from_exe(&exe)
    }

    pub fn from_exe(exe: &Path) -> Result<Self, Blocked> {
        let app = if cfg!(target_os = "macos") {
            if exe.components().any(|c| c.as_os_str() == "AppTranslocation") {
                return Err(Blocked::NotMoved);
            }
            exe.ancestors()
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or(Blocked::Development)?
        } else {
            exe
        };
        let install = Self { app: app.to_path_buf() };
        install
            .probe()
            .map_err(|_| Blocked::ReadOnly(install.folder().to_path_buf()))?;
        Ok(install)
    }

    fn probe(&self) -> std::io::Result<()> {
        let probe = self.folder().join(format!(".wordy-probe-{}", std::process::id()));
        std::fs::create_dir(&probe)?;
        std::fs::remove_dir(&probe)
    }

    fn folder(&self) -> &Path {
        self.app.parent().unwrap_or(Path::new("."))
    }

    fn app_name(&self) -> OsString {
        self.app.file_name().unwrap_or_default().to_os_string()
    }

    fn staging(&self) -> PathBuf {
        let mut name = OsString::from(".");
        name.push(self.app_name());
        name.push("-update");
        self.folder().join(name)
    }

    fn in_staging(&self, name: &str) -> PathBuf {
        self.staging().join(name)
    }

    fn new_app(&self) -> PathBuf {
        self.in_staging("new").join(self.app_name())
    }

    fn previous_app(&self) -> PathBuf {
        self.in_staging("previous").join(self.app_name())
    }

    /// Get `version` ready to swap in. `download` is given the path to put the
    /// release archive at. Leaves nothing behind when it fails.
    pub fn prepare(&self, version: &Version, download: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        ensure!(
            !self.in_staging("starting").exists(),
            "another Wordy window is updating"
        );
        if self.prepared().as_ref() == Some(version) {
            return Ok(());
        }
        self.clean();
        let result = self.unpack(version, download);
        if result.is_err() {
            self.clean();
        }
        result
    }

    fn unpack(&self, version: &Version, download: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let archive = self.in_staging("download");
        std::fs::create_dir_all(self.in_staging("new"))
            .with_context(|| format!("creating {}", self.staging().display()))?;
        download(&archive)?;
        extract(&archive, &self.staging(), &self.new_app()).context("unpacking the update")?;
        let _ = std::fs::remove_file(&archive);
        let answer = ask_version(&self.new_app()).context("trying the update")?;
        ensure!(
            answer == *version,
            "the update says it is {answer}, but it was published as {version}"
        );
        std::fs::write(self.in_staging("version"), version.to_string())?;
        Ok(())
    }

    /// The version that is unpacked, checked and waiting.
    pub fn prepared(&self) -> Option<Version> {
        let version = std::fs::read_to_string(self.in_staging("version")).ok()?;
        self.new_app().exists().then(|| Version::parse(&version).ok()).flatten()
    }

    /// Hand over to a second process that swaps the apps once this one has
    /// exited. Save first and quit straight after.
    pub fn begin(&self) -> Result<()> {
        ensure!(
            self.prepared().is_some(),
            "the update is no longer there; quit Wordy and open it again"
        );
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(FINISH_ARG).arg(&self.app).stdin(Stdio::piped());
        let helper = detach(&mut command).spawn().context("starting the updater")?;
        // The helper waits for the other end of its stdin to close, which the
        // system does when this process is gone, however it goes.
        std::mem::forget(helper);
        Ok(())
    }

    pub fn launch(&self) -> Launch {
        if let Ok(reason) = std::fs::read_to_string(self.in_staging("failed")) {
            if let Some(version) = std::fs::read_to_string(self.in_staging("version"))
                .ok()
                .and_then(|v| Version::parse(&v).ok())
            {
                return Launch::RolledBack { version, reason };
            }
        }
        if self.in_staging("starting").exists() {
            return Launch::Updated;
        }
        Launch::Normal
    }

    /// Tell the updater that this build works.
    pub fn report_started(&self) {
        let starting = self.in_staging("starting");
        if starting.exists() {
            if let Err(e) = std::fs::remove_file(&starting) {
                tracing::warn!("reporting the update as started: {e}");
            }
        }
    }

    /// Remove everything but the app.
    pub fn clean(&self) {
        let staging = self.staging();
        if staging.exists() {
            if let Err(e) = std::fs::remove_dir_all(&staging) {
                tracing::warn!("removing {}: {e}", staging.display());
            }
        }
    }

    fn swap(&self) -> Result<()> {
        ensure!(self.new_app().exists(), "the update is missing");
        std::fs::create_dir_all(self.in_staging("previous"))?;
        rename(&self.app, &self.previous_app()).context("moving the old version aside")?;
        if let Err(e) = rename(&self.new_app(), &self.app) {
            rename(&self.previous_app(), &self.app).context("putting the old version back")?;
            return Err(e).context("moving the new version into place");
        }
        Ok(())
    }

    fn unswap(&self) -> Result<()> {
        rename(&self.app, &self.new_app()).context("moving the new version out")?;
        rename(&self.previous_app(), &self.app).context("putting the old version back")
    }

    /// Start the swapped-in app and wait until it reports in. An error means
    /// it is not running.
    fn try_start(&self) -> Result<()> {
        let starting = self.in_staging("starting");
        std::fs::write(&starting, "")?;
        let mut child = spawn(&self.app).context("it could not be started")?;
        let begun = Instant::now();
        loop {
            if !starting.exists() {
                return Ok(());
            }
            if let Some(status) = child.try_wait()? {
                // It may have reported in and quit between the two looks.
                if !starting.exists() {
                    return Ok(());
                }
                bail!("it stopped while starting ({status})");
            }
            if begun.elapsed() > START_TIMEOUT {
                tracing::warn!("the new version is slow to start; leaving it be");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The second process: wait for the app to exit, swap, start the new build and
/// go back to the old one if that fails. Always ends with an app running.
pub fn finish(app: &Path) {
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    let install = Install { app: app.to_path_buf() };
    let failure = match install.swap() {
        Err(e) => e,
        Ok(()) => match install.try_start() {
            Ok(()) => return,
            Err(e) => match install.unswap() {
                Ok(()) => e,
                Err(undo) => e.context(format!("{undo:#}")),
            },
        },
    };
    tracing::error!("update: {failure:#}");
    let _ = std::fs::remove_file(install.in_staging("starting"));
    let _ = std::fs::write(install.in_staging("failed"), format!("{failure:#}"));
    if let Err(e) = spawn(&install.app) {
        tracing::error!("starting the old version: {e:#}");
    }
}

/// Cargo marks its target directory with this file. The program is in
/// `release/` or `<platform>/release/` below it.
fn in_target_dir(exe: &Path) -> bool {
    exe.ancestors()
        .skip(2)
        .take(2)
        .any(|dir| dir.join("CACHEDIR.TAG").is_file())
}

fn executable(app: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        app.join("Contents/MacOS/wordy")
    } else {
        app.to_path_buf()
    }
}

fn spawn(app: &Path) -> Result<Child> {
    let mut command = Command::new(executable(app));
    command.stdin(Stdio::null());
    // The app may be in a folder the updater was not started from.
    command.current_dir(app.parent().unwrap_or(Path::new(".")));
    start(detach(&mut command))
}

/// Linux refuses to run a file that any process still has open for writing,
/// which another thread's fork can cause for a moment.
fn start(command: &mut Command) -> Result<Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return Ok(other?),
        }
    }
}

/// Out of the app's process group, so whatever ends the app's group when it
/// quits (a terminal, launchd) leaves this process alone.
fn detach(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.stdout(Stdio::null()).stderr(Stdio::null())
}

/// On Windows a virus scanner can hold a new or just-closed file for a while.
fn rename(from: &Path, to: &Path) -> Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(_) if cfg!(windows) && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other.with_context(|| format!("{} to {}", from.display(), to.display())),
        }
    }
}

fn ask_version(app: &Path) -> Result<Version> {
    let mut command = Command::new(executable(app));
    command
        .arg(VERSION_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = start(&mut command)?;
    let status = wait(&mut child, VERSION_TIMEOUT)?;
    ensure!(status.success(), "it does not run on this computer ({status})");
    let mut said = String::new();
    child
        .stdout
        .take()
        .context("no output")?
        .take(1024)
        .read_to_string(&mut said)?;
    let version = said.trim().strip_prefix("wordy ").context("unexpected answer")?;
    Ok(Version::parse(version)?)
}

fn wait(child: &mut Child, limit: Duration) -> Result<ExitStatus> {
    let begun = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if begun.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!("it did not answer");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "macos")]
fn extract(archive: &Path, staging: &Path, to: &Path) -> Result<()> {
    // ditto made the archive, and is the one tool sure to restore a bundle as
    // it was, code signature included.
    let unpacked = staging.join("unpacked");
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .args([archive, &unpacked])
        .stderr(Stdio::null())
        .status()?;
    ensure!(status.success(), "ditto failed ({status})");
    std::fs::rename(unpacked.join("Wordy.app"), to)?;
    Ok(std::fs::remove_dir_all(unpacked)?)
}

#[cfg(target_os = "linux")]
fn extract(archive: &Path, _: &Path, to: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(archive)?));
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.header().entry_type().is_file() && entry.path()?.file_name().is_some_and(|n| n == "wordy") {
            std::io::copy(&mut entry, &mut std::fs::File::create(to)?)?;
            return Ok(std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))?);
        }
    }
    bail!("no wordy in the archive")
}

#[cfg(windows)]
fn extract(archive: &Path, _: &Path, to: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        // Windows PowerShell writes backslashes into the names.
        if entry.name().rsplit(['/', '\\']).next() == Some("Wordy.exe") {
            std::io::copy(&mut entry, &mut std::fs::File::create(to)?)?;
            return Ok(());
        }
    }
    bail!("no Wordy.exe in the archive")
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn extract(_: &Path, _: &Path, _: &Path) -> Result<()> {
    bail!("no releases for this system")
}

#[cfg(test)]
mod tests {
    use super::in_target_dir;

    #[test]
    fn knows_a_build_from_source() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("CACHEDIR.TAG"), "").unwrap();
        assert!(in_target_dir(&target.join("release/wordy")));
        assert!(in_target_dir(&target.join("x86_64-unknown-linux-gnu/release/wordy")));
        assert!(!in_target_dir(&dir.path().join("bin/wordy")));
    }
}
