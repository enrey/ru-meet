use super::*;
use crate::database::repositories::recap::RecapRepository;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

async fn answer(stream: &mut tokio::net::TcpStream, port: u16, files: &Files) -> Option<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    let head = String::from_utf8(head).ok()?;
    let length = head
        .lines()
        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().to_owned()))
        .map_or(0, |value| value.parse().unwrap());
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    let mut request = head.split_whitespace();
    let (method, target) = (request.next()?, request.next()?);
    let url = url::Url::parse(&format!("http://x{target}")).ok()?;
    let path = url.query_pairs().find(|(name, _)| name == "path").map(|(_, value)| value.into_owned()).unwrap_or_default();
    let link = url::Url::parse_with_params(&format!("http://127.0.0.1:{port}/file"), [("path", &path)]).unwrap();
    let authorized = head.to_ascii_lowercase().contains("authorization: oauth good");
    let (status, content) = {
        let mut files = files.lock().unwrap();
        match (method, url.path()) {
            ("PUT", "/file") => {
                files.insert(path, body);
                (201, Vec::new())
            }
            ("GET", "/file") => (200, files[&path].clone()),
            _ if !authorized => (401, br#"{"error":"UnauthorizedError"}"#.to_vec()),
            ("GET", "/v1/disk/resources/download") if !files.contains_key(&path) => (404, b"{}".to_vec()),
            ("GET", "/v1/disk/resources/upload" | "/v1/disk/resources/download") => {
                (200, json!({ "href": link.as_str() }).to_string().into_bytes())
            }
            ("GET", _) => (200, br#"{"resource_id":"1:abc"}"#.to_vec()),
            ("DELETE", _) => (if files.remove(&path).is_some() { 204 } else { 404 }, Vec::new()),
            _ => (409, b"{}".to_vec()),
        }
    };
    let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", content.len());
    stream.write_all(head.as_bytes()).await.ok()?;
    stream.write_all(&content).await.ok()
}

async fn fake_disk(token: &str) -> (Disk, Files) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let files = Files::default();
    let shared = files.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let files = shared.clone();
            tokio::spawn(async move { answer(&mut stream, port, &files).await });
        }
    });
    let address = format!("http://127.0.0.1:{port}");
    (Disk::at(&address, &address, token.into(), &Default::default()).unwrap(), files)
}

fn sent(id: &str, name: &str) -> PhoneVoiceover {
    PhoneVoiceover {
        voiceover_id: id.into(),
        disk_id: "disk".into(),
        text_digest: digest("Текст"),
        audio: format!("audio/{name}.m4a"),
        words: format!("text/{name}.json"),
        duration: 2.0,
        bytes: 3,
        audio_digest: "a".into(),
        sent_at: Utc::now(),
    }
}

fn names(files: &Files) -> Vec<String> {
    files.lock().unwrap().keys().cloned().collect()
}

fn library(files: &Files) -> Value {
    serde_json::from_slice(&files.lock().unwrap()["app:/library.json"]).unwrap()
}

async fn recap(pool: &SqlitePool) -> String {
    let project = RecapRepository::create_project(pool, "Лекция", "", &[]).await.unwrap();
    PhoneRepository::want(pool, &project, true).await.unwrap();
    RecapRepository::add_voiceover(pool, &project, "Озвучка".into(), "Текст".into(), vec![]).await.unwrap().id
}

