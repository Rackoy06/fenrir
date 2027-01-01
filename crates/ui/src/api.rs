//! Thin HTTP client over the shared wire types.

use fenrir_domain::api::*;
use reqwest::{Client, Method, Response};
use serde::{Serialize, de::DeserializeOwned};

#[derive(Clone, PartialEq)]
pub struct Api {
    pub server: String,
    pub token: String,
}

impl Api {
    async fn send<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<Response, String> {
        let url = format!("{}{path}", self.server.trim_end_matches('/'));
        let mut request = Client::new().request(method, url);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| "cannot reach the server".to_string())?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        Err(response
            .text()
            .await
            .ok()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| status.to_string()))
    }

    async fn json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, String> {
        self.send(method, path, body)
            .await?
            .json()
            .await
            .map_err(|_| "unexpected reply".into())
    }

    pub async fn logout(&self) -> Result<(), String> {
        self.send(Method::POST, "/api/logout", None::<&()>)
            .await
            .map(drop)
    }

    pub async fn status(&self) -> Result<Status, String> {
        self.json(Method::GET, "/api/status", None::<&()>).await
    }

    pub async fn setup(&self, body: &SetupRequest) -> Result<Session, String> {
        self.json(Method::POST, "/api/setup", Some(body)).await
    }

    pub async fn login(&self, body: &Credentials) -> Result<Session, String> {
        self.json(Method::POST, "/api/login", Some(body)).await
    }

    pub async fn items(&self) -> Result<Page<Item>, String> {
        self.json(Method::GET, "/api/items?limit=500", None::<&()>)
            .await
    }

    pub async fn series(&self) -> Result<Vec<SeriesCount>, String> {
        self.json(Method::GET, "/api/series", None::<&()>).await
    }

    pub async fn add_and_scan(&self, library: &NewLibrary) -> Result<ScanReport, String> {
        let added: Library = self
            .json(Method::POST, "/api/libraries", Some(library))
            .await?;
        self.json(
            Method::POST,
            &format!("/api/libraries/{}/scan", added.id),
            None::<&()>,
        )
        .await
    }

    pub async fn stream_url(&self, item: i64) -> Result<String, String> {
        let ticket: StreamTicket = self
            .json(
                Method::POST,
                &format!("/api/items/{item}/ticket"),
                None::<&()>,
            )
            .await?;
        Ok(format!(
            "{}{}",
            self.server.trim_end_matches('/'),
            ticket.url
        ))
    }

    pub async fn save_progress(&self, item: i64, progress: &Progress) -> Result<(), String> {
        self.send(
            Method::PUT,
            &format!("/api/items/{item}/progress"),
            Some(progress),
        )
        .await
        .map(drop)
    }
}
