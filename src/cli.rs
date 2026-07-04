use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "fan-control",
    about = "Control PC fans based on sensor temperatures"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// List detected temperature sensors and fans
    List,
    /// Run fan control with the given configuration
    Run {
        /// Path to TOML configuration file
        #[arg(short, long)]
        config: PathBuf,
    },
    /// Run as a background daemon
    Daemon {
        /// Path to TOML configuration file
        #[arg(short, long)]
        config: PathBuf,
    },
    /// Interactive terminal dashboard
    Tui {
        /// Path to TOML configuration file
        #[arg(short, long)]
        config: PathBuf,
    },
}
