//! A headless Chromium driven over the DevTools pipe (file descriptors 3 and 4).
//! The browser has no working DNS; pages get every response from `preview`.
use std::{
    collections::HashMap,
    env, fs,
    io::{self, BufRead, Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc, oneshot};

const SLOTS: usize = 2;
const IDLE: Duration = Duration::from_secs(300);

type Reply = oneshot::Sender<std::result::Result<Value, String>>;
pub type Events = mpsc::UnboundedReceiver<Value>;
pub type Listener = mpsc::UnboundedSender<Value>;

#[derive(Clone)]
pub struct Browser(Arc<Inner>);

struct Inner {
    program: PathBuf,
    sandbox: bool,
    slots: Semaphore,
    connection: tokio::sync::Mutex<Option<Arc<Connection>>>,
    uses: AtomicU64,
}

impl Browser {
    pub fn new(program: PathBuf, sandbox: bool) -> Self {
        Self(Arc::new(Inner {
            program,
            sandbox,
            slots: Semaphore::new(SLOTS),
            connection: tokio::sync::Mutex::new(None),
            uses: AtomicU64::new(0),
        }))
    }

    /// `THIA_PREVIEW_BROWSER`, or for local development the newest headless
    /// shell that Playwright installed (run like Playwright, without sandbox).
    pub fn from_env() -> Option<Self> {
        match env::var("THIA_PREVIEW_BROWSER") {
            Ok(path) if path.is_empty() => None,
            Ok(path) => Some(Self::new(
                path.into(),
                env::var("THIA_PREVIEW_NO_SANDBOX").as_deref() != Ok("1"),
            )),
            Err(_) => playwright_shell().map(|path| Self::new(path, false)),
        }
    }

    pub fn program(&self) -> &std::path::Path {
        &self.0.program
    }

    /// Run `work` with one of the browser's slots and a live connection.
    pub async fn with<T, F>(
        &self,
        work: impl FnOnce(Arc<Connection>) -> F,
    ) -> std::result::Result<T, String>
    where
        F: Future<Output = std::result::Result<T, String>>,
    {
        let _slot = tokio::time::timeout(Duration::from_secs(30), self.0.slots.acquire())
            .await
            .map_err(|_| "Die Browser-Vorschau ist gerade ausgelastet.".to_owned())?
            .expect("semaphore stays open");
        let connection = self.connect().await?;
        let result = tokio::time::timeout(Duration::from_secs(40), work(connection.clone())).await;
        if result.is_err() {
            // A browser that stops answering is replaced on the next call.
            let mut slot = self.0.connection.lock().await;
            if slot
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &connection))
            {
                *slot = None;
            }
        }
        self.close_when_idle();
        result.unwrap_or_else(|_| Err("Der Vorschau-Browser antwortet nicht.".into()))
    }

    async fn connect(&self) -> std::result::Result<Arc<Connection>, String> {
        let mut slot = self.0.connection.lock().await;
        if let Some(connection) = slot
            .as_ref()
            .filter(|c| c.shared.alive.load(Ordering::SeqCst))
        {
            return Ok(connection.clone());
        }
        *slot = None;
        let connection = Arc::new(
            Connection::launch(&self.0.program, self.0.sandbox)
                .map_err(|error| format!("Browser konnte nicht starten: {error}"))?,
        );
        connection
            .send(None, "Browser.getVersion", json!({}))
            .await?;
        *slot = Some(connection.clone());
        Ok(connection)
    }

    fn close_when_idle(&self) {
        let ticket = self.0.uses.fetch_add(1, Ordering::SeqCst) + 1;
        let browser = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(IDLE).await;
            let inner = &browser.0;
            if inner.uses.load(Ordering::SeqCst) == ticket
                && inner.slots.available_permits() == SLOTS
            {
                inner.connection.lock().await.take();
            }
        });
    }
}

fn playwright_shell() -> Option<PathBuf> {
    let cache = PathBuf::from(env::var_os("HOME")?).join(".cache/ms-playwright");
    fs::read_dir(cache)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let revision: u32 = name
                .strip_prefix("chromium_headless_shell-")?
                .parse()
                .ok()?;
            let program = entry
                .path()
                .join("chrome-headless-shell-linux64/chrome-headless-shell");
            program.is_file().then_some((revision, program))
        })
        .max()
        .map(|(_, program)| program)
}

#[derive(Default)]
struct Shared {
    alive: AtomicBool,
    pending: Mutex<HashMap<u64, Reply>>,
    listeners: Mutex<HashMap<String, Listener>>,
}

