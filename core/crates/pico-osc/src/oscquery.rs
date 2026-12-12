use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

const MDNS_OSCJSON_TYPE: &str = "_oscjson._tcp.local.";
const MDNS_OSC_TYPE: &str = "_osc._udp.local.";
const SERVICE_NAME: &str = "PICO-Face-Adapter";

#[derive(Debug, Clone)]
pub struct DiscoveredVrChat {
    pub osc_host: String,
    pub osc_port: u16,
    pub oscquery_host: String,
    pub oscquery_port: u16,
}

pub async fn spawn_oscquery_http_server(
    local_osc_port: u16,
    cancel: CancellationToken,
) -> std::io::Result<u16> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
    let http_port = listener.local_addr()?.port();

    let host_info_body = json!({
        "NAME": SERVICE_NAME,
        "OSC_IP": "127.0.0.1",
        "OSC_PORT": local_osc_port,
        "OSC_TRANSPORT": "UDP",
        "EXTENSIONS": {
            "ACCESS": true,
            "CLIPMODE": false,
            "RANGE": false,
            "TYPE": true,
            "VALUE": true
        }
    })
    .to_string();

    let root_tree_body = json!({
        "DESCRIPTION": "root node",
        "FULL_PATH": "/",
        "ACCESS": 0,
        "CONTENTS": {
            "avatar": {
                "FULL_PATH": "/avatar",
                "ACCESS": 0,
                "CONTENTS": {
                    "change": {
                        "FULL_PATH": "/avatar/change",
                        "TYPE": "s",
                        "ACCESS": 2,
                        "DESCRIPTION": "VRChat avatar change notification"
                    }
                }
            }
        }
    })
    .to_string();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let hi = host_info_body.clone();
                    let rt = root_tree_body.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = stream.read(&mut buf).await else { return; };
                        if n == 0 { return; }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        let body = if first_line.contains("HOST_INFO") { hi } else { rt };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            }
        }
    });

    Ok(http_port)
}

pub fn spawn_mdns_discovery(
    local_osc_port: u16,
    local_http_port: u16,
    tx: mpsc::UnboundedSender<DiscoveredVrChat>,
    cancel: CancellationToken,
) -> Result<(), mdns_sd::Error> {
    let mdns = ServiceDaemon::new()?;
    let host_name = "localhost.local.";
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);

    let oscjson_info = ServiceInfo::new(
        MDNS_OSCJSON_TYPE,
        SERVICE_NAME,
        host_name,
        ip,
        local_http_port,
        None,
    )?;
    let osc_info = ServiceInfo::new(
        MDNS_OSC_TYPE,
        SERVICE_NAME,
        host_name,
        ip,
        local_osc_port,
        None,
    )?;
    mdns.register(oscjson_info)?;
    mdns.register(osc_info)?;

    let receiver = mdns.browse(MDNS_OSCJSON_TYPE)?;

    tokio::spawn(async move {
        let cancel_bg = cancel.clone();
        let _ = tokio::task::spawn_blocking(move || {
            while !cancel_bg.is_cancelled() {
                match receiver.recv_timeout(std::time::Duration::from_millis(250)) {
                    Ok(ServiceEvent::ServiceResolved(info)) => {
                        let full = info.get_fullname();
                        if !full.contains("VRChat-Client") {
                            continue;
                        }
                        let addrs = info.get_addresses_v4();
                        if !addrs.iter().any(|ip| is_local_ipv4(**ip)) {
                            debug!(%full, ?addrs, "Ignoring VRChat OSCQuery service on another host");
                            continue;
                        }
                        let host = Ipv4Addr::LOCALHOST.to_string();
                        let http_port = info.get_port();
                        info!(%full, %host, http_port, "Discovered VRChat OSCQuery service");

                        let osc_port = query_vrchat_osc_port_blocking(&host, http_port).unwrap_or(9000);
                        let _ = tx.send(DiscoveredVrChat {
                            osc_host: host.clone(),
                            osc_port,
                            oscquery_host: host,
                            oscquery_port: http_port,
                        });
                    }
                    Ok(_) => {}
                    Err(flume_or_timeout) => {
                        let msg = format!("{flume_or_timeout:?}");
                        if msg.contains("Disconnected") {
                            break;
                        }
                    }
                }
            }
            let _ = mdns.shutdown();
        })
        .await;
    });

    Ok(())
}

fn is_local_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || std::net::UdpSocket::bind((ip, 0)).is_ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OscQueryError {
    ConnectionFailed(String),
    HttpStatus(u16),
    Malformed(String),
}

impl std::fmt::Display for OscQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConnectionFailed(s) => write!(f, "connection failed: {s}"),
            Self::HttpStatus(code) => write!(f, "HTTP status {code}"),
            Self::Malformed(s) => write!(f, "malformed response: {s}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AvatarSnapshot {
    pub avatar_id: Option<String>,
    pub parameters_node: Option<Value>,
}

