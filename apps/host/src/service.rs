//! Having this system's service manager keep the server running: systemd, or launchd on macOS.
use anyhow::{Context as _, Result, bail};
use srv_core::host::{HostConfig, daemon};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const START_TIMEOUT: Duration = Duration::from_secs(30);
const SYSTEMD_UNIT: &str = "srv.service";
const LAUNCHD_LABEL: &str = "video.srv.host";

/// What the server needs from this shell, as services start with almost nothing. ffmpeg being in
/// `PATH` is the one that matters, as Homebrew's isn't anywhere a service would look.
fn carried_env() -> Vec<(&'static str, String)> {
    ["PATH", "XDG_CONFIG_HOME", "XDG_DATA_HOME"].into_iter().filter_map(|name| Some((name, env::var(name).ok()?))).collect()
}

fn home() -> Result<PathBuf> {
    env::var_os("HOME").map(PathBuf::from).context("HOME isn't set")
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let output = Command::new(program).args(args).output().with_context(|| format!("couldn't run {program}"))?;
    if !output.status.success() {
        bail!("`{program} {}` failed: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// The file that says how to run the server, whether it's there or not.
fn service_file() -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        return Ok(home()?.join("Library/LaunchAgents").join(format!("{LAUNCHD_LABEL}.plist")));
    }
    let config = env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().map(|home| home.join(".config")), |dir| Ok(PathBuf::from(dir)))?;
    Ok(config.join("systemd/user").join(SYSTEMD_UNIT))
}

/// Whether the service manager runs the server here, so it should be the one to start it.
pub fn installed() -> bool {
    cfg!(unix) && service_file().is_ok_and(|file| file.is_file())
}

/// Starts the server through the service manager, or restarts it if it's running.
pub async fn start(config: &HostConfig) -> Result<()> {
    if cfg!(target_os = "macos") {
        run("launchctl", &["kickstart", "-k", &launchd_target()?])?;
    } else {
        run("systemctl", &["--user", "restart", SYSTEMD_UNIT])?;
    }
    wait_until_running(config).await
}

async fn wait_until_running(config: &HostConfig) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < START_TIMEOUT {
        if daemon::local_status(config).await?.is_running() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    bail!("the server didn't start. See `srv-host server log`")
}

fn launchd_domain() -> Result<String> {
    let output = Command::new("id").arg("-u").output().context("couldn't run id")?;
    Ok(format!("gui/{}", String::from_utf8_lossy(&output.stdout).trim()))
}

fn launchd_target() -> Result<String> {
    Ok(format!("{}/{LAUNCHD_LABEL}", launchd_domain()?))
}

