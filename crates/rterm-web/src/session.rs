use std::{
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use rterm_pty::{PtyCommand, PtyExitStatus, PtySession, PtySize};
use tokio::sync::mpsc as async_mpsc;

use crate::protocol::TerminalDimensions;

pub const INPUT_QUEUE_CAPACITY: usize = 64;
pub const CONTROL_QUEUE_CAPACITY: usize = 32;
// Give ConPTY room for a burst without increasing the per-session payload
// budget. Other backends commonly return short reads even for full screens.
pub const READ_CHUNK_BYTES: usize = if cfg!(windows) { 32 * 1024 } else { 8192 };
pub const OUTPUT_QUEUE_CAPACITY: usize = 4 * 1024 * 1024 / READ_CHUNK_BYTES;
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(750);
pub const READER_DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum SessionEvent {
    Output(Vec<u8>),
    Exit(PtyExitStatus),
    Error {
        code: &'static str,
        message: &'static str,
        fatal: bool,
    },
}

#[derive(Debug)]
enum SessionControl {
    Resize(PtySize),
    Close,
    #[cfg(windows)]
    ChildExited,
}

struct SessionSignals {
    input: mpsc::SyncSender<Vec<u8>>,
    control: mpsc::SyncSender<SessionControl>,
    closing: AtomicBool,
}

impl SessionSignals {
    fn new() -> (
        Arc<Self>,
        mpsc::Receiver<Vec<u8>>,
        mpsc::Receiver<SessionControl>,
    ) {
        let (input, input_rx) = bounded_input_queue();
        let (control, control_rx) = bounded_control_queue();
        let shared = Arc::new(Self {
            input,
            control,
            closing: AtomicBool::new(false),
        });
        (shared, input_rx, control_rx)
    }

    fn stop_writer(&self) {
        if !self.closing.swap(true, Ordering::AcqRel) {
            // Wake a blocking recv. A full queue already guarantees a wakeup,
            // and the consumer checks closing before writing any queued bytes.
            let _ = self.input.try_send(Vec::new());
        }
    }

    fn request_close(&self) {
        self.stop_writer();
        let _ = self.control.try_send(SessionControl::Close);
    }
}

pub struct WebPtySession {
    signals: Arc<SessionSignals>,
    events: async_mpsc::Receiver<SessionEvent>,
}

impl WebPtySession {
    /// Starts a bounded PTY worker group for the configured command and size.
    ///
    /// # Errors
    ///
    /// Returns the PTY error when the operating-system terminal cannot be
    /// created or its reader/writer cannot be acquired.
    pub fn spawn(
        command: &PtyCommand,
        dimensions: TerminalDimensions,
    ) -> Result<Self, rterm_pty::PtyError> {
        let size = PtySize::try_new(dimensions.cols, dimensions.rows)?;
        let mut pty = PtySession::spawn(command, size)?;
        let reader = match pty.take_reader() {
            Ok(reader) => reader,
            Err(error) => {
                drop(pty);
                return Err(error);
            }
        };
        let writer = match pty.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                drop(pty);
                return Err(error);
            }
        };

        let (signals, input_rx, control_rx) = SessionSignals::new();
        let (events_tx, events) = async_mpsc::channel(OUTPUT_QUEUE_CAPACITY);
        let (reader_done_tx, reader_done_rx) = mpsc::sync_channel(1);
        // Install the drop guard before any worker can start blocking. It
        // also wakes existing workers if starting a later one unwinds.
        let session = Self {
            signals: Arc::clone(&signals),
            events,
        };
        spawn_reader(
            reader,
            events_tx.clone(),
            reader_done_tx,
            Arc::clone(&signals),
        );
        spawn_writer(writer, input_rx, events_tx.clone(), Arc::clone(&signals));
        spawn_supervisor(pty, control_rx, events_tx, reader_done_rx, signals);

        Ok(session)
    }

    /// Enqueues terminal input without waiting for a slow writer.
    ///
    /// # Errors
    ///
    /// Returns `Full` when the bounded input queue is saturated or `Closed`
    /// after the session has begun shutting down.
    pub fn try_send_input(&self, bytes: Vec<u8>) -> Result<(), InputSendError> {
        if self.signals.closing.load(Ordering::Acquire) {
            return Err(InputSendError::Closed);
        }
        try_enqueue_input(&self.signals.input, bytes)
    }

    /// Enqueues a validated terminal resize without blocking the WebSocket task.
    ///
    /// # Errors
    ///
    /// Returns `Invalid`, `Full`, or `Closed` when the resize cannot be queued.
    pub fn try_resize(&self, dimensions: TerminalDimensions) -> Result<(), ResizeSendError> {
        if self.signals.closing.load(Ordering::Acquire) {
            return Err(ResizeSendError::Closed);
        }
        try_enqueue_resize(&self.signals.control, dimensions)
    }

    pub fn request_close(&self) {
        self.signals.request_close();
    }

    pub fn events(&mut self) -> &mut async_mpsc::Receiver<SessionEvent> {
        &mut self.events
    }
}

