use crate::session::Session;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Status,
    Mute,
    Unmute,
    Toggle,
    Watch,
    /// Bring the running app's Settings window forward (opening Cordmic.app
    /// again does this).
    Settings,
}

/// What the engine tells the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    State(State),
    ShowSettings,
}

/// The effective user ID of this process.
pub fn current_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

fn directory() -> Result<PathBuf, Box<dyn Error>> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join("Library/Application Support/cordmic/run"))
}

pub fn private_directory(create: bool) -> Result<PathBuf, Box<dyn Error>> {
    let dir = directory()?;
    if create && !dir.exists() {
        fs::create_dir_all(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let meta = fs::symlink_metadata(&dir)?;
    // The socket and lock must not be accessible through a shared or redirected directory.
    if !meta.is_dir() || meta.uid() != current_uid() || meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} must be a private directory owned by you (mode 0700)",
            dir.display()
        )
        .into());
    }
    Ok(dir)
}

fn socket_path(create: bool) -> Result<PathBuf, Box<dyn Error>> {
    Ok(private_directory(create)?.join("control.sock"))
}

// One newline-terminated JSON object per connection. Bound reads so a local peer
// cannot keep Cordmic allocating or block it indefinitely.
fn read_line(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while bytes.len() < 4096 {
        stream.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            return Ok(bytes);
        }
        bytes.push(byte[0]);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "control request too long",
    ))
}

fn send(stream: &mut UnixStream, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *stream, value)?;
    stream.write_all(b"\n")
}

fn connect() -> Result<UnixStream, Box<dyn Error>> {
    let unavailable =
        |err: &dyn std::fmt::Display| format!("Cordmic is not running (open Cordmic.app): {err}");
    let path = socket_path(false).map_err(|err| unavailable(&err))?;
    UnixStream::connect(path).map_err(|err| unavailable(&err).into())
}

/// Whether a Cordmic instance is serving the control socket.
pub fn running() -> bool {
    connect().is_ok()
}

/// What Cordmic reports about Discord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connected {
        muted: bool,
    },
    /// Cordmic is running but waiting to (re)connect to Discord.
    Disconnected,
}

pub fn client(action: Action) -> Result<State, Box<dyn Error>> {
    let mut stream = connect()?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, &action)?;
    let line = read_line(&mut stream)?;
    parse_reply(&line)
}

// Wire format, one JSON object per line:
//   {"muted":true|false}   connected to Discord
//   {"connected":false}    Cordmic is waiting for Discord
//   {"error":"..."}        the request failed
fn parse_reply(line: &[u8]) -> Result<State, Box<dyn Error>> {
    let reply: Reply = serde_json::from_slice(line)?;
    match reply {
        Reply {
            error: Some(err), ..
        } => Err(err.into()),
        Reply {
            muted: Some(muted),
            connected: None | Some(true),
            error: None,
        } => Ok(State::Connected { muted }),
        Reply {
            muted: None,
            connected: Some(false),
            error: None,
        } => Ok(State::Disconnected),
        _ => Err("invalid response from Cordmic".into()),
    }
}

// A long-lived local subscriber receives the initial state, then changes.
// EOF means Cordmic quit or restarted (for example after an upgrade).
pub fn watch(mut on_state: impl FnMut(State)) -> Result<(), Box<dyn Error>> {
    let mut stream = connect()?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, &Action::Watch)?;
    loop {
        let line = read_line(&mut stream).map_err(|err| {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                "Cordmic stopped; reconnect to watch again".to_string()
            } else {
                format!("could not read Cordmic event: {err}")
            }
        })?;
        on_state(parse_reply(&line)?);
    }
}

#[derive(Serialize, Deserialize)]
struct Reply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Reply {
    fn state(state: State) -> Self {
        match state {
            State::Connected { muted } => Reply {
                muted: Some(muted),
                connected: None,
                error: None,
            },
            State::Disconnected => Reply {
                muted: None,
                connected: Some(false),
                error: None,
            },
        }
    }