pub async fn install(config: &HostConfig) -> Result<()> {
    if cfg!(windows) {
        bail!("this doesn't work on Windows yet. `srv-host server start` runs the server until you restart");
    }
    let binary = daemon::find_binary(config)?;
    let binary = binary.canonicalize().unwrap_or(binary);
    if can_move(&binary) {
        println!("Careful: the server is at {}, which can change when npm or pnpm updates it, and then the service can't start. Run this again after updating, or install srv another way", binary.display());
    }
    let log = daemon::log_path(config)?;
    if let Some(folder) = log.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = service_file()?;
    fs::create_dir_all(file.parent().context("no folder for the service file")?)?;

    let environment = carried_env();
    if cfg!(target_os = "macos") {
        fs::write(&file, launchd_plist(&binary, &log, &environment)?)?;
        // It may be there from before, in which case this is the only way to change it.
        let _ = run("launchctl", &["bootout", &launchd_target()?]);
        run("launchctl", &["bootstrap", &launchd_domain()?, &file.to_string_lossy()])?;
    } else {
        fs::write(&file, systemd_unit(&binary, &log, &environment)?)?;
        run("systemctl", &["--user", "daemon-reload"]).context("couldn't reach systemd for this user. Use `srv-host server start` where there isn't one")?;
        run("systemctl", &["--user", "enable", SYSTEMD_UNIT])?;
        run("systemctl", &["--user", "restart", SYSTEMD_UNIT])?;
    }
    wait_until_running(config).await?;
    println!("The server is running at {}, and will be kept running by this system", daemon::local_url(config));

    if !cfg!(target_os = "macos") {
        // Otherwise it waits for you to log in, and stops when you log out.
        let user = env::var("USER").unwrap_or_default();
        if run("loginctl", &["enable-linger", &user]).is_err() {
            println!("To have it start when this machine does: sudo loginctl enable-linger {user}");
        }
    } else {
        println!("It starts when you log in to this Mac");
    }
    let ignored: Vec<_> = env::vars_os().filter_map(|(name, _)| name.into_string().ok()).filter(|name| name.starts_with("SRV_")).collect();
    if !ignored.is_empty() {
        println!("Settings in the environment don't apply to the service: {}. Use `srv-host config`", ignored.join(", "));
    }
    if config.server.port < 1024 && !cfg!(target_os = "macos") {
        println!("To let it use port {}: sudo setcap cap_net_bind_service=+ep {}", config.server.port, binary.display());
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    if !installed() {
        bail!("the server isn't installed as a service");
    }
    if cfg!(target_os = "macos") {
        let _ = run("launchctl", &["bootout", &launchd_target()?]);
        fs::remove_file(service_file()?)?;
    } else {
        run("systemctl", &["--user", "disable", "--now", SYSTEMD_UNIT])?;
        fs::remove_file(service_file()?)?;
        run("systemctl", &["--user", "daemon-reload"])?;
    }
    println!("The server has stopped, and won't start by itself. Nothing on this host was deleted");
    Ok(())
}

/// Whether a program belongs to a package manager that keeps versions in folders of their own.
fn can_move(binary: &Path) -> bool {
    binary.components().any(|part| part.as_os_str() == "node_modules")
}

/// A file holds one setting a line, so a line break in a value could add settings.
fn one_line(value: &str) -> Result<&str> {
    if value.contains(['\n', '\r']) {
        bail!("this has a line break, which a service can't use: {value:?}");
    }
    Ok(value)
}

/// `%` means something everywhere in a systemd unit.
fn systemd_quoted(value: &str) -> Result<String> {
    Ok(format!("\"{}\"", one_line(value)?.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%")))
}

fn systemd_unit(binary: &Path, log: &Path, environment: &[(&str, String)]) -> Result<String> {
    let mut unit = String::from(
        "[Unit]\nDescription=srv video host\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\n",
    );
    // `$` means something in the command, and only there.
    unit += &format!("ExecStart={}\n", systemd_quoted(&binary.to_string_lossy())?.replace('$', "$$"));
    for (name, value) in environment {
        unit += &format!("Environment={}\n", systemd_quoted(&format!("{name}={value}"))?);
    }
    // In the same place as a server started any other way, for `srv-host server log`.
    let log = one_line(&log.to_string_lossy())?.replace('%', "%%");
    unit += &format!("StandardOutput=append:{log}\nStandardError=append:{log}\n");
    // Stopping it on purpose isn't a failure.
    unit += "Restart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n";
    Ok(unit)
}

fn xml(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn launchd_plist(binary: &Path, log: &Path, environment: &[(&str, String)]) -> Result<String> {
    let log = xml(one_line(&log.to_string_lossy())?);
    let variables: String =
        environment.iter().map(|(name, value)| format!("    <key>{name}</key><string>{}</string>\n", xml(value))).collect();
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
  <key>EnvironmentVariables</key>
  <dict>
{variables}  </dict>
</dict>
</plist>
"#,
        xml(one_line(&binary.to_string_lossy())?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_programs_that_npm_moves() {
        assert!(can_move(Path::new("/usr/lib/node_modules/@srv-video/cli/node_modules/@srv-video/cli-linux-x64/srv-daemon")));
        for fine in ["/usr/local/bin/srv-daemon", "/home/me/.cargo/bin/srv-daemon", "/opt/my_node_modules/srv-daemon"] {
            assert!(!can_move(Path::new(fine)), "{fine}");
        }
    }

    #[test]
    fn systemd_units_say_what_they_mean() {
        let unit = systemd_unit(
            Path::new("/opt/my srv/srv-$daemon"),
            Path::new("/home/a/100%/daemon.log"),
            &[("PATH", "/usr/bin:/a\"b".into())],
        )
        .unwrap();
        assert!(unit.contains("ExecStart=\"/opt/my srv/srv-$$daemon\"\n"), "{unit}");
        assert!(unit.contains("Environment=\"PATH=/usr/bin:/a\\\"b\"\n"), "{unit}");
        assert!(unit.contains("StandardOutput=append:/home/a/100%%/daemon.log\n"), "{unit}");
        assert!(unit.contains("Restart=on-failure\n"), "{unit}");
    }

    /// Only checks the file, without starting anything. Skipped where there's no systemd.
    #[test]
    fn systemd_accepts_the_unit() {
        let dir = tempfile::tempdir().unwrap();
        let unit = dir.path().join("srv-test.service");
        let log = dir.path().join("daemon.log");
        fs::write(&unit, systemd_unit(Path::new("/bin/sh"), &log, &[("PATH", "/usr/bin:/bin".into())]).unwrap()).unwrap();
        let Ok(output) = Command::new("systemd-analyze").arg("verify").arg(&unit).output() else { return };
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && !errors.contains("srv-test.service"), "{errors}");
    }

    #[test]
    fn launchd_files_escape_what_they_contain() {
        let plist = launchd_plist(Path::new("/a&b/srv-daemon"), Path::new("/l<og"), &[("PATH", "/x>y".into())]).unwrap();
        assert!(plist.contains("<string>/a&amp;b/srv-daemon</string>"), "{plist}");
        assert!(plist.contains("<string>/l&lt;og</string>"), "{plist}");
        assert!(plist.contains("<key>PATH</key><string>/x&gt;y</string>"), "{plist}");
    }

    #[test]
    fn line_breaks_cant_add_settings() {
        let evil = Path::new("/a\nExecStartPre=/bin/evil");
        assert!(systemd_unit(evil, Path::new("/log"), &[]).is_err());
        assert!(launchd_plist(evil, Path::new("/log"), &[]).is_err());
        assert!(systemd_unit(Path::new("/a"), Path::new("/log"), &[("PATH", "a\nb".into())]).is_err());
    }
}
