//! Authenticated loopback NDJSON IPC between `code-voice-input-mcp.exe` and the elevated GUI.
//! Uses raw TCP NDJSON (non-HTTP) on `127.0.0.1:0` to avoid local HTTP proxy/AV header filtering.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const IPC_FILE_NAME: &str = "ipc.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcEndpoint {
    pub port: u16,
    pub pid: u32,
    pub token: String,
    pub elevated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub token: String,
    pub op: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum IpcClientError {
    NotRunning,
    Error(String),
}

fn generate_token() -> String {
    let mut out = String::with_capacity(32);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for round in 0..2u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u32(std::process::id());
        h.write_u64(round.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

pub fn endpoint_path(root: &Path) -> PathBuf {
    root.join(IPC_FILE_NAME)
}

pub fn read_endpoint(root: &Path) -> Option<IpcEndpoint> {
    let text = fs::read_to_string(endpoint_path(root)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_endpoint_atomic(path: &Path, ep: &IpcEndpoint) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create ipc dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(ep)
        .map_err(|e| format!("failed to serialize ipc endpoint: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n")).map_err(|e| format!("failed to write temp ipc.json: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("failed to finalize ipc.json: {e}"))
}

pub struct IpcServer {
    ep_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub endpoint: IpcEndpoint,
}

impl IpcServer {
    pub fn start<F>(root: &Path, elevated: bool, handler: F) -> Result<Self, String>
    where
        F: Fn(&str, Value) -> Result<Value, String> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("failed to bind loopback IPC socket: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set IPC socket nonblocking: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("failed to read IPC local addr: {e}"))?
            .port();
        let token = generate_token();
        let endpoint = IpcEndpoint {
            port,
            pid: std::process::id(),
            token: token.clone(),
            elevated,
        };
        let ep_path = endpoint_path(root);
        write_endpoint_atomic(&ep_path, &endpoint)?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let handler_arc = Arc::new(handler);

        let handle = thread::Builder::new()
            .name("IpcServer".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let h = Arc::clone(&handler_arc);
                            let expected = token.clone();
                            thread::spawn(move || {
                                handle_connection(stream, &expected, h.as_ref());
                            });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .map_err(|e| {
                let _ = fs::remove_file(&ep_path);
                format!("failed to spawn IPC thread: {e}")
            })?;

        Ok(Self {
            ep_path,
            stop_flag,
            handle: Some(handle),
            endpoint,
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Ok(cur) = fs::read_to_string(&self.ep_path) {
            if let Ok(ep) = serde_json::from_str::<IpcEndpoint>(&cur) {
                if ep.pid == self.endpoint.pid && ep.token == self.endpoint.token {
                    let _ = fs::remove_file(&self.ep_path);
                }
            }
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection<F>(stream: TcpStream, expected_token: &str, handler: &F)
where
    F: Fn(&str, Value) -> Result<Value, String>,
{
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut write_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
        return;
    }

    let resp = match serde_json::from_str::<IpcRequest>(line.trim()) {
        Ok(req) if req.token == expected_token => match handler(&req.op, req.params) {
            Ok(val) => IpcResponse {
                ok: true,
                result: Some(val),
                error: None,
            },
            Err(err) => IpcResponse {
                ok: false,
                result: None,
                error: Some(err),
            },
        },
        Ok(_) => IpcResponse {
            ok: false,
            result: None,
            error: Some("unauthorized IPC token".to_string()),
        },
        Err(err) => IpcResponse {
            ok: false,
            result: None,
            error: Some(format!("invalid IPC request JSON: {err}")),
        },
    };

    if let Ok(mut out) = serde_json::to_string(&resp) {
        out.push('\n');
        let _ = write_stream.write_all(out.as_bytes());
        let _ = write_stream.flush();
    }
}

pub fn send_request(
    root: &Path,
    op: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, IpcClientError> {
    let Some(ep) = read_endpoint(root) else {
        return Err(IpcClientError::NotRunning);
    };
    let addr: SocketAddr = format!("127.0.0.1:{}", ep.port)
        .parse()
        .map_err(|e| IpcClientError::Error(format!("invalid IPC addr: {e}")))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))
        .map_err(|_| IpcClientError::NotRunning)?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let req = IpcRequest {
        token: ep.token,
        op: op.to_string(),
        params,
    };
    let mut payload = serde_json::to_string(&req)
        .map_err(|e| IpcClientError::Error(format!("failed to serialize IPC request: {e}")))?;
    payload.push('\n');
    stream
        .write_all(payload.as_bytes())
        .map_err(|e| IpcClientError::Error(format!("IPC write failed: {e}")))?;
    stream
        .flush()
        .map_err(|e| IpcClientError::Error(format!("IPC flush failed: {e}")))?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| IpcClientError::Error(format!("IPC read failed: {e}")))?;
    if n == 0 {
        return Err(IpcClientError::Error("IPC server closed connection".to_string()));
    }
    let resp: IpcResponse = serde_json::from_str(line.trim())
        .map_err(|e| IpcClientError::Error(format!("invalid IPC response JSON: {e}")))?;
    if resp.ok {
        Ok(resp.result.unwrap_or(Value::Null))
    } else {
        Err(IpcClientError::Error(
            resp.error.unwrap_or_else(|| "unknown IPC error".to_string()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_roundtrip_and_auth() {
        let dir = std::env::temp_dir().join(format!("cvi_ipc_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut srv = IpcServer::start(&dir, false, |op, params| {
            if op == "ping" {
                Ok(serde_json::json!({ "pong": params }))
            } else {
                Err(format!("unsupported op: {op}"))
            }
        })
        .expect("start IPC server");

        let ok = send_request(&dir, "ping", serde_json::json!({ "v": 42 }), Duration::from_secs(3))
            .expect("IPC ping should succeed");
        assert_eq!(ok["pong"]["v"], 42);

        // Unauthorized token must be rejected
        let addr: SocketAddr = format!("127.0.0.1:{}", srv.endpoint.port).parse().unwrap();
        let mut bad = TcpStream::connect(addr).unwrap();
        writeln!(bad, r#"{{"token":"wrong","op":"ping","params":{{}}}}"#).unwrap();
        let mut line = String::new();
        BufReader::new(bad).read_line(&mut line).unwrap();
        let resp: IpcResponse = serde_json::from_str(line.trim()).unwrap();
        assert!(!resp.ok);

        srv.stop();
        assert!(!endpoint_path(&dir).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