    fn error(message: String) -> Self {
        Reply {
            muted: None,
            connected: None,
            error: Some(message),
        }
    }
}

struct SocketGuard(PathBuf);
impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

const RETRY_MIN: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(60);

// Delay before the next Discord connection attempt: 2 s, doubling to 60 s.
struct Backoff(Duration);
impl Backoff {
    fn new() -> Self {
        Backoff(RETRY_MIN)
    }
    fn next(&mut self) -> Duration {
        let delay = self.0;
        self.0 = (delay * 2).min(RETRY_MAX);
        delay
    }
    fn reset(&mut self) {
        self.0 = RETRY_MIN;
    }
}

// The Discord connection Cordmic owns. It outlives Discord: failures drop the
// session and schedule a reconnect instead of exiting.
struct Link<C> {
    connect: C,
    session: Option<Session>,
    state: State,
    watchers: Vec<UnixStream>,
    // The app's own view of the state (the menu-bar icon).
    notify: Option<Sender<Notice>>,
    auto_mute: crate::dictation::AutoMute,
    backoff: Backoff,
    next_attempt: Instant,
    // Last logged connection failure, so retries log only when the cause changes.
    last_failure: Option<String>,
}

impl<C: FnMut() -> Result<Session, Box<dyn Error>>> Link<C> {
    fn new(connect: C) -> Self {
        Link {
            connect,
            session: None,
            state: State::Disconnected,
            watchers: Vec::new(),
            notify: None,
            auto_mute: crate::dictation::AutoMute::default(),
            backoff: Backoff::new(),
            next_attempt: Instant::now(),
            last_failure: None,
        }
    }

    fn reconnect_if_due(&mut self, now: Instant) {
        if self.session.is_some() || now < self.next_attempt {
            return;
        }
        let result = (self.connect)().and_then(|mut session| {
            session
                .subscribe_voice_settings()
                .map_err(|err| format!("subscribe to Discord voice settings: {err}"))?;
            let muted = voice_state(&mut session)
                .map_err(|err| format!("initial Discord voice state: {err}"))?;
            Ok((session, muted))
        });
        match result {
            Ok((session, muted)) => {
                println!("Connected to Discord.");
                self.session = Some(session);
                self.backoff.reset();
                self.last_failure = None;
                self.publish(State::Connected { muted });
            }
            Err(err) => {
                let message = err.to_string();
                if self.last_failure.as_deref() != Some(message.as_str()) {
                    eprintln!("Waiting for Discord: {message}");
                    self.last_failure = Some(message);
                }
                self.next_attempt = now + self.backoff.next();
            }
        }
    }

    // Reconnect now, for example with credentials a new setup just saved.
    fn reset(&mut self) {
        if self.session.take().is_some() {
            self.publish(State::Disconnected);
        }
        self.backoff.reset();
        self.last_failure = None;
        self.next_attempt = Instant::now();
    }

    fn disconnect(&mut self, reason: &str) {
        if self.session.take().is_none() {
            return;
        }
        eprintln!("Discord disconnected ({reason}); reconnecting.");
        self.last_failure = None;
        self.next_attempt = Instant::now() + self.backoff.next();
        self.publish(State::Disconnected);
    }

    // Read pending Discord events without blocking.
    fn poll(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let result = (|| -> Result<Option<bool>, Box<dyn Error>> {
            if !session
                .is_connected()
                .map_err(|err| format!("check Discord connection: {err}"))?
            {
                return Err("connection closed".into());
            }
            // A dispatch may precede a GET reply. Re-read the actual state rather
            // than publishing possibly stale event payloads.
            if session
                .poll_voice_settings_update()
                .map_err(|err| format!("read Discord update: {err}"))?
            {
                return Ok(Some(
                    voice_state(session)
                        .map_err(|err| format!("refresh Discord voice state: {err}"))?,
                ));
            }
            Ok(None)
        })();
        match result {
            Ok(Some(muted)) => self.publish(State::Connected { muted }),
            Ok(None) => {}
            Err(err) => self.disconnect(&err.to_string()),
        }
    }

