//! The serial connection. It runs in its own thread, because opening a
//! Bluetooth port can block for many seconds, and reconnects on its own.

use crate::settings::{Flow, Parity, PortSettings};
use chrono::{DateTime, Local};
use serialport::{SerialPort, SerialPortBuilder};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

const READ_TIMEOUT: Duration = Duration::from_millis(50);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const RETRY_DELAY: Duration = Duration::from_millis(1500);
const CHUNK: usize = 256;

pub enum Command {
    Send(Vec<u8>),
    Lines { dtr: bool, rts: bool },
    CancelSend,
    Stop,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Connecting,
    Connected,
    /// Waiting for the device to come back.
    Reconnecting(String),
    Stopped(Option<String>),
}

pub enum Message {
    State(DateTime<Local>, State),
    Rx(DateTime<Local>, Vec<u8>),
    Tx(DateTime<Local>, Vec<u8>),
    Info(DateTime<Local>, String),
    /// Bytes still waiting to be written.
    Pending(usize),
}

pub struct Link {
    commands: Sender<Command>,
    pub messages: Receiver<Message>,
}

impl Link {
    /// `wake` is called whenever a message is waiting, to redraw the window.
    pub fn open(port: String, settings: PortSettings, wake: impl Fn() + Send + 'static) -> Self {
        let (commands, command_rx) = channel();
        let (message_tx, messages) = channel();
        std::thread::spawn(move || {
            let worker = Worker { port, settings, commands: command_rx, out: message_tx, wake: Box::new(wake) };
            worker.run();
        });
        Self { commands, messages }
    }

    pub fn send(&self, command: Command) {
        // A failure only means that the thread has already ended.
        let _ = self.commands.send(command);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.send(Command::Stop);
    }
}

struct Worker {
    port: String,
    settings: PortSettings,
    commands: Receiver<Command>,
    out: Sender<Message>,
    wake: Box<dyn Fn() + Send>,
}

/// Why the connected phase ended.
enum End {
    Stop,
    Lost(String),
    Silent,
}

pub fn builder(port: &str, s: &PortSettings) -> SerialPortBuilder {
    serialport::new(port, s.baud)
        .data_bits(match s.data_bits {
            5 => serialport::DataBits::Five,
            6 => serialport::DataBits::Six,
            7 => serialport::DataBits::Seven,
            _ => serialport::DataBits::Eight,
        })
        .parity(match s.parity {
            Parity::None => serialport::Parity::None,
            Parity::Odd => serialport::Parity::Odd,
            Parity::Even => serialport::Parity::Even,
        })
        .stop_bits(if s.stop_bits == 2 { serialport::StopBits::Two } else { serialport::StopBits::One })
        .flow_control(match s.flow {
            Flow::None => serialport::FlowControl::None,
            Flow::XonXoff => serialport::FlowControl::Software,
            Flow::RtsCts => serialport::FlowControl::Hardware,
        })
        .timeout(READ_TIMEOUT)
}

impl Worker {
    fn emit(&self, message: Message) {
        if self.out.send(message).is_ok() {
            (self.wake)();
        }
    }

    fn state(&self, state: State) {
        self.emit(Message::State(Local::now(), state));
    }

    fn open(&self) -> serialport::Result<Box<dyn SerialPort>> {
        let mut port = builder(&self.port, &self.settings).open()?;
        // Some virtual ports do not support the control lines; that is not an error.
        let _ = port.write_data_terminal_ready(self.settings.dtr);
        if self.settings.flow != Flow::RtsCts {
            let _ = port.write_request_to_send(self.settings.rts);
        }
        Ok(port)
    }

    fn run(mut self) {
        self.state(State::Connecting);
        // Set while a port that was reopened after silence has not sent anything yet,
        // so that a switched-off device does not fill the log with retries.
        let mut silent = false;
        loop {
            match self.open() {
                Ok(port) => {
                    if !silent {
                        self.state(State::Connected);
                    }
                    match self.connected(port, &mut silent) {
                        End::Stop => break,
                        End::Lost(why) => {
                            silent = false;
                            if !self.settings.auto_reconnect {
                                self.state(State::Stopped(Some(why)));
                                return;
                            }
                            self.state(State::Reconnecting(why));
                        }
                        End::Silent => {
                            if !silent {
                                self.state(State::Reconnecting(format!(
                                    "no data for {} s",
                                    self.settings.silence_timeout_s
                                )));
                                silent = true;
                            }
                        }
                    }
                }
                Err(e) => {
                    if !self.settings.auto_reconnect {
                        self.state(State::Stopped(Some(e.to_string())));
                        return;
                    }
                    // Repeats of the same state are filtered by the receiver.
                    silent = false;
                    self.state(State::Reconnecting(e.to_string()));
                }
            }
            if !self.pause(RETRY_DELAY) {
                break;
            }
        }
        self.state(State::Stopped(None));
    }

