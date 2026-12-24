//! Проверка против маленького локального сервера: вход по коду, отказ 401,
//! обновление токена, получение треков и ссылки на поток.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ym_api::{MusicApi, TrackRef, WaveEvent, WaveSettings, YandexApi, WAVE_STATION};
use ym_auth::{MemoryStore, OAuthClient, Session, Token, TokenStore};

type Log = Arc<Mutex<Vec<String>>>;

async fn serve(log: Log) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let base = address.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (log, base) = (log.clone(), base.clone());
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                // Читаем заголовки и тело по Content-Length.
                let request = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    let Some(end) = text.find("\r\n\r\n") else {
                        continue;
                    };
                    let length = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok()))
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        break text;
                    }
                };
                let line = request.lines().next().unwrap().to_owned();
                let token = request
                    .lines()
                    .find_map(|l| l.strip_prefix("authorization: OAuth "))
                    .unwrap_or("-")
                    .to_owned();
                let body = request.split_once("\r\n\r\n").unwrap().1.to_owned();
                log.lock().unwrap().push(format!("{line} | {token} | {body}"));
                let (status, reply) = route(&base, &line, &token, &body);
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            });
        }
    });
    address
}

fn route(base: &str, line: &str, token: &str, body: &str) -> (u16, String) {
    let ok = |s: &str| (200, s.to_owned());
    if line.starts_with("POST /token") {
        return if body.contains("grant_type=refresh_token") {
            ok(r#"{"access_token":"new","expires_in":31536000}"#)
        } else {
            (400, r#"{"error":"authorization_pending"}"#.into())
        };
    }
    if line.starts_with("GET /info.xml") {
        return ok("<download-info><host>cdn.test</host><path>/a/b</path><ts>1</ts><s>2</s></download-info>");
    }
    if token != "new" {
        return (401, r#"{"error":{"name":"session-expired"}}"#.into());
    }
    if line.starts_with("GET /account/status") {
        ok(r#"{"result":{"account":{"uid":42,"login":"me"},"plus":{"hasPlus":true}}}"#)
    } else if line.starts_with("GET /users/42/likes/tracks") {
        ok(r#"{"result":{"library":{"tracks":[{"id":"1","albumId":"2"},{"id":3}]}}}"#)
    } else if line.starts_with("POST /tracks ") {
        ok(r#"{"result":[{"id":"1","title":"One","albums":[{"id":2}]},{"id":3,"title":"Two"}]}"#)
    } else if line.starts_with("GET /tracks/1/download-info") {
        (200, format!(r#"{{"result":[{{"codec":"mp3","bitrateInKbps":320,"downloadInfoUrl":"{base}/info.xml"}}]}}"#))
    } else if line.starts_with("POST /rotor/session/new") && (body.contains("track:5") || body.contains("track:6")) {
        (500, r#"{"error":"down"}"#.into())
    } else if line.starts_with("GET /rotor/station/track:6/tracks") {
        ok(r#"{"result":{"batchId":"old.1","sequence":[{"type":"track","track":{"id":"60","title":"Old channel"}}]}}"#)
    } else if line.starts_with("GET /rotor/station/track:5/tracks") {
        (404, r#"{"error":"gone"}"#.into())
    } else if line.starts_with("GET /tracks/5/similar") {
        ok(r#"{"result":{"track":{"id":"5","title":"Seed"},"similarTracks":[{"id":"51","title":"Like 1"},{"id":"52","title":"Like 2"},{"id":"5","title":"Seed"}]}}"#)
    } else if line.starts_with("POST /rotor/session/new") {
        ok(r#"{"result":{"radioSessionId":"s1","batchId":"b1.7","sequence":[{"type":"track","track":{"id":"10","title":"W1"},"liked":false},{"type":"track","track":{"id":"11","title":"W2"}}]}}"#)
    } else if line.starts_with("POST /rotor/session/s1/tracks") {
        ok(r#"{"result":{"batchId":"b1.8","sequence":[{"type":"track","track":{"id":"12","title":"W3"}}]}}"#)
    } else if line.starts_with("GET /search?") {
        if line.contains("Paper") {
            ok(r#"{"result":{"tracks":{"results":[{"id":"7","title":"Paper Moons","artists":[{"id":1,"name":"Lumen Hall"}],"albums":[{"id":70}]}]}}}"#)
        } else {
            ok(r#"{"result":{"tracks":{"results":[]}}}"#)
        }
    } else if line.starts_with("POST /users/42/playlists/create") {
        ok(r#"{"result":{"kind":9,"uid":42,"title":"Дорога","trackCount":0,"revision":1}}"#)
    } else if line.starts_with("GET /users/42/playlists/9") {
        ok(r#"{"result":{"kind":9,"uid":42,"revision":1,"trackCount":0}}"#)
    } else if line.starts_with("POST /users/42/playlists/9/change") {
        ok(r#"{"result":{"kind":9,"revision":2}}"#)
    } else if line.starts_with("POST /users/42/likes/tracks/add-multiple") {
        ok(r#"{"result":{"revision":5}}"#)
    } else if line.starts_with("POST /rotor/session/s1/feedback") {
        ok(r#"{"result":"ok"}"#)
    } else {
        (404, r#"{"error":{"message":"not found"}}"#.into())
    }
}

#[tokio::test]
async fn refreshes_token_and_reads_library() {
    let log: Log = Log::default();
    let base = serve(log.clone()).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let store = Arc::new(MemoryStore::with(Token {
        access_token: "old".into(),
        refresh_token: Some("refresh-me".into()),
        expires_at: u64::MAX,
    }));
    let session = Arc::new(Session::new(
        OAuthClient::new(http.clone(), base.clone()),
        store.clone(),
    ));
    let api = YandexApi::new(http, session.clone(), base);

    let liked = api.liked().await.unwrap();
    assert_eq!(liked.len(), 2);
    assert_eq!(store.load().unwrap().unwrap().access_token, "new");
    // Токен обновления не пропал, хотя сервер не прислал новый.
    assert_eq!(store.load().unwrap().unwrap().refresh_token.as_deref(), Some("refresh-me"));

    let tracks = api.tracks(&liked).await.unwrap();
    assert_eq!(tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["One", "Two"]);

    let stream = api.stream("1").await.unwrap();
    assert_eq!(stream.bitrate_kbps, 320);
    assert!(stream.url.starts_with("http://cdn.test/get-mp3/"), "{}", stream.url);

    // Маршрута «убрать» в тестовом сервере нет: ошибка сервера доходит до вызывающего.
    assert!(api.set_like(&TrackRef { id: "1".into(), album_id: None }, false).await.is_err());

    let log = log.lock().unwrap().join("\n");
    assert!(log.contains("track-ids=1%3A2&track-ids=3&with-positions=false"), "{log}");
    // Ссылку на поток запрашиваем без токена.
    assert!(log.contains("GET /info.xml HTTP/1.1 | - |"), "{log}");

    // Ожидание подтверждения кода — не ошибка.
    assert!(matches!(
        session.oauth().poll_once("code").await.unwrap(),
        ym_auth::Poll::Pending
    ));
}

#[tokio::test]
async fn wave_requests_match_the_official_client() {
    let log: Log = Log::default();
    let base = serve(log.clone()).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let store = Arc::new(MemoryStore::with(Token {
        access_token: "new".into(),
        refresh_token: None,
        expires_at: u64::MAX,
    }));
    let session = Arc::new(Session::new(OAuthClient::new(http.clone(), base.clone()), store));
    let api = YandexApi::new(http, session, base);

    let settings = WaveSettings { mood: "calm".into(), ..WaveSettings::default() };
    api.wave_settings(WAVE_STATION, &settings).await.unwrap();
    let first = api.wave_tracks(WAVE_STATION, None).await.unwrap();
    assert_eq!(first.batch_id, "b1.7");
    assert_eq!(first.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["W1", "W2"]);
    api.wave_tracks(WAVE_STATION, Some("11")).await.unwrap();
    api.wave_feedback(WAVE_STATION, "b1.7", &WaveEvent::TrackStarted { track_id: "10".into() })
        .await
        .unwrap();
    api.wave_feedback(WAVE_STATION, "b1.7", &WaveEvent::Skip { track_id: "10".into(), seconds: 12.34 })
        .await
        .unwrap();

    let log = log.lock().unwrap().join("\n");
    assert!(log.contains("POST /rotor/session/new "), "{log}");
    assert!(log.contains(r#""seeds":["user:onyourwave","settingMoodEnergy:calm"]"#), "{log}");
    assert!(log.contains(r#""includeTracksInResponse":true"#), "{log}");
    assert!(log.contains("POST /rotor/session/s1/tracks "), "{log}");
    assert!(log.contains(r#""queue":["10","11"]"#), "{log}");
    assert!(log.contains("POST /rotor/session/s1/feedback "), "{log}");
    assert!(log.contains(r#""batchId":"b1.7""#), "{log}");
    assert!(log.contains(r#""type":"trackStarted""#) && log.contains(r#""trackId":"10""#), "{log}");
    assert!(log.contains(r#""type":"skip""#) && log.contains(r#""totalPlayedSeconds":12.3"#), "{log}");
}

#[tokio::test]
async fn import_builds_a_playlist() {
    use std::sync::atomic::AtomicBool;
    use ym_api::import::{self, Options, Progress, Wanted, WantedList};

    let log: Log = Log::default();
    let base = serve(log.clone()).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let store = Arc::new(MemoryStore::with(Token {
        access_token: "new".into(),
        refresh_token: None,
        expires_at: u64::MAX,
    }));
    let session = Arc::new(Session::new(OAuthClient::new(http.clone(), base.clone()), store));
    let api = YandexApi::new(http, session, base);

    let list = WantedList {
        name: "Дорога".into(),
        tracks: vec![
            Wanted { title: "Paper Moons".into(), artist: "Lumen Hall".into() },
            Wanted { title: "Nothing Here".into(), artist: "Nobody".into() },
        ],
    };
    let mut steps = Vec::new();
    let report = import::run(&api, &list, &Options { like: true }, &AtomicBool::new(false), &mut |p| {
        steps.push(matches!(p, Progress::Writing))
    })
    .await
    .unwrap();
    assert_eq!((report.found, report.liked), (1, 1));
    assert_eq!(report.missing, ["Nobody — Nothing Here"]);
    assert_eq!(report.playlist.unwrap().kind, 9);
    assert_eq!(steps.last(), Some(&true));

    let log = log.lock().unwrap().join("\n");
    assert!(log.contains("title=%D0%94") && log.contains("visibility=private"), "{log}");
    assert!(log.contains("kind=9&revision=1&diff="), "{log}");
    assert!(log.contains("%22albumId%22%3A%2270%22") && log.contains("%22at%22%3A0"), "{log}");
    assert!(log.contains("track-ids=7%3A70"), "{log}");
}

#[tokio::test]
async fn wave_falls_back_to_other_radio_modes() {
    let log: Log = Log::default();
    let base = serve(log.clone()).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let store = Arc::new(MemoryStore::with(Token {
        access_token: "new".into(),
        refresh_token: None,
        expires_at: u64::MAX,
    }));
    let session = Arc::new(Session::new(OAuthClient::new(http.clone(), base.clone()), store));
    let api = YandexApi::new(http, session, base);

    // Сессии не работают, старый канал отвечает.
    let batch = api.wave_tracks("track:6", None).await.unwrap();
    assert_eq!(batch.tracks[0].id, "60");
    assert!(batch.note.unwrap().contains("запасной канал"));

    // Не работает ничего, кроме «похожих»: волна начинается с самого трека, без повторов.
    let batch = api.wave_tracks("track:5", None).await.unwrap();
    let ids: Vec<_> = batch.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids[0], "5");
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(batch.note.unwrap().contains("похожих"));
    // Подгрузка уже не возвращает то, что играло.
    // Когда «похожие» кончились, играет подборка из лайков.
    let more = api.wave_tracks("track:5", Some("52")).await.unwrap();
    assert!(more.note.unwrap().contains("подборка"));

    // Обычная волна всё ещё идёт через сессию и без пометки.
    let batch = api.wave_tracks("user:onyourwave", None).await.unwrap();
    assert!(batch.note.is_none());
}