fn bounded_input_queue() -> (mpsc::SyncSender<Vec<u8>>, mpsc::Receiver<Vec<u8>>) {
    mpsc::sync_channel(INPUT_QUEUE_CAPACITY)
}

fn bounded_control_queue() -> (
    mpsc::SyncSender<SessionControl>,
    mpsc::Receiver<SessionControl>,
) {
    mpsc::sync_channel(CONTROL_QUEUE_CAPACITY)
}

fn try_enqueue_input(
    sender: &mpsc::SyncSender<Vec<u8>>,
    bytes: Vec<u8>,
) -> Result<(), InputSendError> {
    sender.try_send(bytes).map_err(|error| match error {
        mpsc::TrySendError::Full(_) => InputSendError::Full,
        mpsc::TrySendError::Disconnected(_) => InputSendError::Closed,
    })
}

fn try_enqueue_resize(
    sender: &mpsc::SyncSender<SessionControl>,
    dimensions: TerminalDimensions,
) -> Result<(), ResizeSendError> {
    let size =
        PtySize::try_new(dimensions.cols, dimensions.rows).map_err(|_| ResizeSendError::Invalid)?;
    sender
        .try_send(SessionControl::Resize(size))
        .map_err(|error| match error {
            mpsc::TrySendError::Full(_) => ResizeSendError::Full,
            mpsc::TrySendError::Disconnected(_) => ResizeSendError::Closed,
        })
}

