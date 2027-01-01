//! A small JSON client for the web APIs of other monitoring systems.

use super::{Failure, MonitorConfig};
use crate::collector::{resolve_secret, tls_client_config};
use reqwest::{header, redirect, Client, RequestBuilder, StatusCode, Url};
use serde::de::DeserializeOwned;
use std::time::Duration;

const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

pub(super) enum Login {
    /// `Authorization: Bearer <user> <secret>`, as Checkmk wants it.
    CheckmkBearer,
    Basic,
}

pub(super) struct Api {
    client: Client,
    login: Login,
    user: String,
    secret: String,
}

impl Api {
    pub(super) fn new(config: &MonitorConfig, login: Login) -> Result<Self, Failure> {
        let reference = config.credential_ref.as_deref().unwrap_or_default();
        let secret = resolve_secret(reference).map_err(Failure::NotRead)?;
        // A redirect could carry the password to another machine.
        let builder = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .redirect(redirect::Policy::none())
            .no_proxy()
            .use_preconfigured_tls(tls_client_config().map_err(Failure::NotRead)?);
        Ok(Self {
            client: builder
                .build()
                .map_err(|e| Failure::NotRead(format!("HTTP client: {e}")))?,
            login,
            user: config.username.clone().unwrap_or_default(),
            secret,
        })
    }

    pub(super) fn get(&self, url: Url) -> RequestBuilder {
        self.client.get(url)
    }

    pub(super) fn post(&self, url: Url) -> RequestBuilder {
        self.client.post(url)
    }

    /// The answer, or its status when it is not a success.
    pub(super) async fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<Result<T, StatusCode>, Failure> {
        let request = request.header(header::ACCEPT, "application/json");
        let request = match self.login {
            Login::CheckmkBearer => request.bearer_auth(format!("{} {}", self.user, self.secret)),
            Login::Basic => request.basic_auth(&self.user, Some(&self.secret)),
        };
        let unreachable = |e: reqwest::Error| Failure::Unreachable(describe(&e.without_url()));
        let mut response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(Failure::Unreachable(format!(
                "the account was refused ({status})"
            )));
        }
        if !status.is_success() {
            return Ok(Err(status));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(Failure::Unreachable("the answer is too large".to_string()));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
            .map(Ok)
            .map_err(|e| Failure::Unreachable(format!("the answer was not understood: {e}")))
    }

    pub(super) async fn read<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, Failure> {
        self.send(request)
            .await?
            .map_err(|status| Failure::Unreachable(format!("the server answered {status}")))
    }
}

/// The chain of causes, where the reason of a failed connection is.
pub(super) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text = format!("{text}: {cause_text}");
        }
        source = cause.source();
    }
    text
}