    /// Waits before the next attempt. Returns false when asked to stop.
    fn pause(&mut self, how_long: Duration) -> bool {
        let until = Instant::now() + how_long;
        loop {
            let Some(left) = until.checked_duration_since(Instant::now()) else { return true };
            match self.commands.recv_timeout(left) {
                Ok(Command::Stop) => return false,
                Ok(Command::Lines { dtr, rts }) => {
                    self.settings.dtr = dtr;
                    self.settings.rts = rts;
                }
                Ok(Command::Send(_)) => {
                    self.emit(Message::Info(Local::now(), "Not connected - nothing was sent".into()));
                }
                Ok(Command::CancelSend) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return true,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    fn connected(&mut self, mut port: Box<dyn SerialPort>, silent: &mut bool) -> End {
        let mut buf = [0u8; 4096];
        let mut outgoing: Vec<u8> = Vec::new();
        let mut sent = 0;
        let mut last_data = Instant::now();
        loop {
            loop {
                match self.commands.try_recv() {
                    Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return End::Stop,
                    Ok(Command::Send(bytes)) => {
                        outgoing.extend(bytes);
                        self.emit(Message::Pending(outgoing.len() - sent));
                    }
                    Ok(Command::CancelSend) => {
                        outgoing.clear();
                        sent = 0;
                        self.emit(Message::Pending(0));
                    }
                    Ok(Command::Lines { dtr, rts }) => {
                        self.settings.dtr = dtr;
                        self.settings.rts = rts;
                        let _ = port.write_data_terminal_ready(dtr);
                        if self.settings.flow != Flow::RtsCts {
                            let _ = port.write_request_to_send(rts);
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }

            if sent < outgoing.len() {
                let end = (sent + CHUNK).min(outgoing.len());
                // 12 bit times per byte is the worst case.
                let needed = Duration::from_secs((CHUNK as u64 * 12).div_ceil(self.settings.baud.max(1) as u64));
                let _ = port.set_timeout(WRITE_TIMEOUT + needed);
                let result = port.write(&outgoing[sent..end]);
                let _ = port.set_timeout(READ_TIMEOUT);
                match result {
                    Ok(n) if n > 0 => {
                        self.emit(Message::Tx(Local::now(), outgoing[sent..sent + n].to_vec()));
                        sent += n;
                        if sent == outgoing.len() {
                            outgoing.clear();
                            sent = 0;
                        }
                        self.emit(Message::Pending(outgoing.len() - sent));
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                        self.emit(Message::Info(
                            Local::now(),
                            "Write timed out (flow control?) - send cancelled".into(),
                        ));
                        outgoing.clear();
                        sent = 0;
                        self.emit(Message::Pending(0));
                    }
                    Err(e) => return End::Lost(format!("write failed: {e}")),
                }
            }

            match port.read(&mut buf) {
                Ok(n) if n > 0 => {
                    last_data = Instant::now();
                    if *silent {
                        *silent = false;
                        self.state(State::Connected);
                    }
                    self.emit(Message::Rx(Local::now(), buf[..n].to_vec()));
                }
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => return End::Lost(format!("read failed: {e}")),
            }
            // Fails as soon as a USB adapter is unplugged.
            if let Err(e) = port.bytes_to_read() {
                return End::Lost(format!("port gone: {e}"));
            }
            let limit = self.settings.silence_timeout_s;
            if limit > 0 && self.settings.auto_reconnect && last_data.elapsed() >= Duration::from_secs(limit.into()) {
                return End::Silent;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a device that sends regularly, e.g. `TERMOLINE_PORT=COM7`. Sends nothing.
    /// The 1 s silence limit forces the port to be closed and reopened.
    #[test]
    #[ignore = "needs hardware"]
    fn reopens_after_silence_and_receives_again() {
        let port = std::env::var("TERMOLINE_PORT").expect("TERMOLINE_PORT");
        let settings = PortSettings { silence_timeout_s: 1, ..PortSettings::default() };
        let link = Link::open(port, settings, || {});
        let start = Instant::now();
        let (mut reopened, mut resumed) = (0, 0);
        while start.elapsed() < Duration::from_secs(30) {
            let Ok(message) = link.messages.recv_timeout(Duration::from_millis(200)) else { continue };
            let t = start.elapsed().as_secs_f32();
            match message {
                Message::State(_, state) => {
                    println!("{t:5.1}s {state:?}");
                    match state {
                        State::Reconnecting(_) => reopened += 1,
                        State::Connected if reopened > 0 => resumed += 1,
                        _ => {}
                    }
                }
                Message::Rx(_, bytes) => println!("{t:5.1}s RX {:?}", String::from_utf8_lossy(&bytes)),
                _ => {}
            }
        }
        assert!(reopened > 0 && resumed > 0, "reopened {reopened}, resumed {resumed}");
    }
}
