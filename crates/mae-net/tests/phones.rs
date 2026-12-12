//! Phones, simulated.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use futures_util::{SinkExt, StreamExt};
use mae_core::show::{Click, Song};
use mae_core::tempo::Timeline;
use mae_net::Net;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn server() -> Net {
    let net = Net::start(0).unwrap();
    while net.port() == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    net
}

async fn phone(net: &Net) -> Ws {
    let url = format!("ws://127.0.0.1:{}/ws", net.port());
    let mut ws = tokio_tungstenite::connect_async(url).await.unwrap().0;
    assert_eq!(next(&mut ws).await["t"], "welcome");
    ws
}

async fn next(ws: &mut Ws) -> Value {
    let m = tokio::time::timeout(Duration::from_secs(3), ws.next());
    let m = m.await.expect("no message").unwrap().unwrap();
    serde_json::from_str(m.to_text().unwrap()).unwrap()
}

async fn say(ws: &mut Ws, v: Value) {
    ws.send(Message::text(v.to_string())).await.unwrap();
}

#[tokio::test]
async fn twenty_phones_get_the_song_the_start_and_the_stop() {
    let net = server().await;
    let mut all = Vec::new();
    for _ in 0..20 {
        all.push(phone(&net).await);
    }
    let song = Song {
        bars: 2,
        count_in: 0,
        ..Song::default()
    };
    let (time, click) = (Timeline::new(&song), Click::default());
    let start = Instant::now() + Duration::from_millis(500);
    net.play(1, start, || ("A", &time, &click));
    // The same again is not sent again; a new start time is.
    net.play(1, start, || panic!("known already"));
    for ws in &mut all {
        let m = next(ws).await;
        assert_eq!((&m["t"], &m["title"]), (&json!("song"), &json!("A")));
        let clicks = m["clicks"].as_array().unwrap();
        assert_eq!(clicks.len(), 8);
        assert_eq!(clicks[1], json!([500.0, 1]));
        let a = next(ws).await;
        assert_eq!((&a["t"], &a["key"]), (&json!("at"), &m["key"]));
        assert!((a["start"].as_f64().unwrap() - net.ms(start)).abs() < 0.01);
    }
    net.play(1, start + Duration::from_millis(3), || panic!("known"));
    net.silence();
    for ws in &mut all {
        // The two may have become one.
        let mut m = next(ws).await;
        if !m["key"].is_null() {
            m = next(ws).await;
        }
        assert!(m["t"] == "at" && m["key"].is_null());
    }
    // One that comes late learns that nothing plays.
    let mut late = phone(&net).await;
    assert!(next(&mut late).await["key"].is_null());
}

#[tokio::test]
async fn phones_learn_the_time_and_are_listed() {
    let net = server().await;
    let mut ws = phone(&net).await;
    say(&mut ws, json!({"t": "hi", "id": "x"})).await;
    let report = json!({"t": "report", "name": "Eva\u{7}", "headphones": "Cable", "delay": 5,
        "sync": 1.5, "audio": "running", "missed": 2});
    say(&mut ws, report).await;
    let before = net.ms(Instant::now());
    say(&mut ws, json!({"t": "ping", "c": 12.5})).await;
    let m = next(&mut ws).await;
    let s = m["s"].as_f64().unwrap();
    assert!(m["c"] == 12.5 && s >= before && s <= net.ms(Instant::now()));
    let list = net.phones().list;
    assert_eq!((list[0].name.as_str(), list[0].connections), ("Eva", 1));
    // Nonsense and too much of it.
    say(&mut ws, json!({"t": "go"})).await;
    say(&mut ws, json!({"t": "ping", "c": 1})).await;
    assert_eq!(next(&mut ws).await["t"], "pong");
    let _ = ws.send(Message::text("x".repeat(10_000))).await;
    for _ in 0..100 {
        if net.phones().list[0].connections == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still connected");
}

#[tokio::test]
async fn commands_come_over_http_when_allowed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let net = server().await;
    let (tx, rx) = std::sync::mpsc::channel();
    net.set_commands(tx);
    let get = |path: &'static str| {
        let port = net.port();
        async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
            s.write_all(req.as_bytes()).await.unwrap();
            let mut answer = String::new();
            s.read_to_string(&mut answer).await.unwrap();
            answer.lines().next().unwrap_or_default().to_string()
        }
    };
    assert!(get("/api/v1/start?song=2").await.contains("403"));
    net.set_allow(mae_net::remote::Allow {
        on: true,
        from: vec!["10.9.9.9".into()],
    });
    assert!(get("/api/v1/start?song=2").await.contains("200"));
    assert!(get("/api/v1/stop").await.contains("200"));
    assert!(get("/api/v1/explode").await.contains("404"));
    let got: Vec<_> = rx.try_iter().collect();
    assert_eq!(
        got,
        [
            mae_core::ipc::ToEngine::Start { number: "2".into() },
            mae_core::ipc::ToEngine::Stop
        ]
    );
}
