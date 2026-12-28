//! A stand-in for Wordy in `tests/swap.rs`: real processes, no window. The
//! test gives each copy its version and how it behaves on launch.

use std::io::Write as _;
use std::path::Path;

use wordy_update::{install, Install, Launch};

fn main() {
    let exe = std::env::current_exe().unwrap();
    let (version, behaviour) = settings(&exe);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == install::VERSION_ARG) {
        println!("wordy {version}");
        return;
    }
    if args.first().is_some_and(|a| a == install::FINISH_ARG) {
        install::finish(Path::new(&args[1]));
        return;
    }
    if behaviour == "crashes" {
        std::process::exit(3);
    }
    let install = Install::from_exe(&exe).unwrap();
    let launch = install.launch();
    install.report_started();
    if behaviour == "tidies" {
        install.clean();
    }
    if launch == Launch::Normal && install.prepared().is_some() {
        install.begin().unwrap();
        // Still "saving": the swap must wait for this process to end.
        std::thread::sleep(std::time::Duration::from_millis(500));
        note(&exe, &format!("{version} quit"));
        return;
    }
    note(&exe, &format!("{version} {launch:?}"));
}

fn settings(exe: &Path) -> (String, String) {
    let text = if cfg!(target_os = "macos") {
        std::fs::read_to_string(exe.with_file_name("settings")).unwrap()
    } else {
        let bytes = std::fs::read(exe).unwrap();
        let tail = String::from_utf8_lossy(&bytes[bytes.len() - 64..]).to_string();
        tail.rsplit('|').next().unwrap().to_string()
    };
    let (version, behaviour) = text.trim().split_once(' ').unwrap();
    (version.to_string(), behaviour.to_string())
}

fn note(exe: &Path, line: &str) {
    let folder = if cfg!(target_os = "macos") {
        exe.ancestors().nth(4).unwrap()
    } else {
        exe.parent().unwrap()
    };
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("log"))
        .unwrap();
    writeln!(log, "{line}").unwrap();
}
