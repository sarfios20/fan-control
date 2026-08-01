use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use log::warn;
use ratatui::prelude::*;
use ratatui::widgets::*;

use crate::config::{self, Config, FanTarget};
use crate::fan;
use crate::sensor;

const HISTORY_LEN: usize = 120;

struct FanState {
    name: String,
    temp_c: Option<f64>,
    speed_pct: u32,
    pwm_val: u32,
    rpm: Option<u32>,
    manual_override: Option<u32>,
    controllable: bool,
}

struct App {
    config: Config,
    config_path: std::path::PathBuf,
    fans: Vec<FanState>,
    selected: usize,
    temp_history: Vec<Vec<u64>>,
    last_applied_temp: HashMap<String, f64>,
    status: String,
}

impl App {
    fn new(config: Config, config_path: &Path) -> Self {
        let has_esp32_fans = config
            .fans
            .iter()
            .any(|fan| matches!(fan.target(), FanTarget::Esp32(_)));
        let fans: Vec<FanState> = config
            .fans
            .iter()
            .map(|fc| {
                let controllable = match fc.target() {
                    FanTarget::Sysfs(path) => fan::supports_manual_mode(Path::new(path)),
                    FanTarget::Esp32(_) => false,
                };
                FanState {
                    name: fc.name.clone(),
                    temp_c: None,
                    speed_pct: 0,
                    pwm_val: 0,
                    rpm: None,
                    manual_override: None,
                    controllable,
                }
            })
            .collect();
        let temp_history = vec![Vec::new(); fans.len()];
        Self {
            config,
            config_path: config_path.to_path_buf(),
            fans,
            selected: 0,
            temp_history,
            last_applied_temp: HashMap::new(),
            status: if has_esp32_fans {
                "Running; ESP32 fans are not yet supported and will be skipped".into()
            } else {
                "Running".into()
            },
        }
    }

    fn tick(&mut self) {
        let hysteresis = self.config.general.hysteresis_c;
        let mut cmd_cache = HashMap::new();

        for (i, fc) in self.config.fans.iter().enumerate() {
            let FanTarget::Sysfs(pwm_path) = fc.target() else {
                continue;
            };
            let fan = &mut self.fans[i];
            let temp_result = sensor::read_fan_temperature(fc, &mut cmd_cache);

            match temp_result {
                Ok(temp_c) => {
                    fan.temp_c = Some(temp_c);

                    // Update history
                    let hist = &mut self.temp_history[i];
                    hist.push(temp_c.round().max(0.0) as u64);
                    if hist.len() > HISTORY_LEN {
                        hist.remove(0);
                    }

                    if !fan.controllable {
                        // Fan doesn't support manual PWM — read-only
                        fan.speed_pct = fan::read_pwm(Path::new(pwm_path))
                            .map(|v| (v as f64 * 100.0 / 255.0).round() as u32)
                            .unwrap_or(0);
                        fan.pwm_val = fan::read_pwm(Path::new(pwm_path)).unwrap_or(0);
                    } else if let Some(override_pct) = fan.manual_override {
                        fan.speed_pct = override_pct;
                        fan.pwm_val = fan::pct_to_pwm(override_pct);
                        if let Err(e) = fan::set_pwm(Path::new(pwm_path), fan.pwm_val) {
                            self.status = format!("[{}] manual PWM error: {e}", fc.name);
                            fan.manual_override = None;
                        }
                        self.last_applied_temp.remove(&fc.name);
                    } else {
                        // Apply hysteresis
                        let should_update =
                            if let Some(&last) = self.last_applied_temp.get(&fc.name) {
                                (temp_c - last).abs() >= hysteresis
                            } else {
                                true
                            };

                        let speed_pct = config::interpolate_curve(&fc.curve, temp_c);
                        fan.speed_pct = speed_pct;
                        fan.pwm_val = fan::pct_to_pwm(speed_pct);

                        if should_update {
                            let _ = fan::set_pwm(Path::new(pwm_path), fan.pwm_val);
                            self.last_applied_temp.insert(fc.name.clone(), temp_c);
                        }
                    }
                }
                Err(e) => {
                    self.status = format!("[{}] sensor error: {e}", fc.name);
                    fan.temp_c = None;
                    if fan.controllable {
                        fan.speed_pct = 100;
                        fan.pwm_val = 255;
                        if let Err(e2) = fan::set_pwm(Path::new(pwm_path), 255) {
                            self.status = format!("[{}] PWM error: {e2}", fc.name);
                        }
                    }
                    self.last_applied_temp.remove(&fc.name);
                }
            }

            // Read RPM
            if let Some(rpm_path) = fan_rpm_path(pwm_path) {
                fan.rpm = fan::read_fan_rpm(&rpm_path).ok();
            }
        }
    }

    fn apply_selected_pwm(&mut self) {
        if let Some(pct) = self.fans[self.selected].manual_override {
            let pwm_val = fan::pct_to_pwm(pct);
            self.fans[self.selected].speed_pct = pct;
            self.fans[self.selected].pwm_val = pwm_val;
            let FanTarget::Sysfs(pwm_path) = self.config.fans[self.selected].target() else {
                self.status = "ESP32 fan control is not yet supported".into();
                return;
            };
            if let Err(e) = fan::set_pwm(Path::new(pwm_path), pwm_val) {
                self.status = format!("PWM write error: {e}");
            }
        }
    }

