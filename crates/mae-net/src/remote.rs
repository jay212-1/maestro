//! Commands from Show Master or other programs: HTTP on the web server's
//! port, OSC over UDP. Off unless switched on; then perhaps only from some
//! addresses. Every command names what it does, so one that arrives twice
//! does no harm: `start?song=3` while song 3 plays changes nothing.

use crate::{lock, Net};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mae_core::ipc::ToEngine;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};

pub const OSC_PORT: u16 = 7481;

/// Who may send commands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Allow {
    pub on: bool,
    /// Empty: everyone. This computer may always.
    pub from: Vec<String>,
}

impl Allow {
    pub fn lets(&self, ip: IpAddr) -> Result<(), &'static str> {
        if !self.on {
            return Err("Remote control is off in Maestro");
        }
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            v4 => v4,
        };
        let listed = self.from.iter().any(|a| a.trim().parse() == Ok(ip));
        if self.from.is_empty() || ip.is_loopback() || listed {
            Ok(())
        } else {
            Err("Maestro does not take commands from this address")
        }
    }
}

/// `/maestro/start 3`, `start?song=3`, ...
/// A remote command; `number`: the song's number ("12", "3a").
pub fn command(name: &str, number: Option<String>) -> Option<ToEngine> {
    Some(match name {
        "start" => ToEngine::Start {
            number: number
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())?,
        },
        "go" => ToEngine::Go,
        "stop" => ToEngine::Stop,
        "next" => ToEngine::Next,
        "previous" => ToEngine::Previous,
        "panic" => ToEngine::Panic,
        "resume" => ToEngine::Resume,
        _ => return None,
    })
}

impl Net {
    pub fn set_allow(&self, a: Allow) {
        *lock(&self.0.allow) = a;
    }

    /// Where commands go.
    pub fn set_commands(&self, tx: std::sync::mpsc::Sender<ToEngine>) {
        *lock(&self.0.commands) = Some(tx);
    }

    pub fn remote_error(&self) -> Option<String> {
        lock(&self.0.osc_error).clone()
    }

    fn take(&self, from: IpAddr, m: ToEngine) -> Result<(), &'static str> {
        lock(&self.0.allow).lets(from)?;
        tracing::info!("remote {from}: {m:?}");
        let sent = lock(&self.0.commands).as_ref().map(|tx| tx.send(m));
        match sent {
            Some(Ok(())) => Ok(()),
            _ => Err("Maestro is not ready"),
        }
    }
}

pub(crate) async fn http(
    State(net): State<Net>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Path(name): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let number = q.get("song").cloned();
    let Some(m) = command(&name, number) else {
        let text = "Unknown command. Known: start?song=N, go, stop, next, previous, panic, resume";
        return (StatusCode::NOT_FOUND, text).into_response();
    };
    match net.take(from.ip(), m) {
        Ok(()) => "OK\n".into_response(),
        Err(e) => (StatusCode::FORBIDDEN, e).into_response(),
    }
}

pub(crate) async fn osc(net: Net) {
    let socket = loop {
        match tokio::net::UdpSocket::bind(("0.0.0.0", OSC_PORT)).await {
            Ok(s) => break s,
            Err(e) => {
                let e = format!("OSC port {OSC_PORT}: {e}");
                if lock(&net.0.osc_error).replace(e.clone()).as_ref() != Some(&e) {
                    tracing::error!("{e}");
                }
                tokio::time::sleep(crate::RETRY).await;
            }
        }
    };
    *lock(&net.0.osc_error) = None;
    let mut buf = [0u8; 1024];
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buf).await else {
            continue;
        };
        let parsed = buf.get(..n).and_then(parse_osc);
        let m = parsed.and_then(|(addr, arg)| command(addr.strip_prefix("/maestro/")?, arg));
        if let Some(m) = m {
            if let Err(e) = net.take(from.ip(), m) {
                tracing::warn!("OSC from {from}: {e}");
            }
        }
    }
}

