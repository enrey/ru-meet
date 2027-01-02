use super::route::{client, PhoneConnectionDto};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;

pub(super) const LOGIN_EXPIRED: &str = "The Yandex login has expired, log in again in Settings";
const UNREACHABLE: &str = "Could not reach Yandex Disk, check the internet connection";
const CLIENT_ID: &str = "b6811be777434c8b97240ea69a612790";

#[derive(Clone)]
pub(super) struct Disk {
    http: reqwest::Client,
    oauth: String,
    api: String,
    token: String,
}

#[derive(Deserialize)]
struct Link {
    href: String,
}

#[derive(Deserialize)]
pub(super) struct Login {
    pub(super) access_token: String,
    pub(super) expires_in: i64,
}

fn unreachable(error: reqwest::Error) -> String {
    log::warn!("Yandex Disk request failed: {}", error.without_url());
    UNREACHABLE.into()
}

async fn accepted(response: Response) -> Result<Response, String> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let code = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| value["error"].as_str().map(str::to_owned))
        .unwrap_or_default();
    log::warn!("Yandex Disk answered {status} {code}");
    Err(match status {
        StatusCode::UNAUTHORIZED => LOGIN_EXPIRED.into(),
        StatusCode::INSUFFICIENT_STORAGE => "There is no free space on Yandex Disk".into(),
        StatusCode::PAYLOAD_TOO_LARGE => "The audio is larger than Yandex Disk accepts".into(),
        _ => format!("Yandex Disk answered with an error {}", status.as_u16()),
    })
}

pub(super) fn login_url(challenge: &str) -> String {
    format!(
        "https://oauth.yandex.ru/authorize?response_type=code&client_id={CLIENT_ID}&code_challenge={challenge}&code_challenge_method=S256"
    )
}

impl Disk {
    pub(super) fn new(token: String, connection: &PhoneConnectionDto) -> Result<Self, String> {
        Self::at("https://oauth.yandex.ru", "https://cloud-api.yandex.net", token, connection)
    }

    pub(super) fn at(oauth: &str, api: &str, token: String, connection: &PhoneConnectionDto) -> Result<Self, String> {
        let builder = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .timeout(std::time::Duration::from_secs(30 * 60));
        let http = client(builder, connection)?;
        Ok(Self { http, oauth: oauth.into(), api: format!("{api}/v1/disk/resources"), token })
    }

    pub(super) async fn log_in(&self, code: &str, verifier: &str) -> Result<Login, String> {
        let response = self
            .http
            .post(format!("{}/token", self.oauth))
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", CLIENT_ID),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .map_err(unreachable)?;
        if response.status() == StatusCode::BAD_REQUEST {
            return Err("The code did not fit or has expired, get a new one".into());
        }
        accepted(response).await?.json().await.map_err(unreachable)
    }

    fn api(&self, method: Method, action: &str, query: &[(&str, &str)]) -> RequestBuilder {
        self.http
            .request(method, format!("{}{action}", self.api))
            .query(query)
            .header("Authorization", format!("OAuth {}", self.token))
    }

    pub(super) async fn id(&self) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Folder {
            resource_id: String,
        }
        let request = self.api(Method::GET, "", &[("path", "app:/"), ("limit", "0")]);
        let folder: Folder = accepted(request.send().await.map_err(unreachable)?).await?.json().await.map_err(unreachable)?;
        Ok(format!("{:x}", md5::compute(folder.resource_id.as_bytes())))
    }

    pub(super) async fn make_folder(&self, path: &str) -> Result<(), String> {
        let response = self.api(Method::PUT, "", &[("path", &at_root(path))]).send().await.map_err(unreachable)?;
        if response.status() != StatusCode::CONFLICT {
            accepted(response).await?;
        }
        Ok(())
    }

    pub(super) async fn put(&self, path: &str, content: Vec<u8>) -> Result<(), String> {
        let request = self.api(Method::GET, "/upload", &[("path", &at_root(path)), ("overwrite", "true")]);
        let link: Link = accepted(request.send().await.map_err(unreachable)?).await?.json().await.map_err(unreachable)?;
        accepted(self.http.put(link.href).body(content).send().await.map_err(unreachable)?).await?;
        Ok(())
    }

    pub(super) async fn get(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let request = self.api(Method::GET, "/download", &[("path", &at_root(path))]);
        let response = request.send().await.map_err(unreachable)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let link: Link = accepted(response).await?.json().await.map_err(unreachable)?;
        let file = accepted(self.http.get(link.href).send().await.map_err(unreachable)?).await?;
        Ok(Some(file.bytes().await.map_err(unreachable)?.to_vec()))
    }

    pub(super) async fn delete(&self, path: &str) -> Result<(), String> {
        let request = self.api(Method::DELETE, "", &[("path", &at_root(path)), ("permanently", "true")]);
        let response = request.send().await.map_err(unreachable)?;
        if response.status() != StatusCode::NOT_FOUND {
            accepted(response).await?;
        }
        Ok(())
    }
}

fn at_root(path: &str) -> String {
    format!("app:/{path}")
}
