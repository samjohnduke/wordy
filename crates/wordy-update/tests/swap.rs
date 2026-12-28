//! Updates a stand-in app with real processes and the archive format each
//! system's releases use.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use wordy_update::{Install, Version};

const APP: &str = if cfg!(target_os = "macos") {
    "Wordy.app"
} else if cfg!(windows) {
    "Wordy.exe"
} else {
    "wordy"
};

const STAND_IN: &str = env!("CARGO_BIN_EXE_stand_in");

fn build(folder: &Path, version: &str, behaviour: &str) {
    std::fs::create_dir_all(folder).unwrap();
    let settings = format!("{version} {behaviour}");
    if cfg!(target_os = "macos") {
        let bin = folder.join(APP).join("Contents/MacOS");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::copy(STAND_IN, bin.join("wordy")).unwrap();
        std::fs::write(bin.join("settings"), settings).unwrap();
    } else {
        let mut bytes = std::fs::read(STAND_IN).unwrap();
        bytes.extend(format!("{:>64}", format!("|{settings}")).bytes());
        std::fs::write(folder.join(APP), bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(folder.join(APP), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

/// Pack a build with the commands `release.yml` uses.
fn pack(version: &str, behaviour: &str, to: &Path) -> Result<()> {
    let work = tempfile::tempdir()?;
    let folder = work.path().join("wordy-release");
    build(&folder, version, behaviour);
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("ditto");
        c.args(["-c", "-k", "--keepParent"]).arg(folder.join(APP)).arg(to);
        c
    } else if cfg!(windows) {
        std::fs::write(folder.join("README.txt"), "read me")?;
        let zip = work.path().join("release.zip");
        let mut c = Command::new("pwsh");
        c.args(["-NoProfile", "-Command"]).arg(format!(
            "Compress-Archive -Path '{}' -DestinationPath '{}'; Move-Item -Force '{1}' '{}'",
            folder.display(),
            zip.display(),
            to.display()
        ));
        c
    } else {
        std::fs::write(folder.join("install.sh"), "#!/bin/sh")?;
        let mut c = Command::new("tar");
        c.arg("czf").arg(to).arg("-C").arg(work.path()).arg("wordy-release");
        c
    };
    if !command.status()?.success() {
        bail!("packing failed");
    }
    Ok(())
}

struct Installed {
    folder: tempfile::TempDir,
    install: Install,
}

impl Installed {
    fn new() -> Self {
        // A space, as in "Program Files" and "My Apps".
        let folder = tempfile::Builder::new().prefix("my apps ").tempdir().unwrap();
        build(folder.path(), "0.1.0", "works");
        let install = Install::from_exe(&Self::exe_in(folder.path())).unwrap();
        Self { folder, install }
    }

    fn exe_in(folder: &Path) -> PathBuf {
        if cfg!(target_os = "macos") {
            folder.join(APP).join("Contents/MacOS/wordy")
        } else {
            folder.join(APP)
        }
    }

    fn exe(&self) -> PathBuf {
        Self::exe_in(self.folder.path())
    }

    fn version(&self) -> String {
        let out = Command::new(self.exe()).arg("--version").output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// Open the app, which restarts into the prepared update, and wait for it
    /// to have run `launches` times in all.
    fn open(&self, launches: usize) -> Vec<String> {
        assert!(Command::new(self.exe()).status().unwrap().success());
        let begun = Instant::now();
        loop {
            let log = std::fs::read_to_string(self.folder.path().join("log")).unwrap_or_default();
            let lines: Vec<String> = log.lines().map(String::from).collect();
            if lines.len() >= launches {
                return lines;
            }
            assert!(begun.elapsed() < Duration::from_secs(90), "only got {lines:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.folder.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    /// The updater, itself the old build on Windows, may be a moment behind.
    fn clean(&self) {
        let begun = Instant::now();
        while self.files().iter().any(|f| f.ends_with("-update")) {
            assert!(begun.elapsed() < Duration::from_secs(20), "could not clean up");
            self.install.clean();
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

const NEXT: Version = Version::new(0, 2, 0);

#[test]
fn updates_and_restarts() {
    let app = Installed::new();
    app.install.prepare(&NEXT, |to| pack("0.2.0", "works", to)).unwrap();
    assert_eq!(app.install.prepared(), Some(NEXT));
    assert_eq!(app.version(), "wordy 0.1.0", "nothing changes before the restart");

    assert_eq!(app.open(2), ["0.1.0 quit", "0.2.0 Updated"]);
    assert_eq!(app.version(), "wordy 0.2.0");

    app.clean();
    let mut left = [APP, "log"];
    left.sort();
    assert_eq!(app.files(), left);
    assert_eq!(app.open(3)[2], "0.2.0 Normal");
}

#[test]
fn keeps_a_new_version_that_tidied_up_before_the_updater_looked() {
    let app = Installed::new();
    app.install.prepare(&NEXT, |to| pack("0.2.0", "tidies", to)).unwrap();
    app.open(2);

    // Longer than the updater goes between looks.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(app.open(3), ["0.1.0 quit", "0.2.0 Updated", "0.2.0 Normal"]);
    assert_eq!(app.version(), "wordy 0.2.0");
}

#[test]
fn goes_back_when_the_new_version_does_not_start() {
    let app = Installed::new();
    app.install.prepare(&NEXT, |to| pack("0.2.0", "crashes", to)).unwrap();

    let log = app.open(2);
    assert_eq!(log[0], "0.1.0 quit");
    assert!(log[1].starts_with("0.1.0 RolledBack"), "{log:?}");
    assert!(log[1].contains("stopped while starting"), "{log:?}");
    assert_eq!(app.version(), "wordy 0.1.0");

    app.clean();
    assert_eq!(app.open(3)[2], "0.1.0 Normal");
}

#[test]
fn a_failed_download_leaves_nothing_behind() {
    let app = Installed::new();
    let result = app.install.prepare(&NEXT, |to| {
        std::fs::write(to, "half a file")?;
        bail!("the connection dropped")
    });
    assert!(result.is_err());
    assert_eq!(app.files(), [APP]);
}

#[test]
fn refuses_a_build_that_does_not_run_or_is_another_version() {
    let app = Installed::new();
    let garbage = app
        .install
        .prepare(&NEXT, |to| Ok(std::fs::write(to, "not an archive")?));
    assert!(garbage.is_err());
    let other = app.install.prepare(&NEXT, |to| pack("0.1.5", "works", to));
    assert!(other.unwrap_err().to_string().contains("0.1.5"));
    assert_eq!(app.files(), [APP]);
    assert_eq!(app.version(), "wordy 0.1.0");
}

#[test]
fn keeps_a_prepared_update_for_the_next_launch() {
    let app = Installed::new();
    app.install.prepare(&NEXT, |to| pack("0.2.0", "works", to)).unwrap();
    app.install.prepare(&NEXT, |_| bail!("downloaded twice")).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_it_cannot_write_to_is_left_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let app = Installed::new();
    let lock = |mode| std::fs::set_permissions(app.folder.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    lock(0o555);
    let located = Install::from_exe(&app.exe());
    lock(0o755);
    assert!(
        matches!(located, Err(wordy_update::Blocked::ReadOnly(_))),
        "{located:?}"
    );
}
