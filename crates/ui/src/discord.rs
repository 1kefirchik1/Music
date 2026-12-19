//! Статус «Слушает» в Discord через локальный канал Discord (Rich Presence).
//! Нужен только запущенный Discord на этом же компьютере: ничего не отправляется в интернет
//! самой программой, а токены Discord не запрашиваются. Идентификатор приложения создаётся
//! на discord.com/developers и вставляется в настройках.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// Что показывать в Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub title: String,
    pub artist: String,
    /// Когда трек «начался» (секунды Unix): Discord сам считает прошедшее время.
    pub started_at: Option<u64>,
}

pub trait Pipe: Read + Write + Send {}
impl<T: Read + Write + Send> Pipe for T {}

/// Кадр протокола: код операции, длина и JSON.
pub fn frame(op: u32, payload: &Value) -> Vec<u8> {
    let body = payload.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn handshake_frame(client_id: &str) -> Vec<u8> {
    frame(0, &json!({ "v": 1, "client_id": client_id }))
}

fn cut(text: &str, max: usize) -> String {
    // Discord требует от 2 до 128 символов.
    let mut text: String = text.chars().take(max).collect();
    while text.chars().count() < 2 {
        text.push(' ');
    }
    text
}

pub fn activity_frame(pid: u32, activity: Option<&Activity>, nonce: u64) -> Vec<u8> {
    let activity_json = activity.map(|a| {
        let mut value = json!({
            "type": 2,
            "details": cut(&a.title, 128),
            "state": cut(&a.artist, 128),
        });
        if let Some(start) = a.started_at {
            value["timestamps"] = json!({ "start": start });
        }
        value
    });
    frame(
        1,
        &json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": pid, "activity": activity_json },
            "nonce": nonce.to_string(),
        }),
    )
}

fn read_frame(pipe: &mut dyn Pipe) -> io::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    pipe.read_exact(&mut head)?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > 1 << 20 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "слишком длинный ответ Discord"));
    }
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body)?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

/// Фоновый поток со связью с Discord: интерфейс только кладёт в него состояние.
pub struct Presence {
    tx: Sender<Option<Activity>>,
}

impl Presence {
    /// `connect` открывает канал Discord (в Windows это именованный канал). Вызывается повторно,
    /// если Discord запустили позже или закрыли.
    pub fn spawn(client_id: String, connect: impl Fn() -> io::Result<Box<dyn Pipe>> + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Option<Activity>>();
        let spawned = std::thread::Builder::new().name("discord".into()).spawn(move || {
            let mut pipe: Option<Box<dyn Pipe>> = None;
            let mut wanted: Option<Activity> = None;
            let mut dirty = false;
            let mut nonce = 0u64;
            let mut retry_at = std::time::Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(activity) => {
                        wanted = activity;
                        dirty = true;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if !dirty && wanted.is_none() || std::time::Instant::now() < retry_at && pipe.is_none() {
                    continue;
                }
                if pipe.is_none() {
                    match connect().and_then(|mut p| {
                        p.write_all(&handshake_frame(&client_id))?;
                        let (_, reply) = read_frame(&mut *p)?;
                        if reply["evt"] == "READY" {
                            Ok(p)
                        } else {
                            Err(io::Error::other(format!("Discord не принял приложение: {reply}")))
                        }
                    }) {
                        Ok(p) => {
                            pipe = Some(p);
                            dirty = true;
                        }
                        Err(e) => {
                            tracing::debug!("Discord: {e}");
                            retry_at = std::time::Instant::now() + Duration::from_secs(20);
                            continue;
                        }
                    }
                }
                if dirty {
                    if let Some(p) = pipe.as_mut() {
                        nonce += 1;
                        let sent = p
                            .write_all(&activity_frame(std::process::id(), wanted.as_ref(), nonce))
                            .and_then(|()| read_frame(&mut **p).map(|_| ()));
                        match sent {
                            Ok(()) => dirty = false,
                            Err(e) => {
                                tracing::debug!("Discord: связь прервалась: {e}");
                                pipe = None;
                                retry_at = std::time::Instant::now() + Duration::from_secs(20);
                            }
                        }
                    }
                }
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("поток Discord не запустился: {e}");
        }
        Self { tx }
    }

    pub fn set(&self, activity: Option<Activity>) {
        let _ = self.tx.send(activity);
    }
}

/// Текущее время в секундах Unix.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};

    #[test]
    fn frames_have_header_and_json() {
        let bytes = handshake_frame("123");
        assert_eq!(&bytes[..4], &0u32.to_le_bytes());
        let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        assert_eq!(len, bytes.len() - 8);
        let value: Value = serde_json::from_slice(&bytes[8..]).unwrap();
        assert_eq!(value["client_id"], "123");
    }

    #[test]
    fn short_texts_are_padded() {
        assert_eq!(cut("a", 128).chars().count(), 2);
        assert_eq!(cut(&"я".repeat(300), 128).chars().count(), 128);
    }

    #[test]
    fn presence_does_handshake_and_sets_activity() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let slot: Arc<Mutex<Option<UnixStream>>> = Arc::new(Mutex::new(Some(client)));
        let seen = std::thread::spawn(move || {
            let (op, hello) = read_frame(&mut server).unwrap();
            assert_eq!(op, 0);
            assert_eq!(hello["client_id"], "42");
            server.write_all(&frame(1, &json!({ "evt": "READY" }))).unwrap();
            let (op, set) = read_frame(&mut server).unwrap();
            assert_eq!(op, 1);
            server.write_all(&frame(1, &json!({ "evt": null }))).unwrap();
            set
        });
        let presence = Presence::spawn("42".into(), move || {
            let stream = slot.lock().unwrap().take().ok_or_else(|| io::Error::other("нет канала"))?;
            Ok(Box::new(stream) as Box<dyn Pipe>)
        });
        presence.set(Some(Activity { title: "Тёплый свет".into(), artist: "Лунный Берег".into(), started_at: Some(100) }));
        let set = seen.join().unwrap();
        assert_eq!(set["cmd"], "SET_ACTIVITY");
        assert_eq!(set["args"]["activity"]["details"], "Тёплый свет");
        assert_eq!(set["args"]["activity"]["timestamps"]["start"], 100);
    }
}
