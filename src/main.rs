mod cli;
mod config;
mod control;
// The controller is configured now and will be wired into the control loop next.
#[allow(dead_code)]
mod esp32;
mod fan;
mod sensor;
mod tui;

use std::fs;
use std::path::Path;
use std::process;

use anyhow::Result;
use clap::Parser;
use log::error;

use cli::{Cli, Command};

const PID_FILE: &str = "/run/fan-control.pid";

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::List => cmd_list()?,
        Command::Run { config } => {
            init_logger("info");
            control::run_loop(&config)?;
        }
        Command::Daemon { config } => cmd_daemon(&config)?,
        Command::Tui { config } => tui::run(&config)?,
    }

    Ok(())
}

fn init_logger(default_level: &str) {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_level))
        .init();
}

fn cmd_daemon(config_path: &Path) -> Result<()> {
    // Validate config before forking
    let cfg = config::Config::load(config_path)?;
    let log_level = cfg.general.log_level.clone();
    drop(cfg);

    // Check if already running
    if let Ok(pid_str) = fs::read_to_string(PID_FILE)
        && let Ok(pid) = pid_str.trim().parse::<u32>()
    {
        let proc_path = format!("/proc/{pid}");
        if Path::new(&proc_path).exists() {
            anyhow::bail!("fan-control is already running (PID {pid})");
        }
        // Stale PID file, will be overwritten
    }

    // Fork to background
    match unsafe { libc::fork() } {
        -1 => anyhow::bail!("fork failed"),
        0 => {
            // Child process — become session leader
            unsafe { libc::setsid() };

            init_logger(&log_level);

            // Write PID file
            let pid = process::id();
            if let Err(e) = fs::write(PID_FILE, pid.to_string()) {
                error!("Failed to write PID file: {e}");
                // Continue anyway, not fatal
            }

            let result = control::run_loop(config_path);

            // Clean up PID file
            let _ = fs::remove_file(PID_FILE);

            if let Err(e) = result {
                error!("fan-control daemon error: {e}");
                process::exit(1);
            }
        }
        child_pid => {
            println!("fan-control daemon started (PID {child_pid})");
        }
    }

    Ok(())
}

fn cmd_list() -> Result<()> {
    println!("=== Temperature Sensors ===\n");

    let sensors = sensor::discover_sensors()?;
    if sensors.is_empty() {
        println!("  No sensors found.");
    } else {
        for s in &sensors {
            let label = s
                .label
                .as_deref()
                .map(|l| format!(" ({l})"))
                .unwrap_or_default();
            let temp = s
                .current_temp_c
                .map(|t| format!("{t:.1} °C"))
                .unwrap_or_else(|| "N/A".into());
            println!("  [{}{}] {} -> {}", s.hwmon_name, label, s.path, temp);
        }
    }

    println!("\n=== Fans ===\n");

    let fans = fan::discover_fans()?;
    if fans.is_empty() {
        println!("  No fans found.");
    } else {
        for f in &fans {
            let rpm = f
                .current_rpm
                .map(|r| format!("{r} RPM"))
                .unwrap_or_else(|| "N/A".into());
            let pwm = f
                .current_pwm
                .map(|p| format!("{p}/255"))
                .unwrap_or_else(|| "N/A".into());
            let mode = match f.mode {
                Some(0) => "off",
                Some(1) => "manual",
                Some(2) => "auto",
                _ => "unknown",
            };
            println!(
                "  [{}] {} -> PWM: {}, Speed: {}, Mode: {}",
                f.hwmon_name, f.pwm_path, pwm, rpm, mode
            );
        }
    }

    Ok(())
}