    fn reload_config(&mut self) {
        match Config::load(&self.config_path) {
            Ok(new_cfg) => {
                let old_overrides: HashMap<String, Option<u32>> = self
                    .fans
                    .iter()
                    .map(|f| (f.name.clone(), f.manual_override))
                    .collect();

                self.fans = new_cfg
                    .fans
                    .iter()
                    .map(|fc| {
                        let manual_override = old_overrides.get(&fc.name).copied().flatten();
                        let controllable = match fc.target() {
                            FanTarget::Sysfs(path) => {
                                fan::supports_manual_mode(Path::new(path))
                            }
                            FanTarget::Esp32(channel) => {
                                warn!(
                                    "[{}] ESP32 channel {channel:?} is not yet supported by the TUI; skipping",
                                    fc.name
                                );
                                false
                            }
                        };
                        FanState {
                            name: fc.name.clone(),
                            temp_c: None,
                            speed_pct: 0,
                            pwm_val: 0,
                            rpm: None,
                            manual_override,
                            controllable,
                        }
                    })
                    .collect();
                self.temp_history = vec![Vec::new(); self.fans.len()];
                if self.selected >= self.fans.len() {
                    self.selected = 0;
                }
                self.last_applied_temp.clear();
                self.config = new_cfg;
                self.status = if self
                    .config
                    .fans
                    .iter()
                    .any(|fan| matches!(fan.target(), FanTarget::Esp32(_)))
                {
                    "Config reloaded; ESP32 fans will be skipped".into()
                } else {
                    "Config reloaded".into()
                };
            }
            Err(e) => {
                self.status = format!("Reload failed: {e}");
            }
        }
    }
}

fn fan_rpm_path(pwm_path: &str) -> Option<std::path::PathBuf> {
    let path = Path::new(pwm_path);
    let filename = path.file_name()?.to_str()?;
    let idx = filename.strip_prefix("pwm")?;
    let parent = path.parent()?;
    let rpm_path = parent.join(format!("fan{idx}_input"));
    if rpm_path.exists() {
        Some(rpm_path)
    } else {
        None
    }
}

pub fn run(config_path: &Path) -> Result<()> {
    let config = Config::load(config_path)?;
    // Probe controllable fans before entering raw mode
    let controllable_paths: Vec<String> = config
        .fans
        .iter()
        .filter_map(|f| match f.target() {
            FanTarget::Sysfs(path) if fan::supports_manual_mode(Path::new(path)) => {
                Some(path.to_owned())
            }
            FanTarget::Sysfs(_) => None,
            FanTarget::Esp32(channel) => {
                warn!(
                    "[{}] ESP32 channel {channel:?} is not yet supported by the TUI; skipping",
                    f.name
                );
                None
            }
        })
        .collect();

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    crossterm::execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_app(&mut terminal, config, config_path);

    disable_raw_mode()?;
    crossterm::execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    for p in &controllable_paths {
        let _ = fan::restore_auto(Path::new(p));
    }

    result
}

fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    config: Config,
    config_path: &Path,
) -> Result<()> {
    let tick_rate = Duration::from_secs(config.general.interval_secs);
    let mut app = App::new(config, config_path);
    let mut last_tick = Instant::now();

    app.tick();

    loop {
        terminal.draw(|f| ui(f, &app))?;

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Up | KeyCode::Char('k') => {
                    if app.selected > 0 {
                        app.selected -= 1;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if app.selected + 1 < app.fans.len() {
                        app.selected += 1;
                    }
                }
                KeyCode::Char('m') => {
                    if !app.fans.is_empty() {
                        let fan = &mut app.fans[app.selected];
                        if matches!(app.config.fans[app.selected].target(), FanTarget::Esp32(_)) {
                            app.status =
                                format!("{}: ESP32 control is not yet supported", fan.name);
                        } else if !fan.controllable {
                            app.status = format!("{}: no manual control (BIOS only)", fan.name);
                        } else if fan.manual_override.is_none() {
                            fan.manual_override = Some(fan.speed_pct);
                            app.status = format!("{}: manual override ON", fan.name);
                            app.apply_selected_pwm();
                        }
                    }
                }
                KeyCode::Char('a') => {
                    if !app.fans.is_empty() {
                        let fan = &mut app.fans[app.selected];
                        fan.manual_override = None;
                        app.last_applied_temp
                            .remove(&app.config.fans[app.selected].name.clone());
                        app.status = format!("{}: auto mode", fan.name);
                    }
                }
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    if !app.fans.is_empty() {
                        let fan = &mut app.fans[app.selected];
                        if let Some(ref mut pct) = fan.manual_override {
                            *pct = (*pct + 5).min(100);
                            app.status = format!("{}: {}%", fan.name, pct);
                        }
                        app.apply_selected_pwm();
                    }
                }
                KeyCode::Char('-') => {
                    if !app.fans.is_empty() {
                        let fan = &mut app.fans[app.selected];
                        if let Some(ref mut pct) = fan.manual_override {
                            *pct = pct.saturating_sub(5);
                            app.status = format!("{}: {}%", fan.name, pct);
                        }
                        app.apply_selected_pwm();
                    }
                }
                KeyCode::Char('r') => {
                    app.reload_config();
                }
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            app.tick();
            last_tick = Instant::now();
        }
    }
}