pub async fn fetch_oscquery_json(
    host: &str,
    port: u16,
    path: &str,
) -> Result<Value, OscQueryError> {
    let mut stream = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| OscQueryError::ConnectionFailed("connect timeout".to_string()))?
    .map_err(|e| OscQueryError::ConnectionFailed(e.to_string()))?;

    let req = format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| OscQueryError::ConnectionFailed(e.to_string()))?;

    let mut raw = Vec::with_capacity(64 * 1024);
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        stream.read_to_end(&mut raw),
    )
    .await
    .map_err(|_| OscQueryError::ConnectionFailed("read timeout".to_string()))?
    .map_err(|e| OscQueryError::ConnectionFailed(e.to_string()))?;

    let status = parse_http_status(&raw)
        .ok_or_else(|| OscQueryError::Malformed("missing HTTP status".into()))?;
    if status != 200 {
        return Err(OscQueryError::HttpStatus(status));
    }

    let body = extract_http_body(&raw)
        .ok_or_else(|| OscQueryError::Malformed("missing HTTP body".to_string()))?;
    serde_json::from_slice(body).map_err(|e| OscQueryError::Malformed(e.to_string()))
}

pub async fn fetch_avatar_snapshot(host: &str, port: u16) -> Result<AvatarSnapshot, OscQueryError> {
    let root = fetch_oscquery_json(host, port, "/avatar").await?;
    let contents = root.get("CONTENTS");
    let avatar_id = contents
        .and_then(|c| c.get("change"))
        .and_then(|ch| ch.get("VALUE"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let parameters_node = contents.and_then(|c| c.get("parameters")).cloned();
    Ok(AvatarSnapshot {
        avatar_id,
        parameters_node,
    })
}

fn parse_http_status(raw: &[u8]) -> Option<u16> {
    let line_end = raw.windows(2).position(|w| w == b"\r\n")?;
    let line = std::str::from_utf8(&raw[..line_end]).ok()?;
    let mut parts = line.split_whitespace();
    let _proto = parts.next()?;
    parts.next()?.parse::<u16>().ok()
}

#[cfg(windows)]
pub fn discover_local_vrchat_oscquery() -> Option<DiscoveredVrChat> {
    let pids = find_vrchat_pids();
    if pids.is_empty() {
        return None;
    }
    for port in find_listening_ipv4_ports_for_pids(&pids) {
        if let Some((name, osc_port)) = query_host_info_blocking("127.0.0.1", port) {
            if name.contains("VRChat-Client") {
                info!(%name, http_port = port, osc_port, "Discovered VRChat OSCQuery via local TCP probe");
                return Some(DiscoveredVrChat {
                    osc_host: "127.0.0.1".to_string(),
                    osc_port,
                    oscquery_host: "127.0.0.1".to_string(),
                    oscquery_port: port,
                });
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn discover_local_vrchat_oscquery() -> Option<DiscoveredVrChat> {
    None
}

#[cfg(windows)]
fn find_vrchat_pids() -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if exe.eq_ignore_ascii_case("VRChat.exe") {
                    out.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(windows)]
fn find_listening_ipv4_ports_for_pids(pids: &[u32]) -> Vec<u16> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut ports = Vec::new();
    unsafe {
        let mut size: u32 = 0;
        let _ = GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if size == 0 {
            return ports;
        }
        let mut buf = vec![0u8; size as usize + 1024];
        size = buf.len() as u32;
        let ret = GetExtendedTcpTable(
            buf.as_mut_ptr().cast(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if ret != 0 {
            return ports;
        }
        let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let first_row = std::ptr::addr_of!(table.table) as *const MIB_TCPROW_OWNER_PID;
        for i in 0..count {
            let row = &*first_row.add(i);
            if pids.contains(&row.dwOwningPid) {
                let port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
                if port > 0 && !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    ports
}

fn query_host_info_blocking(host: &str, port: u16) -> Option<(String, u16)> {
    use std::io::{Read, Write};
    let addr = format!("{host}:{port}").parse().ok()?;
    let mut stream =
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)).ok()?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(1200)));
    let req =
        format!("GET /?HOST_INFO HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let body = extract_http_body(&raw)?;
    let val: Value = serde_json::from_slice(body).ok()?;
    let name = val.get("NAME")?.as_str()?.to_string();
    let osc_port = val.get("OSC_PORT").and_then(Value::as_u64).unwrap_or(9000) as u16;
    debug!(%name, osc_port, "Resolved HOST_INFO");
    Some((name, osc_port))
}

fn query_vrchat_osc_port_blocking(host: &str, port: u16) -> Option<u16> {
    query_host_info_blocking(host, port).map(|(_, p)| p)
}

fn extract_http_body(raw: &[u8]) -> Option<&[u8]> {
    let sep = b"\r\n\r\n";
    let idx = raw.windows(sep.len()).position(|w| w == sep)?;
    let body = &raw[idx + sep.len()..];
    if raw[..idx]
        .windows(7)
        .any(|w| w.eq_ignore_ascii_case(b"chunked"))
    {
        warn!("Received chunked OSCQuery response; stripping chunk header best-effort");
        if let Some(first_brace) = body.iter().position(|&b| b == b'{') {
            if let Some(last_brace) = body.iter().rposition(|&b| b == b'}') {
                return Some(&body[first_brace..=last_brace]);
            }
        }
    }
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_addresses_count_as_this_machine() {
        assert!(is_local_ipv4(Ipv4Addr::LOCALHOST));
        assert!(!is_local_ipv4(Ipv4Addr::new(203, 0, 113, 7)));
    }
}
