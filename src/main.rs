//! wamd setup | run | uninstall

use rusqlite::{Connection, OpenFlags};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, io, thread};

const FDA_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";

/// A LaunchAgent: `when` is the launchd keys that decide when it runs.
fn plist(label: &str, args: &[&Path], when: &str, log: &Path) -> String {
    let args: String = args
        .iter()
        .map(|a| format!("<string>{}</string>", a.display()))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key><array>{args}</array>
  {when}
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict></plist>
"#,
        log = log.display()
    )
}

fn main() {
    if let Err(e) = wamd_main() {
        eprintln!("wamd: {e}");
        std::process::exit(1);
    }
}

/// Puts `text` on the clipboard, so it can be pasted in a file window with ⌘⇧G then ⌘V.
fn copy(text: &Path) -> io::Result<()> {
    let mut pbcopy = Command::new("pbcopy").stdin(Stdio::piped()).spawn()?;
    pbcopy
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_os_str().as_bytes())?;
    pbcopy.wait().map(|_| ())
}

/// Starts a LaunchAgent now, waits for it to finish, and says whether it succeeded.
fn run_job(target: &str) -> io::Result<bool> {
    Command::new("launchctl")
        .args(["kickstart", "-k", target])
        .output()?;
    loop {
        thread::sleep(Duration::from_secs(2));
        let out = Command::new("launchctl").args(["print", target]).output()?;
        let info = String::from_utf8_lossy(&out.stdout);
        if !info.contains("state = running") {
            return Ok(info.contains("last exit code = 0"));
        }
    }
}

fn wamd_main() -> wamd::Result<()> {
    let home = PathBuf::from(env::var("HOME")?);
    let app = home.join("Library/Application Support/wamd");
    let agents = home.join("Library/LaunchAgents");
    let wacrawl_db = home.join(".wacrawl/wacrawl.db");
    let archive = home.join("WhatsApp");
    let log = app.join("wamd.log");
    let uid = String::from_utf8(Command::new("id").arg("-u").output()?.stdout)?;
    let domain = format!("gui/{}", uid.trim());
    let jobs = ["local.wamd.import", "local.wamd"];

    match env::args().nth(1).as_deref() {
        Some("run") => {
            // Not READ_ONLY: SQLite must be able to create the WAL side files of wacrawl's archive
            // when wacrawl isn't running. query_only then refuses any write.
            let db = Connection::open_with_flags(&wacrawl_db, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(|e| format!("no wacrawl archive yet at {} ({e})", wacrawl_db.display()))?;
            db.pragma_update(None, "query_only", true)?;
            db.busy_timeout(Duration::from_secs(10))?;
            let changed = wamd::export(&db, &archive)?;
            if changed > 0 {
                println!("updated {changed} files");
            }
        }
        Some("setup") => {
            let Some(wacrawl) = find_wacrawl(&home) else {
                println!(
                    "wamd needs wacrawl. Install it, then run this again:\n\n  brew install openclaw/tap/wacrawl\n"
                );
                return Ok(());
            };
            // Fixed copies: launchd runs these, and Full Disk Access is tied to wacrawl's path.
            fs::create_dir_all(&app)?;
            fs::create_dir_all(home.join(".wacrawl"))?;
            fs::create_dir_all(&archive)?;
            fs::create_dir_all(&agents)?;
            let (wacrawl_copy, wamd_copy) = (app.join("wacrawl"), app.join("wamd"));
            // Replacing an identical copy could cost the permission it already has.
            if fs::read(&wacrawl).ok() != fs::read(&wacrawl_copy).ok() {
                fs::copy(&wacrawl, &wacrawl_copy)?;
            }
            if env::current_exe()? != wamd_copy {
                fs::copy(env::current_exe()?, &wamd_copy)?;
            }

            let import = plist(
                jobs[0],
                &[&wacrawl_copy, Path::new("import")],
                "<key>StartInterval</key><integer>300</integer>",
                &log,
            );
            let watch = format!(
                "<key>WatchPaths</key><array><string>{}</string></array>",
                home.join(".wacrawl").display()
            );
            let export = plist(jobs[1], &[&wamd_copy, Path::new("run")], &watch, &log);
            for (job, text) in jobs.iter().zip([import, export]) {
                let path = agents.join(format!("{job}.plist"));
                fs::write(&path, text)?;
                Command::new("launchctl")
                    .args(["bootout", &format!("{domain}/{job}")])
                    .output()?;
                Command::new("launchctl")
                    .arg("bootstrap")
                    .arg(&domain)
                    .arg(&path)
                    .status()?;
            }

            // Full Disk Access: the one step only the person can do.
            Command::new("open").arg("-R").arg(&wacrawl_copy).status()?;
            Command::new("open").arg(FDA_SETTINGS).status()?;
            copy(&wacrawl_copy)?;
            println!(
                "\nOne step left: let wacrawl read WhatsApp.\n\
                 In the Full Disk Access window that just opened, drag \"wacrawl\" from the Finder\n\
                 window into the list, or click +, press Cmd+Shift+G, paste with Cmd+V and click Open.\n\
                 Make sure its switch is on, then press Enter here."
            );
            loop {
                if io::stdin().read_line(&mut String::new())? == 0 {
                    return Err("setup stopped before wacrawl was allowed".into());
                }
                println!("Checking…");
                if run_job(&format!("{domain}/{}", jobs[0]))? {
                    break;
                }
                println!(
                    "macOS still blocks wacrawl. Check that \"wacrawl\" is in the list and switched on, then press Enter."
                );
            }
            Command::new("open").arg(&archive).status()?;
            copy(&archive)?;
            println!(
                "\nDone! Your chats are in {} and update by themselves every 5 minutes.\n\n\
                 Last step: give your AI assistant this folder. In its settings, add a folder,\n\
                 press Cmd+Shift+G, paste with Cmd+V (the path is copied) and choose it.",
                archive.display()
            );
        }
        Some("uninstall") => {
            for job in jobs {
                Command::new("launchctl")
                    .args(["bootout", &format!("{domain}/{job}")])
                    .output()?;
                let _ = fs::remove_file(agents.join(format!("{job}.plist")));
            }
            let _ = fs::remove_dir_all(&app);
            println!(
                "Removed. Kept: your {} folder and wacrawl's archive in ~/.wacrawl.\n\
                 You can also switch wacrawl off in System Settings → Privacy & Security → Full Disk Access.",
                archive.display()
            );
        }
        _ => println!("usage: wamd setup | run | uninstall"),
    }
    Ok(())
}

/// wacrawl on PATH, from Homebrew, or in ~/.local/bin.
fn find_wacrawl(home: &Path) -> Option<PathBuf> {
    let path = env::var("PATH").unwrap_or_default();
    path.split(':')
        .map(PathBuf::from)
        .chain([
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            home.join(".local/bin"),
        ])
        .map(|dir| dir.join("wacrawl"))
        .find(|p| p.is_file())
}
