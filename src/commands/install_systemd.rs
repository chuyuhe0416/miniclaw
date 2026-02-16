use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;

use crate::cli::{default_config_path, default_workspace_dir};

pub async fn run(user: Option<String>, enable_now: bool) -> Result<()> {
    // must be root
    #[cfg(unix)]
    {
        if unsafe { libc::geteuid() } != 0 {
            return Err(anyhow!("install-systemd must be run as root"));
        }
    }

    let exe = std::env::current_exe().context("resolve current executable")?;
    let target_bin = PathBuf::from("/usr/local/bin/miniclaw");
    tokio::fs::copy(&exe, &target_bin)
        .await
        .with_context(|| format!("copy {} -> {}", exe.display(), target_bin.display()))?;

    // Ensure executable bit
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(&target_bin)?.permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&target_bin, perm)?;
    }

    let run_user = user.or_else(|| std::env::var("SUDO_USER").ok())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "root".to_string());
    let workspace = default_workspace_dir();
    let config_path = default_config_path();

    let unit = format!(
        r#"[Unit]
Description=MiniClaw Telegram Bot
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User={run_user}
WorkingDirectory={workdir}
ExecStart={bin} daemon --config {config}
Restart=on-failure
RestartSec=3
Environment=RUST_LOG=miniclaw=info

[Install]
WantedBy=multi-user.target
"#,
        run_user = run_user,
        workdir = workspace.display(),
        bin = target_bin.display(),
        config = config_path.display(),
    );

    let service_path = PathBuf::from("/etc/systemd/system/miniclaw.service");
    tokio::fs::write(&service_path, unit)
        .await
        .with_context(|| format!("write {}", service_path.display()))?;

    // systemctl daemon-reload
    let status = tokio::process::Command::new("systemctl")
        .arg("daemon-reload")
        .status()
        .await?;
    if !status.success() {
        return Err(anyhow!("systemctl daemon-reload failed"));
    }

    if enable_now {
        let status = tokio::process::Command::new("systemctl")
            .arg("enable")
            .arg("--now")
            .arg("miniclaw.service")
            .status()
            .await?;
        if !status.success() {
            return Err(anyhow!("systemctl enable --now failed"));
        }
    }

    Ok(())
}
