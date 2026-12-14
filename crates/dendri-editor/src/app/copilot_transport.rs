//! In-process, cancellable BYOK requests.

use crate::prefs::{CopilotPref, CopilotProvider};
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;
use ureq::http::HeaderValue;
use url::{Host, Url};

pub(super) struct ProviderHttpRequest {
    provider: CopilotProvider,
    endpoint: Url,
    loopback: bool,
    pub(super) body_json: String,
    auth_header: Option<(&'static str, HeaderValue)>,
}

impl ProviderHttpRequest {
    pub(super) fn new(
        prefs: &CopilotPref,
        api_key: Option<&str>,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<Self, &'static str> {
        let provider = prefs.provider;
        let endpoint = prefs.endpoint_url.trim();
        let endpoint = Url::parse(if endpoint.is_empty() {
            provider.default_endpoint()
        } else {
            endpoint
        })
        .map_err(|_| "Enter a valid provider endpoint URL.")?;
        let loopback = match endpoint.host() {
            Some(Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            Some(Host::Ipv4(host)) => host.is_loopback(),
            Some(Host::Ipv6(host)) => host.is_loopback(),
            None => false,
        };
        if endpoint.host().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.fragment().is_some()
            || endpoint.query_pairs().any(|(key, _)| {
                matches!(
                    key.to_ascii_lowercase().as_str(),
                    "key" | "api_key" | "apikey" | "token" | "access_token" | "authorization"
                )
            })
        {
            return Err("Use a provider URL without embedded credentials or fragments.");
        }
        if endpoint.scheme() != "https"
            && !(endpoint.scheme() == "http" && provider == CopilotProvider::Ollama && loopback)
        {
            return Err("Use HTTPS for provider requests. Local Ollama can use loopback HTTP.");
        }

        let model = prefs.model.trim();
        let model = if model.is_empty() {
            provider.default_model()
        } else {
            model
        };
        let combined = || format!("{system_prompt}\n\nRequest:\n{user_prompt}");
        let (body, auth) = match provider {
            CopilotProvider::LocalOffline => {
                return Err("Local offline mode has no HTTP endpoint.");
            }
            CopilotProvider::OpenAi => (
                json!({"model": model, "messages": [
                    {"role": "system", "content": system_prompt}, {"role": "user", "content": user_prompt}
                ]}),
                api_key.map(|key| ("authorization", format!("Bearer {key}"))),
            ),
            CopilotProvider::Anthropic => (
                json!({"model": model, "max_tokens": 1024, "system": system_prompt,
                      "messages": [{"role": "user", "content": user_prompt}]}),
                api_key.map(|key| ("x-api-key", key.to_owned())),
            ),
            CopilotProvider::Gemini => (
                json!({"contents": [{"parts": [{"text": combined()}]}]}),
                api_key.map(|key| ("x-goog-api-key", key.to_owned())),
            ),
            CopilotProvider::Ollama => (
                json!({"model": model, "prompt": combined(), "stream": false}),
                None,
            ),
        };
        let auth_header = auth
            .map(|(name, value)| {
                let mut value = HeaderValue::from_str(&value)
                    .map_err(|_| "The API key contains invalid characters.")?;
                value.set_sensitive(true);
                Ok::<_, &'static str>((name, value))
            })
            .transpose()?;
        Ok(Self {
            provider,
            endpoint,
            loopback,
            body_json: body.to_string(),
            auth_header,
        })
    }

    fn decode(&self, body: &str) -> Result<String, String> {
        let json: Value =
            serde_json::from_str(body).map_err(|_| "Invalid provider response JSON.".to_owned())?;
        let parts = |pointer, field| {
            json.pointer(pointer)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.get(field).and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
        };
        let reply = match self.provider {
            CopilotProvider::OpenAi => json
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .map(str::to_owned),
            CopilotProvider::Anthropic => parts("/content", "text"),
            CopilotProvider::Gemini => parts("/candidates/0/content/parts", "text"),
            CopilotProvider::Ollama => json
                .get("response")
                .and_then(Value::as_str)
                .map(str::to_owned),
            CopilotProvider::LocalOffline => None,
        };
        let mut reply = reply
            .filter(|text| !text.trim().is_empty())
            .ok_or("Provider response contains no text.")?;
        if let Some((_, header)) = &self.auth_header
            && let Ok(value) = header.to_str()
        {
            let secret = value.strip_prefix("Bearer ").unwrap_or(value);
            if !secret.is_empty() {
                reply = reply.replace(secret, "[redacted]");
            }
        }
        Ok(reply)
    }
}

pub(super) struct ProviderTask {
    agent: ureq::Agent,
    result: Receiver<Result<String, String>>,
}

impl ProviderTask {
    pub(super) fn start(
        request: ProviderHttpRequest,
        ctx: egui::Context,
    ) -> Result<Self, &'static str> {
        Self::spawn(request, ctx, send)
    }