impl Drop for WebPtySession {
    fn drop(&mut self) {
        self.request_close();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSendError {
    Full,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeSendError {
    Invalid,
    Full,
    Closed,
}

fn spawn_reader(
    mut reader: Box<dyn Read + Send>,
    events: async_mpsc::Sender<SessionEvent>,
    done: mpsc::SyncSender<()>,
    signals: Arc<SessionSignals>,
) {
    thread::Builder::new()
        .name("rterm-web-pty-reader".to_owned())
        .spawn(move || {
            let mut buffer = vec![0_u8; READ_CHUNK_BYTES];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if events
                            .blocking_send(SessionEvent::Output(buffer[..count].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        signals.request_close();
                        let _ = events.blocking_send(SessionEvent::Error {
                            code: "PTY_READ_FAILED",
                            message: "terminal output could not be read",
                            fatal: true,
                        });
                        break;
                    }
                }
            }
            let _ = done.send(());
        })
        .expect("PTY reader worker must spawn");
}

fn spawn_writer(
    mut writer: Box<dyn Write + Send>,
    input: mpsc::Receiver<Vec<u8>>,
    events: async_mpsc::Sender<SessionEvent>,
    signals: Arc<SessionSignals>,
) {
    thread::Builder::new()
        .name("rterm-web-pty-writer".to_owned())
        .spawn(move || {
            while let Ok(bytes) = input.recv() {
                if signals.closing.load(Ordering::Acquire) {
                    break;
                }
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    signals.request_close();
                    let _ = events.blocking_send(SessionEvent::Error {
                        code: "PTY_WRITE_FAILED",
                        message: "terminal input could not be written",
                        fatal: true,
                    });
                    break;
                }
            }
        })
        .expect("PTY writer worker must spawn");
}

fn resize(pty: &mut PtySession, size: PtySize, events: &async_mpsc::Sender<SessionEvent>) {
    if pty.resize(size).is_err() {
        let _ = events.blocking_send(SessionEvent::Error {
            code: "PTY_RESIZE_FAILED",
            message: "terminal size could not be changed",
            fatal: false,
        });
    }
}

fn status_failed(events: &async_mpsc::Sender<SessionEvent>) {
    let _ = events.blocking_send(SessionEvent::Error {
        code: "PTY_STATUS_FAILED",
        message: "terminal process status could not be read",
        fatal: true,
    });
}

#[cfg(windows)]
fn supervise(
    pty: &mut PtySession,
    control: &mpsc::Receiver<SessionControl>,
    events: &async_mpsc::Sender<SessionEvent>,
    signals: &SessionSignals,
) -> Option<PtyExitStatus> {
    // Wake the supervisor even on a failed wait or an unwinding worker.
    // A full queue already guarantees another control turn.
    struct WakeOnExit(mpsc::SyncSender<SessionControl>);
    impl Drop for WakeOnExit {
        fn drop(&mut self) {
            let _ = self.0.try_send(SessionControl::ChildExited);
        }
    }

    // A silent ConPTY child can exit without closing its output pipe. Wait
    // on the child handle independently so resize and close stay responsive.
    let wait = pty.take_exit_waiter().ok()?;
    let (exit_tx, exit_rx) = mpsc::sync_channel(1);
    let wake = WakeOnExit(signals.control.clone());
    let worker = thread::Builder::new()
        .name("rterm-web-pty-exit".to_owned())
        .spawn(move || {
            let _ = exit_tx.send(wait());
            drop(wake);
        })
        .ok()?;

    let status = loop {
        match exit_rx.try_recv() {
            Ok(result) => break result,
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if signals.closing.load(Ordering::Acquire) {
            let _ = pty.interrupt_handle().interrupt();
            break exit_rx.recv_timeout(SHUTDOWN_TIMEOUT).ok()?;
        }
        match control.recv() {
            Ok(SessionControl::Resize(size)) => resize(pty, size, events),
            Ok(SessionControl::ChildExited) => break exit_rx.recv().ok()?,
            Ok(SessionControl::Close) | Err(_) => signals.stop_writer(),
        }
    };
    let _ = worker.join();
    status.inspect_err(|_| status_failed(events)).ok()
}

#[cfg(not(windows))]
fn supervise(
    pty: &mut PtySession,
    control: &mpsc::Receiver<SessionControl>,
    events: &async_mpsc::Sender<SessionEvent>,
    signals: &SessionSignals,
) -> Option<PtyExitStatus> {
    while !signals.closing.load(Ordering::Acquire) {
        match pty.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => {
                status_failed(events);
                break;
            }
        }
        match control.recv_timeout(Duration::from_millis(10)) {
            Ok(SessionControl::Resize(size)) => resize(pty, size, events),
            Ok(SessionControl::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    signals.stop_writer();
    pty.terminate(SHUTDOWN_TIMEOUT).ok()
}

fn spawn_supervisor(
    mut pty: PtySession,
    control: mpsc::Receiver<SessionControl>,
    events: async_mpsc::Sender<SessionEvent>,
    reader_done: mpsc::Receiver<()>,
    signals: Arc<SessionSignals>,
) {
    thread::Builder::new()
        .name("rterm-web-pty-supervisor".to_owned())
        .spawn(move || {
            let exit_status = supervise(&mut pty, &control, &events, &signals);

            signals.stop_writer();
            let _master_close = pty.begin_master_close();
            if reader_done.recv_timeout(READER_DRAIN_TIMEOUT).is_err() {
                let _ = events.blocking_send(SessionEvent::Error {
                    code: "PTY_DRAIN_TIMEOUT",
                    message: "terminal output did not finish draining",
                    fatal: true,
                });
                return;
            }
            if let Some(status) = exit_status {
                let _ = events.blocking_send(SessionEvent::Exit(status));
            } else {
                let _ = events.blocking_send(SessionEvent::Error {
                    code: "PTY_EXIT_UNKNOWN",
                    message: "terminal process exit status was unavailable",
                    fatal: true,
                });
            }
        })
        .expect("PTY supervisor worker must spawn");
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        CONTROL_QUEUE_CAPACITY, INPUT_QUEUE_CAPACITY, InputSendError, ResizeSendError,
        SessionEvent, WebPtySession, bounded_control_queue, bounded_input_queue, try_enqueue_input,
        try_enqueue_resize,
    };
    use crate::protocol::TerminalDimensions;

    #[test]
    fn closing_wakes_a_blocked_writer_and_drops_queued_input() {
        use std::sync::{Arc, mpsc};

        struct Writer(mpsc::SyncSender<bool>);
        impl std::io::Write for Writer {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                let _ = self.0.try_send(true);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl Drop for Writer {
            fn drop(&mut self) {
                let _ = self.0.try_send(false);
            }
        }

        for full in [false, true] {
            let (shared, input, _control) = super::SessionSignals::new();
            let (tx, rx) = mpsc::sync_channel(1);
            let (events, _events_rx) = tokio::sync::mpsc::channel(1);
            if full {
                for _ in 0..INPUT_QUEUE_CAPACITY {
                    shared.input.try_send(vec![1]).unwrap();
                }
                shared.stop_writer();
            }
            super::spawn_writer(Box::new(Writer(tx)), input, events, Arc::clone(&shared));
            shared.stop_writer();
            assert!(!rx.recv_timeout(Duration::from_secs(1)).unwrap());
        }
    }

    #[test]
    fn closing_rejects_new_input_and_resize_even_before_the_workers_exit() {
        let (signals, _input, _control) = super::SessionSignals::new();
        let (_events, events) = tokio::sync::mpsc::channel(1);
        let session = WebPtySession { signals, events };
        session.request_close();
        assert_eq!(session.try_send_input(vec![1]), Err(InputSendError::Closed));
        assert_eq!(
            session.try_resize(TerminalDimensions { cols: 80, rows: 24 }),
            Err(ResizeSendError::Closed)
        );
    }

    #[test]
    fn local_echo_session_round_trips_output() {
        let command = if cfg!(windows) {
            rterm_pty::PtyCommand::new("cmd.exe").with_args(["/C", "echo", "web-pty-test"])
        } else {
            rterm_pty::PtyCommand::new("/bin/sh").with_args(["-c", "printf web-pty-test"])
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut session =
                WebPtySession::spawn(&command, TerminalDimensions { cols: 80, rows: 24 }).unwrap();
            let mut output = Vec::new();
            let mut answered_cursor_query = false;
            let deadline = tokio::time::sleep(Duration::from_secs(3));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    event = session.events().recv() => match event {
                        Some(SessionEvent::Output(bytes)) => {
                            output.extend(bytes);
                            if cfg!(windows)
                                && !answered_cursor_query
                                && output.windows(4).any(|window| window == b"\x1b[6n")
                            {
                                session.try_send_input(b"\x1b[1;1R".to_vec()).unwrap();
                                answered_cursor_query = true;
                            }
                        }
                        Some(SessionEvent::Exit(status)) => {
                            assert!(status.success());
                            break;
                        }
                        Some(SessionEvent::Error { code, message, .. }) => panic!("{code}: {message}"),
                        None => panic!("session events closed before exit"),
                    },
                    () = &mut deadline => panic!("PTY session did not exit"),
                }
            }
            assert!(String::from_utf8_lossy(&output).contains("web-pty-test"));
        });
    }

    #[test]
    fn bounded_input_queue_reports_backpressure_and_cleans_up() {
        let (sender, receiver) = bounded_input_queue();
        for index in 0..INPUT_QUEUE_CAPACITY {
            sender
                .try_send(vec![u8::try_from(index).unwrap_or(u8::MAX)])
                .expect("bounded input slot");
        }
        let full = try_enqueue_input(&sender, vec![0]);
        assert_eq!(full, Err(InputSendError::Full));

        drop(receiver);
        let closed = try_enqueue_input(&sender, vec![0]);
        assert_eq!(closed, Err(InputSendError::Closed));

        let (control, control_receiver) = bounded_control_queue();
        let dimensions = TerminalDimensions { cols: 90, rows: 30 };
        for _ in 0..CONTROL_QUEUE_CAPACITY {
            try_enqueue_resize(&control, dimensions).expect("bounded resize slot");
        }
        assert_eq!(
            try_enqueue_resize(&control, dimensions),
            Err(ResizeSendError::Full)
        );
        drop(control_receiver);
        assert_eq!(
            try_enqueue_resize(&control, dimensions),
            Err(ResizeSendError::Closed)
        );
    }
}