fn temp_color(temp: f64) -> Color {
    if temp >= 70.0 {
        Color::Red
    } else if temp >= 50.0 {
        Color::Yellow
    } else {
        Color::Green
    }
}

fn ui(f: &mut Frame, app: &App) {
    let fan_table_height = app.fans.len() as u16 + 3; // rows + header + borders
    let chunks = Layout::vertical([
        Constraint::Length(3),                // title
        Constraint::Length(fan_table_height), // fan table
        Constraint::Min(6),                   // sparkline
        Constraint::Length(4),                // curve
        Constraint::Length(3),                // controls
    ])
    .split(f.area());

    // Title
    let title = Paragraph::new("fan-control")
        .style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .alignment(Alignment::Center)
        .block(Block::default().borders(Borders::ALL));
    f.render_widget(title, chunks[0]);

    // Fan table
    let header = Row::new(vec!["", "Fan", "Temp", "Speed", "PWM", "RPM", "Mode"]).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = app
        .fans
        .iter()
        .enumerate()
        .map(|(i, fan)| {
            let selected = if i == app.selected { "▸" } else { " " };
            let temp_str = fan
                .temp_c
                .map(|t| format!("{t:.1}°C"))
                .unwrap_or_else(|| "N/A".into());
            let temp_style = fan
                .temp_c
                .map(|t| Style::default().fg(temp_color(t)))
                .unwrap_or_default();
            let speed_str = format!("{}%", fan.speed_pct);
            let pwm_str = format!("{}/255", fan.pwm_val);
            let rpm_str = fan
                .rpm
                .map(|r| format!("{r}"))
                .unwrap_or_else(|| "N/A".into());
            let mode_str = if !fan.controllable {
                "BIOS"
            } else if fan.manual_override.is_some() {
                "MANUAL"
            } else {
                "auto"
            };
            let mode_style = if !fan.controllable {
                Style::default().fg(Color::DarkGray)
            } else if fan.manual_override.is_some() {
                Style::default().fg(Color::Magenta)
            } else {
                Style::default().fg(Color::Green)
            };

            let row_style = if i == app.selected {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };

            Row::new(vec![
                Cell::from(selected),
                Cell::from(fan.name.clone()),
                Cell::from(temp_str).style(temp_style),
                Cell::from(speed_str),
                Cell::from(pwm_str),
                Cell::from(rpm_str),
                Cell::from(mode_str).style(mode_style),
            ])
            .style(row_style)
        })
        .collect();

    let widths = [
        Constraint::Length(2),
        Constraint::Length(12),
        Constraint::Length(8),
        Constraint::Length(7),
        Constraint::Length(8),
        Constraint::Length(8),
        Constraint::Length(8),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(Block::default().title(" Fans ").borders(Borders::ALL));
    f.render_widget(table, chunks[1]);

    // Temperature sparkline for selected fan
    if app.selected < app.temp_history.len() {
        let data = &app.temp_history[app.selected];
        let fan_name = &app.fans[app.selected].name;
        let color = app.fans[app.selected]
            .temp_c
            .map(temp_color)
            .unwrap_or(Color::White);
        let sparkline = Sparkline::default()
            .block(
                Block::default()
                    .title(format!(" Temperature: {fan_name} "))
                    .borders(Borders::ALL),
            )
            .data(data)
            .max(100)
            .style(Style::default().fg(color));
        f.render_widget(sparkline, chunks[2]);
    }

    // Curve for selected fan
    if app.selected < app.config.fans.len() {
        let fc = &app.config.fans[app.selected];
        let curve_parts: Vec<String> = fc
            .curve
            .iter()
            .map(|p| format!("{}°C={}%", p.temp_c, p.speed_pct))
            .collect();
        let curve_text = curve_parts.join("  ->  ");
        let curve = Paragraph::new(curve_text)
            .block(
                Block::default()
                    .title(format!(" Curve: {} ", fc.name))
                    .borders(Borders::ALL),
            )
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: false });
        f.render_widget(curve, chunks[3]);
    }

    // Controls + status
    let controls = Paragraph::new(Line::from(vec![
        Span::styled(" q ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Quit  "),
        Span::styled(" ↑↓ ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Select  "),
        Span::styled(" m ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Manual  "),
        Span::styled(" a ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Auto  "),
        Span::styled(" +/- ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Speed  "),
        Span::styled(" r ", Style::default().fg(Color::Black).bg(Color::White)),
        Span::raw(" Reload  "),
        Span::styled(
            format!("  {}", &app.status),
            Style::default().fg(Color::DarkGray),
        ),
    ]))
    .block(Block::default().borders(Borders::ALL))
    .alignment(Alignment::Center);
    f.render_widget(controls, chunks[4]);
}