    // Discord errors drop the session rather than serving an outdated state.
    fn execute(&mut self, action: Action) -> Result<State, Box<dyn Error>> {
        let Some(session) = self.session.as_mut() else {
            return Ok(State::Disconnected);
        };
        match execute(session, action) {
            Ok(muted) => {
                let state = State::Connected { muted };
                self.publish(state);
                Ok(state)
            }
            Err(err) => {
                self.disconnect(&err.to_string());
                Err(err)
            }
        }
    }

    fn publish(&mut self, state: State) {
        if self.state == state {
            return;
        }
        self.state = state;
        self.auto_mute.observe(state);
        if let State::Connected { muted } = state {
            println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
        }
        if let Some(ref notify) = self.notify {
            let _ = notify.send(Notice::State(state));
        }
        // Nonblocking writes: an unresponsive subscriber must not stall Discord.
        let reply = Reply::state(state);
        self.watchers
            .retain_mut(|stream| send(stream, &reply).is_ok());
    }

    fn handle_client(&mut self, mut stream: UnixStream) -> Result<(), Box<dyn Error>> {
        // On macOS, setsockopt(SO_RCVTIMEO) returns EINVAL when a peer has
        // connected and already closed (including the installer's readiness probe).
        // Dropping that client must not stop the Discord connection.
        if !configure_client(&stream) {
            return Ok(());
        }
        let action: Action = match read_line(&mut stream)
            .and_then(|line| serde_json::from_slice(&line).map_err(io::Error::other))
        {
            Ok(action) => action,
            Err(err) => {
                let _ = send(
                    &mut stream,
                    &Reply::error(format!("invalid request: {err}")),
                );
                return Ok(());
            }
        };
        if action == Action::Settings {
            if let Some(ref notify) = self.notify {
                let _ = notify.send(Notice::ShowSettings);
            }
            let _ = send(&mut stream, &Reply::state(self.state));
            return Ok(());
        }
        if action == Action::Watch {
            if self.watchers.len() >= 64 {
                let _ = send(&mut stream, &Reply::error("too many watchers".into()));
                return Ok(());
            }
            // A subscriber may close before receiving its initial frame.
            if send(&mut stream, &Reply::state(self.state)).is_err() {
                return Ok(());
            }
            stream
                .set_nonblocking(true)
                .map_err(|err| format!("make watch stream nonblocking: {err}"))?;
            self.watchers.push(stream);
            return Ok(());
        }
        let reply = match self.execute(action) {
            Ok(state) => Reply::state(state),
            Err(err) => Reply::error(err.to_string()),
        };
        let _ = send(&mut stream, &reply);
        Ok(())
    }
}

/// What the app asks of the engine.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Toggle mute (the shortcut or the menu).
    Toggle,
    /// Drop the Discord session and connect again now, with fresh credentials.
    Reconnect,
    /// A dictation tool started or stopped recording: mute meanwhile.
    Dictation(bool),
}

/// The bound control socket. Holding it means this process is the one Cordmic.
pub struct Server {
    listener: UnixListener,
    _guard: SocketGuard,
    // The lock stays held, and the socket stays ours, until this is dropped
    // (or the process re-executes: the descriptor is close-on-exec).
    _lock: fs::File,
}

