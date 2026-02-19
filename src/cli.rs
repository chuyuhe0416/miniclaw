use clap::{Parser, Subcommand};

/// MiniClaw - Lightweight AI Gateway
#[derive(Debug, Parser)]
#[command(name = "miniclaw", version, about)]
pub struct Cli {
    /// Path to config.toml
    #[arg(long, global = true)]
    pub config: Option<std::path::PathBuf>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Run the Telegram bot daemon (existing behavior)
    Daemon {
        /// Override workspace directory (defaults to config.workspace)
        #[arg(long)]
        workspace: Option<std::path::PathBuf>,
    },

    /// Interactively create ~/.miniclaw with config.toml + secrets.toml
    Init {
        /// Workspace directory to initialize (default: ~/.miniclaw)
        #[arg(long)]
        workspace: Option<std::path::PathBuf>,

        /// Overwrite existing config files if present
        #[arg(long)]
        force: bool,
    },

    /// OAuth authentication management
    Auth {
        #[command(subcommand)]
        command: AuthCommands,
    },

    /// Run basic self-checks (config, secrets permissions, write access)
    Doctor {
        /// Workspace directory to check (defaults to config.workspace or ~/.miniclaw)
        #[arg(long)]
        workspace: Option<std::path::PathBuf>,
    },

    /// Install systemd unit (copies binary to /usr/local/bin and writes /etc/systemd/system)
    InstallSystemd {
        /// User to run the service as (default: current user)
        #[arg(long)]
        user: Option<String>,

        /// Enable and start the service after installing
        #[arg(long)]
        enable_now: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthCommands {
    /// Login with a provider OAuth flow
    Login {
        /// Provider: openai-codex | gemini-cli | github-copilot
        provider: String,
    },
    /// Show OAuth status for supported providers
    Status,
    /// Remove OAuth credentials for one provider
    Logout {
        /// Provider: openai-codex | gemini-cli | github-copilot
        provider: String,
    },
}
pub fn default_workspace_dir() -> std::path::PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    home.join(".miniclaw")
}

pub fn default_config_path() -> std::path::PathBuf {
    default_workspace_dir().join("config.toml")
}
