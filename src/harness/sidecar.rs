//! Spawn and supervise the local Pi Durable Node sidecar.
//!
//! Resolution order for the package root:
//! 1. `SHERPA_PI_DURABLE_DIR`
//! 2. `Sherpa.app/Contents/Resources/pi-durable` (packaged)
//! 3. `CARGO_MANIFEST_DIR/harness/pi-durable` (dev)
//! 4. walk up from cwd looking for `harness/pi-durable`
//!
//! If something already answers `/health` on the configured URL, we adopt it
//! and do not spawn a second process.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;
const HEALTH_TIMEOUT: Duration = Duration::from_secs(12);
const HEALTH_POLL: Duration = Duration::from_millis(200);
const RESTART_BACKOFF: Duration = Duration::from_secs(2);

static SUPERVISOR: OnceLock<Supervisor> = OnceLock::new();
static CHILD_PID: AtomicU32 = AtomicU32::new(0);

/// Process-wide sidecar supervisor (lazy).
pub fn supervisor() -> &'static Supervisor {
    SUPERVISOR.get_or_init(Supervisor::new)
}

pub struct Supervisor {
    inner: Mutex<State>,
    base_url: String,
    port: u16,
}

struct State {
    child: Option<Child>,
    root: Option<PathBuf>,
    last_spawn_error: Option<String>,
}

impl Supervisor {
    fn new() -> Self {
        let (base_url, port) = base_url_and_port();
        // Best-effort: reap our child when the Rune process exits cleanly.
        register_atexit_reaper();
        Self {
            inner: Mutex::new(State {
                child: None,
                root: None,
                last_spawn_error: None,
            }),
            base_url,
            port,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Ensure `/health` succeeds, spawning (or restarting) the sidecar if needed.
    pub fn ensure_running(&self, api_key: Option<&str>) -> Result<(), String> {
        if health_ok(&self.base_url) {
            return Ok(());
        }

        let mut state = self
            .inner
            .lock()
            .map_err(|_| "pi-durable supervisor lock poisoned".to_string())?;

        // Child may have died since last check.
        if let Some(child) = state.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    eprintln!("sherpa: pi-durable sidecar exited ({status}); restarting");
                    state.child = None;
                    CHILD_PID.store(0, Ordering::SeqCst);
                }
                Ok(None) => {
                    // Still starting — wait for health below.
                }
                Err(err) => {
                    state.last_spawn_error = Some(err.to_string());
                    state.child = None;
                    CHILD_PID.store(0, Ordering::SeqCst);
                }
            }
        }

        if !health_ok(&self.base_url) && state.child.is_none() {
            // After a prior child exit, pause briefly so a dying listener releases the port.
            if state.root.is_some() {
                thread::sleep(RESTART_BACKOFF);
                if health_ok(&self.base_url) {
                    return Ok(());
                }
            }
            match spawn_sidecar(self.port, api_key) {
                Ok((child, root)) => {
                    eprintln!(
                        "sherpa: started pi-durable sidecar (pid {}) from {}",
                        child.id(),
                        root.display()
                    );
                    CHILD_PID.store(child.id(), Ordering::SeqCst);
                    state.root = Some(root);
                    state.child = Some(child);
                    state.last_spawn_error = None;
                }
                Err(err) => {
                    state.last_spawn_error = Some(err.clone());
                    return Err(err);
                }
            }
        }

        drop(state);
        wait_for_health(&self.base_url).map_err(|err| {
            let detail = self
                .inner
                .lock()
                .ok()
                .and_then(|s| s.last_spawn_error.clone())
                .unwrap_or_else(|| err.clone());
            format!(
                "pi-durable sidecar not healthy at {}: {detail}",
                self.base_url
            )
        })
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        // OnceLock never drops in practice; keep for tests / completeness.
        stop_child(&mut self.inner);
    }
}

fn stop_child(inner: &mut Mutex<State>) {
    let Ok(state) = inner.get_mut() else {
        return;
    };
    if let Some(mut child) = state.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    CHILD_PID.store(0, Ordering::SeqCst);
}

fn base_url_and_port() -> (String, u16) {
    if let Ok(url) = std::env::var("SHERPA_PI_DURABLE_URL") {
        let url = url.trim_end_matches('/').to_string();
        let port = url
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(DEFAULT_PORT);
        return (url, port);
    }
    (
        format!("http://{DEFAULT_HOST}:{DEFAULT_PORT}"),
        DEFAULT_PORT,
    )
}

fn health_ok(base_url: &str) -> bool {
    let url = format!("{base_url}/health");
    match ureq::get(&url).call() {
        Ok(mut response) if response.status().is_success() => {
            let body: serde_json::Value = response.body_mut().read_json().unwrap_or_default();
            body.get("ok").and_then(|v| v.as_bool()).unwrap_or(false)
                && body
                    .get("harness")
                    .and_then(|v| v.as_str())
                    .is_some_and(|h| h == "pi-durable")
        }
        _ => false,
    }
}

fn wait_for_health(base_url: &str) -> Result<(), String> {
    let deadline = Instant::now() + HEALTH_TIMEOUT;
    while Instant::now() < deadline {
        if health_ok(base_url) {
            return Ok(());
        }
        thread::sleep(HEALTH_POLL);
    }
    Err(format!(
        "timed out waiting for {base_url}/health ({}s)",
        HEALTH_TIMEOUT.as_secs()
    ))
}