/// Claim the control socket. Ok(None) means another Cordmic is running.
pub fn bind() -> Result<Option<Server>, Box<dyn Error>> {
    let path = socket_path(true)?;
    let lock_path = path.with_extension("lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)?;
    // Prevent two instances from racing to replace each other's socket.
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(None),
        Err(fs::TryLockError::Error(err)) => {
            return Err(format!("lock {}: {err}", lock_path.display()).into());
        }
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_socket() || meta.uid() != current_uid() {
            return Err("control socket path is occupied by an unexpected file".into());
        }
        // With the lock held, an existing socket is stale unless a process that
        // predates the lock protocol still listens. Do not displace it.
        if UnixStream::connect(&path).is_ok() {
            return Ok(None);
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    let guard = SocketGuard(path.clone());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    listener
        .set_nonblocking(true)
        .map_err(|err| format!("make control listener nonblocking: {err}"))?;
    println!("Listening at {}.", path.display());
    Ok(Some(Server {
        listener,
        _guard: guard,
        _lock: lock,
    }))
}

/// Own the Discord connection and serve the control socket until `commands`
/// closes. Connects with `connect`, reconnecting with backoff whenever Discord
/// is unavailable, and sends every state change to `notify`.
pub fn serve(
    server: Server,
    connect: impl FnMut() -> Result<Session, Box<dyn Error>>,
    commands: Receiver<Command>,
    notify: Sender<Notice>,
) -> Result<(), Box<dyn Error>> {
    let mut link = Link::new(connect);
    link.notify = Some(notify);
    loop {
        link.reconnect_if_due(Instant::now());
        link.poll();
        // Waiting here paces the loop and answers commands without delay.
        match commands.recv_timeout(Duration::from_millis(50)) {
            Ok(Command::Toggle) => match link.execute(Action::Toggle) {
                Ok(State::Disconnected) => eprintln!("Toggle ignored: Discord is not connected."),
                Ok(State::Connected { .. }) => {}
                Err(err) => eprintln!("Toggle failed: {err}"),
            },
            Ok(Command::Reconnect) => link.reset(),
            Ok(Command::Dictation(dictating)) => {
                let state = link.state;
                if let Some(action) = link.auto_mute.dictation(dictating, state)
                    && let Err(err) = link.execute(action)
                {
                    eprintln!("Mute while dictating failed: {err}");
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        loop {
            match server.listener.accept() {
                Ok((stream, _)) => link
                    .handle_client(stream)
                    .map_err(|err| format!("handle control client: {err}"))?,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => return Err(format!("accept control client: {err}").into()),
            }
        }
    }
}

fn configure_client(stream: &UnixStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .is_ok()
        && stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .is_ok()
}

fn voice_state(session: &mut Session) -> Result<bool, Box<dyn Error>> {
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    settings["mute"]
        .as_bool()
        .ok_or_else(|| "Discord voice settings have no mute flag".into())
}

fn execute(session: &mut Session, action: Action) -> Result<bool, Box<dyn Error>> {
    let current = voice_state(session)?;
    let desired = match action {
        Action::Status => return Ok(current),
        Action::Mute => true,
        Action::Unmute => false,
        Action::Toggle => !current,
        Action::Watch | Action::Settings => return Err("not a voice command".into()),
    };
    if current == desired {
        return Ok(current);
    }
    session.command(
        "SET_VOICE_SETTINGS",
        json!({"mute": desired}),
        Duration::from_secs(5),
    )?;
    voice_state(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::thread;
    #[test]
    fn action_wire_format() {
        for (action, wire) in [
            (Action::Status, "\"status\""),
            (Action::Mute, "\"mute\""),
            (Action::Unmute, "\"unmute\""),
            (Action::Toggle, "\"toggle\""),
            (Action::Watch, "\"watch\""),
            (Action::Settings, "\"settings\""),
        ] {
            assert_eq!(serde_json::to_string(&action).unwrap(), wire);
            assert_eq!(serde_json::from_str::<Action>(wire).unwrap(), action);
        }
        assert!(serde_json::from_str::<Action>("\"unknown\"").is_err());
    }

    #[test]
    fn closed_peer_does_not_stop_the_engine() {
        let (stream, peer) = UnixStream::pair().unwrap();
        assert!(configure_client(&stream));
        drop(peer);
        #[cfg(target_os = "macos")]
        assert!(!configure_client(&stream));
    }

    #[test]
    fn watch_socket_can_become_nonblocking_after_timeouts() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.set_nonblocking(true).unwrap();
    }

    #[test]
    fn reply_wire_format() {
        for (state, wire) in [
            (State::Connected { muted: true }, r#"{"muted":true}"#),
            (State::Connected { muted: false }, r#"{"muted":false}"#),
            (State::Disconnected, r#"{"connected":false}"#),
        ] {
            assert_eq!(serde_json::to_string(&Reply::state(state)).unwrap(), wire);
            assert_eq!(parse_reply(wire.as_bytes()).unwrap(), state);
        }
        let error = parse_reply(br#"{"error":"nope"}"#).unwrap_err();
        assert_eq!(error.to_string(), "nope");
        assert!(parse_reply(b"{}").is_err());
        assert!(parse_reply(br#"{"muted":true,"connected":false}"#).is_err());
    }

    #[test]
    fn backoff_doubles_to_limit_and_resets() {
        let mut backoff = Backoff::new();
        let delays: Vec<u64> = (0..7).map(|_| backoff.next().as_secs()).collect();
        assert_eq!(delays, [2, 4, 8, 16, 32, 60, 60]);
        backoff.reset();
        assert_eq!(backoff.next(), RETRY_MIN);
    }

    fn read_state(stream: &mut UnixStream) -> State {
        parse_reply(&read_line(stream).unwrap()).unwrap()
    }

    // Stand-in for Discord: answers the engine's subscribe and initial state
    // request, then closes when `close` receives a message.
    fn fake_discord(muted: bool) -> (Session, thread::JoinHandle<()>, mpsc::Sender<()>) {
        let (client, mut server) = UnixStream::pair().unwrap();
        let (close, closed) = mpsc::channel();
        let handle = thread::spawn(move || {
            let request = rpc::read_message(&mut server).unwrap();
            assert_eq!(request.body["cmd"], "SUBSCRIBE");
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"SUBSCRIBE","nonce":request.body["nonce"],"data":{}}),
            )
            .unwrap();
            let request = rpc::read_message(&mut server).unwrap();
            assert_eq!(request.body["cmd"], "GET_VOICE_SETTINGS");
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"GET_VOICE_SETTINGS","nonce":request.body["nonce"],"data":{"mute":muted}}),
            )
            .unwrap();
            let _ = closed.recv();
        });
        (Session::from_stream(client), handle, close)
    }

    #[test]
    fn waits_for_discord_and_reconnects() {
        let attempts = Rc::new(RefCell::new(0));
        let sessions = Rc::new(RefCell::new(Vec::new()));
        let mut link = {
            let attempts = attempts.clone();
            let sessions = sessions.clone();
            Link::new(move || {
                *attempts.borrow_mut() += 1;
                sessions
                    .borrow_mut()
                    .pop()
                    .ok_or_else(|| "no Discord IPC socket found".into())
            })
        };
        let (mut watcher, server) = UnixStream::pair().unwrap();
        link.watchers.push(server);

        // Discord is not running: stay up, schedule a retry, and stay quiet.
        let start = Instant::now();
        link.reconnect_if_due(start);
        assert_eq!(*attempts.borrow(), 1);
        assert_eq!(link.state, State::Disconnected);
        assert_eq!(link.next_attempt, start + RETRY_MIN);
        link.reconnect_if_due(start + Duration::from_secs(1));
        assert_eq!(*attempts.borrow(), 1);
        assert_eq!(link.execute(Action::Toggle).unwrap(), State::Disconnected);
        link.reconnect_if_due(link.next_attempt);
        assert_eq!(*attempts.borrow(), 2);
        assert_eq!(
            link.last_failure.as_deref(),
            Some("no Discord IPC socket found")
        );

        // Discord starts.
        let (session, discord, close) = fake_discord(true);
        sessions.borrow_mut().push(session);
        link.reconnect_if_due(link.next_attempt);
        assert_eq!(*attempts.borrow(), 3);
        assert_eq!(link.state, State::Connected { muted: true });
        assert_eq!(read_state(&mut watcher), State::Connected { muted: true });
        assert_eq!(link.backoff.0, RETRY_MIN);

        // Discord quits: report it and schedule a prompt reconnect.
        close.send(()).unwrap();
        discord.join().unwrap();
        let before = Instant::now();
        link.poll();
        assert!(link.session.is_none());
        assert_eq!(link.state, State::Disconnected);
        assert_eq!(read_state(&mut watcher), State::Disconnected);
        assert!(link.next_attempt >= before + RETRY_MIN);

        // Discord starts again.
        let (session, discord, close) = fake_discord(false);
        sessions.borrow_mut().push(session);
        link.reconnect_if_due(link.next_attempt);
        assert_eq!(read_state(&mut watcher), State::Connected { muted: false });
        close.send(()).unwrap();
        discord.join().unwrap();
    }

    #[test]
    fn notifies_the_app_and_reconnects_on_request() {
        let sessions = Rc::new(RefCell::new(Vec::new()));
        let mut link = {
            let sessions = sessions.clone();
            Link::new(move || {
                sessions
                    .borrow_mut()
                    .pop()
                    .ok_or_else(|| "Discord is not running".into())
            })
        };
        let (notify, app) = mpsc::channel();
        link.notify = Some(notify);

        let (session, discord, close) = fake_discord(true);
        sessions.borrow_mut().push(session);
        link.reconnect_if_due(Instant::now());
        assert_eq!(
            app.try_recv(),
            Ok(Notice::State(State::Connected { muted: true }))
        );

        // New credentials: drop the session and connect again without waiting.
        let (next, next_discord, next_close) = fake_discord(false);
        sessions.borrow_mut().push(next);
        link.reset();
        assert_eq!(app.try_recv(), Ok(Notice::State(State::Disconnected)));
        link.reconnect_if_due(Instant::now());
        assert_eq!(
            app.try_recv(),
            Ok(Notice::State(State::Connected { muted: false }))
        );
        assert!(app.try_recv().is_err());

        // Opening Cordmic.app again asks the running one for its Settings.
        let (mut client, server) = UnixStream::pair().unwrap();
        send(&mut client, &Action::Settings).unwrap();
        link.handle_client(server).unwrap();
        assert_eq!(app.try_recv(), Ok(Notice::ShowSettings));
        assert_eq!(read_state(&mut client), State::Connected { muted: false });
        for (close, discord) in [(close, discord), (next_close, next_discord)] {
            let _ = close.send(());
            discord.join().unwrap();
        }
    }

    #[test]
    fn watch_initial_state_and_changes() {
        let mut link = Link::new(|| Err("unused".into()));
        let (mut client, server) = UnixStream::pair().unwrap();
        send(&mut client, &Action::Watch).unwrap();
        link.handle_client(server).unwrap();
        assert_eq!(link.watchers.len(), 1);
        assert_eq!(read_state(&mut client), State::Disconnected);
        link.publish(State::Disconnected);
        link.publish(State::Connected { muted: true });
        assert_eq!(read_state(&mut client), State::Connected { muted: true });
        drop(client);
        link.publish(State::Connected { muted: false });
        assert!(link.watchers.is_empty());
    }

    #[test]
    fn control_line_is_bounded() {
        let (mut writer, mut reader) = UnixStream::pair().unwrap();
        writer.write_all(b"\"toggle\"\n").unwrap();
        assert_eq!(read_line(&mut reader).unwrap(), b"\"toggle\"");
        writer.write_all(&vec![b'a'; 4096]).unwrap();
        assert_eq!(
            read_line(&mut reader).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