impl Shared {
    fn dispatch(&self, message: Value) {
        if let Some(id) = message["id"].as_u64() {
            if let Some(reply) = self.pending.lock().unwrap().remove(&id) {
                let _ = reply.send(match message.get("error") {
                    Some(error) => {
                        Err(error["message"].as_str().unwrap_or("CDP-Fehler").to_owned())
                    }
                    None => Ok(message["result"].clone()),
                });
            }
            return;
        }
        let session = message["sessionId"].as_str().unwrap_or_default();
        let mut listeners = self.listeners.lock().unwrap();
        let Some(listener) = listeners.get(session).cloned() else {
            return;
        };
        // Targets attached below a session report to the same listener.
        let child = message["params"]["sessionId"].as_str();
        match (message["method"].as_str(), child) {
            (Some("Target.attachedToTarget"), Some(child)) => {
                listeners.insert(child.into(), listener.clone());
            }
            (Some("Target.detachedFromTarget"), Some(child)) => {
                listeners.remove(child);
            }
            _ => {}
        }
        let _ = listener.send(message);
    }
}

pub struct Connection {
    child: Mutex<Child>,
    input: Mutex<io::PipeWriter>,
    shared: Arc<Shared>,
    next: AtomicU64,
    profile: PathBuf,
}

impl Connection {
    fn launch(program: &std::path::Path, sandbox: bool) -> io::Result<Self> {
        let profile = env::temp_dir().join(format!("thia-browser-{}", crate::token()));
        fs::create_dir(&profile)?;
        let (commands, input) = io::pipe()?;
        let (output, events) = io::pipe()?;
        let (commands_fd, events_fd) = (commands.as_raw_fd(), events.as_raw_fd());
        let mut command = Command::new(program);
        command
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-extensions",
                "--disable-sync",
                "--metrics-recording-only",
                "--mute-audio",
                "--hide-scrollbars",
                "--lang=de-DE",
                "--site-per-process",
                "--host-resolver-rules=MAP * ~NOTFOUND",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if !sandbox {
            command.arg("--no-sandbox");
        }
        // SAFETY: only async-signal-safe libc calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                // Move both ends above 4 first, so placing one cannot clobber the other.
                let commands = libc::fcntl(commands_fd, libc::F_DUPFD, 10);
                let events = libc::fcntl(events_fd, libc::F_DUPFD, 10);
                if commands < 0
                    || events < 0
                    || libc::dup2(commands, 3) < 0
                    || libc::dup2(events, 4) < 0
                {
                    return Err(io::Error::last_os_error());
                }
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = fs::remove_dir_all(&profile);
                return Err(error);
            }
        };
        drop((commands, events));
        // Chromium logs warnings regardless of --log-level; keep only fatal ones.
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                for line in io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    if line.contains(":FATAL:") {
                        eprintln!("Vorschau-Browser: {line}");
                    }
                }
            });
        }
        let shared = Arc::new(Shared::default());
        shared.alive.store(true, Ordering::SeqCst);
        let reader = shared.clone();
        std::thread::spawn(move || read(output, reader));
        Ok(Self {
            child: Mutex::new(child),
            input: Mutex::new(input),
            shared,
            next: AtomicU64::new(1),
            profile,
        })
    }

    pub async fn send(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let mut bytes = serde_json::to_vec(&message).expect("JSON");
        bytes.push(0);
        let (reply, answer) = oneshot::channel();
        self.shared.pending.lock().unwrap().insert(id, reply);
        if !self.shared.alive.load(Ordering::SeqCst)
            || self.input.lock().unwrap().write_all(&bytes).is_err()
        {
            self.shared.pending.lock().unwrap().remove(&id);
            return Err("Der Vorschau-Browser wurde beendet.".into());
        }
        answer
            .await
            .map_err(|_| "Der Vorschau-Browser wurde beendet.".to_owned())?
            .map_err(|error| format!("{method}: {error}"))
    }

    /// Receive the events of `session` and of every target attached below it.
    pub fn subscribe(&self, session: &str) -> (Listener, Events) {
        let (listener, events) = mpsc::unbounded_channel();
        self.shared
            .listeners
            .lock()
            .unwrap()
            .insert(session.into(), listener.clone());
        (listener, events)
    }

    pub fn unsubscribe(&self, listener: &Listener) {
        self.shared
            .listeners
            .lock()
            .unwrap()
            .retain(|_, other| !other.same_channel(listener));
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&self.profile);
    }
}

fn read(mut output: io::PipeReader, shared: Arc<Shared>) {
    let mut buffer = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    let mut scanned = 0;
    while let Ok(count @ 1..) = output.read(&mut chunk) {
        buffer.extend_from_slice(&chunk[..count]);
        while let Some(end) = buffer[scanned..].iter().position(|&byte| byte == 0) {
            let end = scanned + end;
            if let Ok(message) = serde_json::from_slice(&buffer[..end]) {
                shared.dispatch(message);
            }
            buffer.drain(..=end);
            scanned = 0;
        }
        scanned = buffer.len();
    }
    shared.alive.store(false, Ordering::SeqCst);
    shared.pending.lock().unwrap().clear();
    shared.listeners.lock().unwrap().clear();
}