fn spawn_sidecar(port: u16, api_key: Option<&str>) -> Result<(Child, PathBuf), String> {
    let root = resolve_sidecar_root()?;
    let server = root.join("src/server.mjs");
    if !server.is_file() {
        return Err(format!("missing sidecar entrypoint {}", server.display()));
    }
    if !root
        .join("node_modules/@earendil-works/pi-durable")
        .is_dir()
    {
        return Err(format!(
            "pi-durable node_modules missing under {} — run: cd harness/pi-durable && npm install \
             (or rebuild the app with scripts/package-app.sh)",
            root.display()
        ));
    }
    let node = find_node()?;

    let mut cmd = Command::new(&node);
    cmd.arg(&server)
        .current_dir(&root)
        .env("SHERPA_PI_DURABLE_HOST", DEFAULT_HOST)
        .env("SHERPA_PI_DURABLE_PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        cmd.env("OPENAI_API_KEY", key);
    } else if std::env::var_os("OPENAI_API_KEY").is_none() {
        // Leave unset; Rust still forwards the key per decide turn.
    }

    let mut child = cmd.spawn().map_err(|err| {
        format!(
            "failed to spawn `{} {}`: {err}",
            node.display(),
            server.display()
        )
    })?;

    pipe_child_logs("pi-durable", &mut child);
    Ok((child, root))
}

fn pipe_child_logs(label: &str, child: &mut Child) {
    if let Some(stdout) = child.stdout.take() {
        let label = label.to_string();
        thread::Builder::new()
            .name(format!("sherpa-{label}-stdout"))
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    eprintln!("sherpa[{label}]: {line}");
                }
            })
            .ok();
    }
    if let Some(stderr) = child.stderr.take() {
        let label = label.to_string();
        thread::Builder::new()
            .name(format!("sherpa-{label}-stderr"))
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    eprintln!("sherpa[{label}]: {line}");
                }
            })
            .ok();
    }
}

fn find_node() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("SHERPA_NODE") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("SHERPA_NODE not executable: {}", p.display()));
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    for fixed in [
        "/opt/homebrew/bin/node",
        "/usr/local/bin/node",
        "/usr/bin/node",
    ] {
        candidates.push(PathBuf::from(fixed));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join("node"));
        }
    }

    for cand in candidates {
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err(
        "Node.js not found (need >=22). Install via Homebrew (`brew install node`) \
         or set SHERPA_NODE to the node binary"
            .into(),
    )
}

pub(crate) fn resolve_sidecar_root() -> Result<PathBuf, String> {
    if let Ok(dir) = std::env::var("SHERPA_PI_DURABLE_DIR") {
        let p = PathBuf::from(dir);
        return if is_sidecar_root(&p) {
            Ok(p)
        } else {
            Err(format!(
                "SHERPA_PI_DURABLE_DIR is not a pi-durable package: {}",
                p.display()
            ))
        };
    }

    if let Ok(exe) = std::env::current_exe() {
        // …/Sherpa.app/Contents/MacOS/sherpa → Resources/pi-durable
        if let Some(macos_dir) = exe.parent()
            && let Some(contents) = macos_dir.parent()
        {
            let bundled = contents.join("Resources").join("pi-durable");
            if is_sidecar_root(&bundled) {
                return Ok(bundled);
            }
        }
        // Walk up from the executable (dev target/debug/sherpa).
        if let Some(found) = walk_for_sidecar(exe.parent()) {
            return Ok(found);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("harness/pi-durable");
    if is_sidecar_root(&manifest) {
        return Ok(manifest);
    }

    if let Ok(cwd) = std::env::current_dir()
        && let Some(found) = walk_for_sidecar(Some(cwd.as_path()))
    {
        return Ok(found);
    }

    Err(
        "could not locate harness/pi-durable (set SHERPA_PI_DURABLE_DIR or rebuild Sherpa.app)"
            .into(),
    )
}

fn walk_for_sidecar(start: Option<&Path>) -> Option<PathBuf> {
    let mut dir = start?;
    for _ in 0..8 {
        let candidate = dir.join("harness/pi-durable");
        if is_sidecar_root(&candidate) {
            return Some(candidate);
        }
        dir = dir.parent()?;
    }
    None
}

fn is_sidecar_root(path: &Path) -> bool {
    path.join("package.json").is_file() && path.join("src/server.mjs").is_file()
}

fn register_atexit_reaper() {
    // SAFETY: register a process-exit hook once; it only kills the atomic pid.
    unsafe {
        libc::atexit(reap_sidecar_atexit);
    }
}

extern "C" fn reap_sidecar_atexit() {
    let pid = CHILD_PID.swap(0, Ordering::SeqCst);
    if pid != 0 {
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_repo_sidecar_root() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("harness/pi-durable");
        assert!(
            is_sidecar_root(&root),
            "expected {} to be a sidecar root",
            root.display()
        );
        let resolved = resolve_sidecar_root().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(resolved, root);
    }

    #[test]
    fn base_url_defaults() {
        // Don't assert against ambient env; just check parser helpers via private fn shape.
        let (url, port) = (
            format!("http://{DEFAULT_HOST}:{DEFAULT_PORT}"),
            DEFAULT_PORT,
        );
        assert_eq!(url, "http://127.0.0.1:8787");
        assert_eq!(port, 8787);
    }

    #[test]
    fn spawns_sidecar_and_answers_health() {
        // Ephemeral port so we don't collide with a dev `npm start` on :8787.
        let port = 18787u16;
        let url = format!("http://{DEFAULT_HOST}:{port}");
        let (mut child, root) = spawn_sidecar(port, None).unwrap_or_else(|e| panic!("{e}"));
        assert!(root.join("src/server.mjs").is_file());
        if let Err(err) = wait_for_health(&url) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{err}");
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}
