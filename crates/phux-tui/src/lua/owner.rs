//! Attach-scoped Rex compatibility worker. A worker's queues and server host
//! never become authority for a later attach, route or accepted catalog.
use phux_lua::worker::{Job, Request, Worker};
use phux_lua::{ApiError, Args, EventSink, Host, Level, Listen};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Binding {
    path: Option<PathBuf>,
    socket: Option<PathBuf>,
    server: Option<Vec<u8>>,
    generation: u64,
}

#[derive(Default)]
pub(crate) struct Owner {
    binding: Option<Binding>,
    worker: Option<Worker>,
    alive: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl Owner {
    pub(crate) fn ensure(
        &mut self,
        path: Option<&Path>,
        socket: Option<&Path>,
        server: Option<&[u8]>,
        generation: u64,
    ) -> bool {
        // Every attach step checks the route, even when Lua is disabled.
        if let Some(binding) = &self.binding
            && binding.generation == generation
            && binding.path.as_deref() == path
            && binding.socket.as_deref() == socket
            && binding.server.as_deref() == server
            && (self.worker.is_some() || path.is_none())
        {
            return false;
        }
        self.retire();
        self.binding = Some(Binding {
            path: path.map(Path::to_path_buf),
            socket: socket.map(Path::to_path_buf),
            server: server.map(<[u8]>::to_vec),
            generation,
        });
        if let Some(path) = path {
            self.start(path, socket, server);
        }
        true
    }

    fn start(&mut self, path: &Path, socket: Option<&Path>, server: Option<&[u8]>) {
        self.alive = Arc::new(AtomicBool::new(true));
        let alive = self.alive.clone();
        let socket = socket.map(Path::to_path_buf);
        let expected = server
            .and_then(|bytes| <&[u8; 16]>::try_from(bytes).ok())
            .map(phux_protocol::ids::hex16);
        let connect = Box::new(move || connect(socket.as_deref(), expected, alive));
        self.notify = Arc::new(tokio::sync::Notify::new());
        let notify = self.notify.clone();
        let wake_alive = self.alive.clone();
        let worker = Worker::spawn(
            connect,
            Box::new(move || {
                if wake_alive.load(Ordering::Acquire) {
                    notify.notify_one();
                }
            }),
        );
        if !worker.send(Job::Load(path.to_path_buf())) {
            self.alive.store(false, Ordering::Release);
        }
        self.worker = Some(worker);
    }
    pub(crate) fn current(&self, generation: u64) -> bool {
        self.alive.load(Ordering::Acquire)
            && self
                .binding
                .as_ref()
                .is_some_and(|binding| binding.generation == generation)
    }
    pub(crate) fn token(&self) -> Arc<AtomicBool> {
        self.alive.clone()
    }
    pub(crate) fn send(&self, job: Job) -> bool {
        self.alive.load(Ordering::Acquire)
            && self.worker.as_ref().is_some_and(|worker| worker.send(job))
    }
    pub(crate) fn drain(&self) -> Vec<Request> {
        let requests: Vec<_> = self
            .worker
            .as_ref()
            .map_or_default(|worker| std::iter::from_fn(|| worker.try_recv()).take(128).collect());
        if requests.len() == 128 {
            self.wake();
        }
        requests
    }
    /// Idle native dispatch must still revoke a replaced active worker.
    pub(crate) fn needs_retirement(&self, generation: u64) -> bool {
        self.worker.is_some() && !self.current(generation)
    }
    pub(crate) fn wake(&self) {
        self.notify.notify_one();
    }
    pub(crate) async fn woken(&self) {
        self.notify.notified().await;
    }
    pub(crate) fn retire(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.worker = None;
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.retire();
    }
}

fn connect(
    socket: Option<&Path>,
    expected: Option<String>,
    alive: Arc<AtomicBool>,
) -> Result<Rc<dyn Host>, ApiError> {
    let socket = socket.ok_or_else(|| {
        ApiError::new(
            "no_server",
            "Lua reaches a server only over this attach's local socket",
        )
    })?;
    let expected =
        expected.ok_or_else(|| ApiError::new("stale", "Lua has no captured server incarnation"))?;
    let host = phux_lua::PhuxHost::connect(socket)?;
    Ok(Rc::new(GuardedHost {
        inner: Rc::new(host),
        alive,
        expected,
    }))
}

/// Only revocation/incarnation admission; all method policy stays in `PhuxHost`.
struct GuardedHost {
    inner: Rc<dyn Host>,
    alive: Arc<AtomicBool>,
    expected: String,
}
impl GuardedHost {
    fn admit(&self) -> Result<(), ApiError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(stale());
        }
        let status = self.inner.call("server.status", Args::new())?;
        if status.get("instance_id").and_then(Value::as_str) != Some(self.expected.as_str()) {
            return Err(stale());
        }
        if !self.alive.load(Ordering::Acquire) {
            return Err(stale());
        }
        Ok(())
    }
}
impl Host for GuardedHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        self.admit()?;
        self.inner.call(method, args)
    }
    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        self.admit()?;
        self.inner.listen(listen, events)
    }
    fn log(&self, level: Level, message: &str) {
        if self.alive.load(Ordering::Acquire) {
            self.inner.log(level, message);
        }
    }
    fn servers(&self) -> Vec<String> {
        if self.alive.load(Ordering::Acquire) {
            self.inner.servers()
        } else {
            Vec::new()
        }
    }
    fn server(&self, label: &str) -> Option<Rc<dyn Host>> {
        self.admit().ok()?;
        Some(Rc::new(Self {
            inner: self.inner.server(label)?,
            alive: self.alive.clone(),
            expected: self.expected.clone(),
        }))
    }
}
fn stale() -> ApiError {
    ApiError::new(
        "stale",
        "the Lua attach, route or server incarnation was retired",
    )
}