#[tokio::test]
async fn a_voiceover_is_sent_replaced_and_removed_beside_those_of_another_computer() {
    let pool = ru_meet_storage::testing::memory_pool().await;
    let (disk, files) = fake_disk("good").await;
    let other = json!({ "version": 1, "folders": [{ "id": "f", "name": "Чужая" }, { "id": "empty", "name": "Пустая" }],
        "items": [{ "id": "other", "folderId": "f", "audio": "audio/other.m4a" }] });
    files.lock().unwrap().insert("app:/library.json".into(), other.to_string().into_bytes());
    let id = recap(&pool).await;

    upload(&pool, &disk, sent(&id, "one"), b"m4a".to_vec(), b"{}".to_vec()).await.unwrap();
    assert_eq!(names(&files), ["app:/audio/one.m4a", "app:/library.json", "app:/text/one.json"]);
    let list = library(&files);
    assert_eq!((&list["items"][0]["recap"], &list["items"][1]["id"]), (&json!("Лекция"), &json!("other")));
    assert_eq!(list["folders"], json!([{ "id": "f", "name": "Чужая" }]));

    upload(&pool, &disk, sent(&id, "two"), b"m4a".to_vec(), b"{}".to_vec()).await.unwrap();
    assert_eq!(names(&files), ["app:/audio/two.m4a", "app:/library.json", "app:/text/two.json"]);

    let recap_id = PhoneRepository::wanted(&pool).await.unwrap().remove(0);
    PhoneRepository::want(&pool, &recap_id, false).await.unwrap();
    publish(&pool, &disk, "disk").await.unwrap();
    assert_eq!(names(&files), ["app:/library.json"]);
    assert_eq!(library(&files)["items"].as_array().unwrap().len(), 1);
    assert!(PhoneRepository::get(&pool, "disk", &id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_deleted_voiceover_leaves_the_disk() {
    let pool = ru_meet_storage::testing::memory_pool().await;
    let (disk, files) = fake_disk("good").await;
    let id = recap(&pool).await;
    let before = upload(&pool, &disk, sent(&id, "one"), b"m4a".to_vec(), b"{}".to_vec()).await.unwrap();
    RecapRepository::delete_voiceover(&pool, &id).await.unwrap();
    let (items, folders) = local(&pool, "disk").await.unwrap();
    assert_ne!(library_digest(&items, &folders), before);
    publish(&pool, &disk, "disk").await.unwrap();
    assert_eq!(names(&files), ["app:/library.json"]);
}

#[tokio::test]
async fn a_newer_list_and_an_expired_login_change_nothing() {
    let pool = ru_meet_storage::testing::memory_pool().await;
    let (disk, files) = fake_disk("good").await;
    files.lock().unwrap().insert("app:/library.json".into(), br#"{"version":2}"#.to_vec());
    assert!(publish(&pool, &disk, "disk").await.unwrap_err().contains("newer"));
    assert_eq!(library(&files), json!({ "version": 2 }));
    let id = recap(&pool).await;
    assert!(upload(&pool, &disk, sent(&id, "one"), vec![1], vec![1]).await.is_err());
    assert!(PhoneRepository::get(&pool, "disk", &id).await.unwrap().is_none());
    assert_eq!(disk.id().await.unwrap(), digest("1:abc"));

    let (expired, files) = fake_disk("old").await;
    assert_eq!(expired.put("audio/a.m4a", vec![1]).await.unwrap_err(), LOGIN_EXPIRED);
    assert!(names(&files).is_empty());
}

#[tokio::test]
async fn requests_take_the_chosen_route() {
    let (_, files) = fake_disk("good").await;
    files.lock().unwrap().insert("app:/a".into(), vec![1]);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = listener.local_addr().unwrap().to_string();
    let shared = files.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            answer(&mut stream, 1, &shared).await;
        }
    });
    let route = |use_proxy, proxy: &str| {
        let connection = route::PhoneConnectionDto { use_proxy, proxy: proxy.into() };
        route::client(reqwest::Client::builder().timeout(Duration::from_secs(5)), &connection)
    };
    let nowhere = "http://disk.invalid/file?path=app:/a";
    let through = route::probe(&route(true, &proxy).unwrap(), nowhere).await;
    assert!(through.milliseconds.is_some());
    assert_eq!((through.answered, through.asked), (5, 5));
    let direct = route::probe(&route(false, &proxy).unwrap(), nowhere).await;
    assert_eq!((direct.milliseconds, direct.answered), (None, 0));
    for wrong in ["", "socks5://127.0.0.1:1", "http://"] {
        assert!(route(true, wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_windows_proxy_for_https_is_found() {
    assert_eq!(route::for_https("127.0.0.1:1").as_deref(), Some("127.0.0.1:1"));
    assert_eq!(route::for_https("http=a:1;https=b:2").as_deref(), Some("b:2"));
    assert_eq!(route::for_https("http=a:1;ftp=c:3").as_deref(), Some("a:1"));
    assert_eq!(route::for_https("socks=c:3"), None);
}

#[test]
fn files_are_named_after_the_recap() {
    assert_eq!(file_name("Лекция: «Сон» / часть 1?"), "Лекция «Сон» часть 1");
    assert_eq!(file_name(" ../ "), "Ru-Meet");
    assert_eq!(file_name(&"я".repeat(200)).chars().count(), 80);
}

#[test]
fn the_phone_shows_text_without_markup() {
    assert_eq!(
        readable("Анна: <|emotion:awe|>Вот [pause 500ms] так.\nОлег: з+амок"),
        "Анна: Вот так.\nОлег: замок"
    );
}