/// An OSC message: its address and its first argument (a number or a
/// string, e.g. "3a"), if any.
pub fn parse_osc(b: &[u8]) -> Option<(&str, Option<String>)> {
    let string = |at: usize| -> Option<(&str, usize)> {
        let rest = b.get(at..)?;
        let end = rest.iter().position(|c| *c == 0)?;
        let s = std::str::from_utf8(&rest[..end]).ok()?;
        Some((s, at + (end + 4) / 4 * 4))
    };
    let (addr, at) = string(0)?;
    if !addr.starts_with('/') {
        return None;
    }
    let Some((tags, at)) = string(at) else {
        return Some((addr, None));
    };
    let four = |at: usize| -> Option<[u8; 4]> { b.get(at..at + 4)?.try_into().ok() };
    let arg = match tags.as_bytes().get(1) {
        Some(b'i') => Some(i32::from_be_bytes(four(at)?).to_string()),
        Some(b'f') => Some((f32::from_be_bytes(four(at)?).round() as i64).to_string()),
        Some(b's') => string(at).map(|(s, _)| s.to_string()),
        _ => None,
    };
    Some((addr, arg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn osc(addr: &str, arg: Option<i32>) -> Vec<u8> {
        let pad = |b: &mut Vec<u8>, s: &str| {
            b.extend(s.as_bytes());
            b.push(0);
            while b.len() % 4 != 0 {
                b.push(0);
            }
        };
        let mut b = Vec::new();
        pad(&mut b, addr);
        pad(&mut b, if arg.is_some() { ",i" } else { "," });
        if let Some(a) = arg {
            b.extend(a.to_be_bytes());
        }
        b
    }

    #[test]
    fn osc_messages_are_read() {
        assert_eq!(
            parse_osc(&osc("/maestro/start", Some(12))),
            Some(("/maestro/start", Some("12".to_string())))
        );
        let mut s = [&b"/maestro/start\0\0,s\0\0"[..], b"3a\0\0"].concat();
        assert_eq!(
            parse_osc(&s),
            Some(("/maestro/start", Some("3a".to_string())))
        );
        s.truncate(s.len() - 3);
        assert_eq!(parse_osc(&s), Some(("/maestro/start", None)));
        assert_eq!(
            parse_osc(&osc("/maestro/stop", None)),
            Some(("/maestro/stop", None))
        );
        assert_eq!(parse_osc(b"/maestro/go\0"), Some(("/maestro/go", None)));
        for bad in [&b""[..], b"x\0\0\0", b"/a", &osc("/a", Some(1))[..9]] {
            assert!(parse_osc(bad).is_none_or(|(_, n)| n.is_none()), "{bad:?}");
        }
    }

    #[test]
    fn commands_and_who_may_send_them() {
        let start = |n: &str| command("start", Some(n.into()));
        assert_eq!(start("3"), Some(ToEngine::Start { number: "3".into() }));
        assert_eq!(
            start(" 3a "),
            Some(ToEngine::Start {
                number: "3a".into()
            })
        );
        assert_eq!(start(" "), None);
        assert_eq!(command("start", None), None);
        assert_eq!(command("quit", None), None);
        let ip = |s: &str| s.parse::<IpAddr>().unwrap_or(IpAddr::V4(0.into()));
        let mut a = Allow::default();
        assert!(a.lets(ip("127.0.0.1")).is_err());
        a.on = true;
        assert!(a.lets(ip("10.0.0.9")).is_ok());
        a.from = vec!["10.0.0.5".into()];
        assert!(a.lets(ip("10.0.0.9")).is_err());
        assert!(a.lets(ip("10.0.0.5")).is_ok());
        assert!(a.lets(ip("::ffff:10.0.0.5")).is_ok());
        assert!(a.lets(ip("127.0.0.1")).is_ok());
    }
}