    fn spawn(
        request: ProviderHttpRequest,
        ctx: egui::Context,
        run: impl FnOnce(&ureq::Agent, ProviderHttpRequest) -> Result<String, String> + Send + 'static,
    ) -> Result<Self, &'static str> {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let mut config = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(20)))
            .timeout_resolve(Some(Duration::from_secs(5)))
            .timeout_connect(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .http_status_as_error(false);
        if request.loopback {
            config = config.proxy(None);
        }
        let agent: ureq::Agent = config.build().into();
        let worker_agent = agent.clone();
        let (tx, result) = mpsc::channel();
        thread::Builder::new()
            .name("dendri-copilot-http".to_owned())
            .spawn(move || {
                let _ = tx.send(run(&worker_agent, request));
                ctx.request_repaint();
            })
            .map_err(|_| "The provider worker could not start.")?;
        Ok(Self { agent, result })
    }

    pub(super) fn poll(&self) -> Option<Result<String, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("The provider worker ended early.".to_owned()))
            }
        }
    }
}

impl Drop for ProviderTask {
    fn drop(&mut self) {
        self.agent.clone().shutdown();
    }
}

fn send(agent: &ureq::Agent, request: ProviderHttpRequest) -> Result<String, String> {
    let mut outbound = agent
        .post(request.endpoint.as_str())
        .header("content-type", "application/json");
    if let Some((name, value)) = &request.auth_header {
        outbound = outbound.header(*name, value.clone());
    }
    if request.provider == CopilotProvider::Anthropic {
        outbound = outbound.header("anthropic-version", "2023-06-01");
    }
    let mut response = outbound
        .send(request.body_json.as_bytes())
        .map_err(|error| {
            if matches!(error, ureq::Error::Timeout(_)) {
                "The provider request timed out.".to_owned()
            } else {
                "Could not complete the provider request.".to_owned()
            }
        })?;
    if !response.status().is_success() {
        return Err(format!(
            "Provider returned HTTP status {}.",
            response.status().as_u16()
        ));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(|_| "Could not read the provider response.".to_owned())?;
    request.decode(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_use_private_headers_and_decode_only_the_reply() {
        let secret = "synthetic-api-secret-7564";
        for (provider, header, response) in [
            (
                CopilotProvider::OpenAi,
                Some("authorization"),
                json!({"choices":[{"message":{"content":secret}}]}),
            ),
            (
                CopilotProvider::Anthropic,
                Some("x-api-key"),
                json!({"content":[{"type":"text","text":secret}]}),
            ),
            (
                CopilotProvider::Gemini,
                Some("x-goog-api-key"),
                json!({"candidates":[{"content":{"parts":[{"text":secret}]}}]}),
            ),
            (
                CopilotProvider::Ollama,
                None,
                json!({"response":"local result"}),
            ),
        ] {
            let prefs = CopilotPref {
                provider,
                endpoint_url: provider.default_endpoint().to_owned(),
                ..Default::default()
            };
            let request =
                ProviderHttpRequest::new(&prefs, Some(secret), "Test context", "Test prompt")
                    .unwrap();
            assert!(!request.endpoint.as_str().contains(secret));
            assert!(!request.body_json.contains(secret));
            assert_eq!(request.auth_header.as_ref().map(|(name, _)| *name), header);
            if let Some((_, value)) = &request.auth_header {
                assert!(value.is_sensitive() && value.to_str().unwrap().ends_with(secret));
            }
            assert_eq!(
                request.decode(&response.to_string()).unwrap(),
                header.map_or("local result", |_| "[redacted]")
            );
            let error = request
                .decode("not JSON with synthetic-api-secret-7564")
                .unwrap_err();
            assert!(!error.contains(secret));
        }
    }

    #[test]
    fn endpoint_policy_rejects_plaintext_remote_urls_and_credentials() {
        let mut prefs = CopilotPref {
            provider: CopilotProvider::Ollama,
            ..Default::default()
        };
        for endpoint in [
            "http://example.test/generate",
            "https://user:secret@example.test/generate",
            "https://example.test/generate?%6bey=secret",
            "file:///tmp/test",
        ] {
            prefs.endpoint_url = endpoint.to_owned();
            assert!(ProviderHttpRequest::new(&prefs, Some("synthetic"), "ctx", "request").is_err());
        }
        prefs.endpoint_url = "http://[::1]:11434/api/generate".to_owned();
        assert!(ProviderHttpRequest::new(&prefs, None, "ctx", "request").is_ok());
        prefs.provider = CopilotProvider::OpenAi;
        assert!(ProviderHttpRequest::new(&prefs, Some("synthetic"), "ctx", "request").is_err());
    }

    #[test]
    fn a_delayed_mock_transport_can_be_polled_and_cancelled_without_waiting() {
        let prefs = CopilotPref {
            provider: CopilotProvider::Ollama,
            endpoint_url: CopilotProvider::Ollama.default_endpoint().to_owned(),
            ..Default::default()
        };
        let request = ProviderHttpRequest::new(&prefs, None, "ctx", "request").unwrap();
        let (entered, started) = mpsc::channel();
        let (release, delayed) = mpsc::channel();
        let (finished, exited) = mpsc::channel();
        let mut job = Some(
            ProviderTask::spawn(request, egui::Context::default(), move |_, request| {
                entered.send(()).map_err(|error| error.to_string())?;
                delayed
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|error| error.to_string())?;
                let reply = request.decode(r#"{"response":"late reply"}"#);
                let _ = finished.send(());
                reply
            })
            .unwrap(),
        );
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(job.as_ref().and_then(ProviderTask::poll).is_none());
        drop(job.take());
        release.send(()).unwrap();
        exited.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(job.as_ref().and_then(ProviderTask::poll).is_none());
    }
}
