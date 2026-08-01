use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use log::debug;

const DEFAULT_PORT: &str = "/dev/ttyUSB0";
const IO_TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

pub struct Esp32 {
    fd: RawFd,
}

impl Esp32 {
    /// Open the port and clear DTR/RTS. Defaults to `/dev/ttyUSB0`.
    pub fn open(path: Option<&str>) -> Result<Self> {
        let path = path.unwrap_or(DEFAULT_PORT);
        let c_path = CString::new(path).context("serial port path contains a NUL byte")?;
        let fd = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error())
                .with_context(|| format!("failed to open serial port {path}"));
        }

        let port = Self { fd };
        port.configure()
            .with_context(|| format!("failed to configure serial port {path}"))?;
        Ok(port)
    }

    /// Send `PCT:<fan>:<pct>` and return the duty reported by the ESP32.
    pub fn set_pct(&mut self, fan: &str, pct: u32) -> Result<u32> {
        validate_fan(fan)?;
        let reply = self.command(&format!("PCT:{fan}:{}", pct.min(100)))?;
        reply
            .parse()
            .with_context(|| format!("invalid duty in ESP32 reply: {reply:?}"))
    }

    /// Read all fan duties as `(name, duty)` pairs.
    pub fn get_all(&mut self) -> Result<Vec<(String, u32)>> {
        let reply = self.command("GET")?;
        reply
            .split(',')
            .map(|entry| {
                let (name, duty) = entry
                    .split_once('=')
                    .with_context(|| format!("invalid ESP32 fan entry: {entry:?}"))?;
                validate_fan(name)?;
                let duty = duty
                    .parse()
                    .with_context(|| format!("invalid duty in ESP32 fan entry: {entry:?}"))?;
                Ok((name.to_string(), duty))
            })
            .collect()
    }

    fn configure(&self) -> Result<()> {
        let mut termios = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(self.fd, &mut termios) } < 0 {
            return Err(io::Error::last_os_error()).context("tcgetattr failed");
        }

        unsafe { libc::cfmakeraw(&mut termios) };
        if unsafe { libc::cfsetispeed(&mut termios, libc::B115200) } < 0 {
            return Err(io::Error::last_os_error()).context("cfsetispeed failed");
        }
        if unsafe { libc::cfsetospeed(&mut termios, libc::B115200) } < 0 {
            return Err(io::Error::last_os_error()).context("cfsetospeed failed");
        }
        termios.c_cflag |= libc::CLOCAL | libc::CREAD | libc::CS8;
        termios.c_cflag &= !(libc::CRTSCTS | libc::HUPCL | libc::CSTOPB | libc::PARENB);

        if unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &termios) } < 0 {
            return Err(io::Error::last_os_error()).context("tcsetattr failed");
        }

        // CP210x DTR and RTS drive ESP32 reset and bootloader pins. They must
        // remain deasserted or the controller can be held permanently in reset.
        let modem_lines: libc::c_int = libc::TIOCM_DTR | libc::TIOCM_RTS;
        if unsafe { libc::ioctl(self.fd, libc::TIOCMBIC, &modem_lines) } < 0 {
            return Err(io::Error::last_os_error()).context("failed to clear DTR/RTS");
        }

        Ok(())
    }

    fn command(&mut self, command: &str) -> Result<String> {
        if unsafe { libc::tcflush(self.fd, libc::TCIOFLUSH) } < 0 {
            return Err(io::Error::last_os_error()).context("failed to flush serial port");
        }

        debug!("ESP32 command: {command}");
        let mut bytes = command.as_bytes().to_vec();
        bytes.push(b'\n');
        self.write_with_timeout(&bytes)?;
        let reply = self.read_line()?;

        if let Some(message) = reply.strip_prefix("ERR:") {
            anyhow::bail!("{message}");
        }
        reply
            .strip_prefix("OK:")
            .map(str::to_owned)
            .with_context(|| format!("unexpected ESP32 reply: {reply:?}"))
    }

    fn write_with_timeout(&self, mut bytes: &[u8]) -> Result<()> {
        let deadline = Instant::now() + IO_TIMEOUT;
        while !bytes.is_empty() {
            let written = unsafe { libc::write(self.fd, bytes.as_ptr().cast(), bytes.len()) };
            if written > 0 {
                bytes = &bytes[written as usize..];
                continue;
            }
            if written < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::WouldBlock
                    && error.kind() != io::ErrorKind::Interrupted
                {
                    return Err(error).context("failed to write ESP32 command");
                }
            }
            if Instant::now() >= deadline {
                anyhow::bail!("timed out writing ESP32 command");
            }
            thread::sleep(POLL_INTERVAL);
        }
        Ok(())
    }

    fn read_line(&self) -> Result<String> {
        let deadline = Instant::now() + IO_TIMEOUT;
        let mut line = Vec::new();
        let mut buffer = [0_u8; 256];

        loop {
            let count = unsafe { libc::read(self.fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if count > 0 {
                line.extend_from_slice(&buffer[..count as usize]);
                if let Some(newline) = line.iter().position(|byte| *byte == b'\n') {
                    line.truncate(newline);
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return String::from_utf8(line).context("ESP32 reply is not valid ASCII/UTF-8");
                }
            } else if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::WouldBlock
                    && error.kind() != io::ErrorKind::Interrupted
                {
                    return Err(error).context("failed to read ESP32 reply");
                }
            }

            if Instant::now() >= deadline {
                anyhow::bail!("timed out waiting for ESP32 reply");
            }
            thread::sleep(POLL_INTERVAL);
        }
    }
}

impl Drop for Esp32 {
    fn drop(&mut self) {
        unsafe { libc::close(self.fd) };
    }
}

fn validate_fan(fan: &str) -> Result<()> {
    anyhow::ensure!(
        matches!(fan, "case" | "cpu" | "gpu"),
        "invalid ESP32 fan name: {fan:?}"
    );
    Ok(())
}
