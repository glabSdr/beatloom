//! HTTP client for Anthropic and OpenAI-compatible chat APIs, with retries.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    #[default]
    Anthropic,
    OpenaiCompatible,
}

impl Provider {
    pub fn default_base_url(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenaiCompatible => "https://api.openai.com/v1",
        }
    }
    pub fn default_model(self) -> &'static str {
        match self {
            Provider::Anthropic => "claude-opus-5-5",
            Provider::OpenaiCompatible => "",
        }
    }
    pub fn env_key(self) -> &'static str {
        match self {
            Provider::Anthropic => "ANTHROPIC_API_KEY",
            Provider::OpenaiCompatible => "OPENAI_API_KEY",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiSettings {
    #[serde(default)]
    pub provider: Provider,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    /// Sample files (relative paths) the model may use.
    #[serde(skip)]
    pub available_samples: Vec<String>,
}

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings {
            provider: Provider::Anthropic,
            base_url: Provider::Anthropic.default_base_url().into(),
            api_key: String::new(),
            model: Provider::Anthropic.default_model().into(),
            available_samples: Vec::new(),
        }
    }
}

impl AiSettings {
    /// API key from settings, else from the provider's environment variable.
    pub fn effective_key(&self) -> Option<String> {
        let k = self.api_key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
        std::env::var(self.provider.env_key()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AiError {
    MissingKey(Provider),
    MissingModel,
    InvalidUrl(String),
    /// Network failure (offline, DNS, TLS, timeout).
    Network(String),
    Auth(u16, String),
    RateLimited(String),
    Server(u16, String),
    Http(u16, String),
    Refused(String),
    BadResponse(String),
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AiError::MissingKey(p) => write!(f, "No API key set. Enter one in the AI settings (or set {}).", p.env_key()),
            AiError::MissingModel => write!(f, "No model set. Enter a model name in the AI settings."),
            AiError::InvalidUrl(u) => write!(f, "The base URL \"{u}\" is not a valid http(s) URL."),
            AiError::Network(e) => write!(f, "Could not reach the AI service — check your internet connection and base URL. ({e})"),
            AiError::Auth(c, m) => write!(f, "The AI service rejected the API key (HTTP {c}). {m}"),
            AiError::RateLimited(m) => write!(f, "The AI service is rate limiting requests (HTTP 429) and still was after 3 retries. Try again in a minute. {m}"),
            AiError::Server(c, m) => write!(f, "The AI service had an error (HTTP {c}) and still did after 3 retries. Try again later. {m}"),
            AiError::Http(c, m) => write!(f, "The AI request failed (HTTP {c}). {m}"),
            AiError::Refused(m) => write!(f, "The model declined this request. {m}"),
            AiError::BadResponse(m) => write!(f, "Unexpected response from the AI service: {m}"),
        }
    }
}
impl std::error::Error for AiError {}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
    pub retry_after: Option<Duration>,
}

/// Abstracts the HTTP layer so retry/parse logic is testable without a network.
pub trait Transport: Send + Sync {
    /// `Err` only for transport failures; HTTP error statuses come back as `Ok`.
    fn post_json(&self, url: &str, headers: &[(&str, String)], body: &Value) -> Result<HttpResponse, String>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(300)).build();
        UreqTransport { agent }
    }
}

impl Transport for UreqTransport {
    fn post_json(&self, url: &str, headers: &[(&str, String)], body: &Value) -> Result<HttpResponse, String> {
        let mut req = self.agent.post(url).set("content-type", "application/json");
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let to_resp = |r: ureq::Response| {
            let status = r.status();
            let retry_after = r.header("retry-after").and_then(|v| v.trim().parse::<f64>().ok()).map(|s| Duration::from_secs_f64(s.clamp(0.0, 60.0)));
            let body = r.into_string().unwrap_or_default();
            HttpResponse { status, body, retry_after }
        };
        match req.send_string(&body.to_string()) {
            Ok(r) => Ok(to_resp(r)),
            Err(ureq::Error::Status(_, r)) => Ok(to_resp(r)),
            Err(ureq::Error::Transport(t)) => Err(t.to_string()),
        }
    }
}

pub const MAX_RETRIES: u32 = 3;

/// Anthropic models that accept `fallbacks: "default"` (server-side refusal fallback).
const FALLBACK_MODELS: &[&str] = &["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];

fn api_error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect())
}

fn build_request(s: &AiSettings, key: &str, user_prompt: &str) -> (String, Vec<(&'static str, String)>, Value) {
    let base = s.base_url.trim().trim_end_matches('/');
    let system = crate::prompt::system_prompt(&s.available_samples);
    match s.provider {
        Provider::Anthropic => {
            let url = if base.ends_with("/v1") { format!("{base}/messages") } else { format!("{base}/v1/messages") };
            let mut headers = vec![("x-api-key", key.to_string()), ("anthropic-version", "2026-10-21".to_string())];
            let mut body = json!({
                "model": s.model.trim(),
                "max_tokens": 16000,
                "system": system,
                "messages": [{"role": "user", "content": user_prompt}],
            });
            // Server-side refusal fallback for models that support it.
            if FALLBACK_MODELS.contains(&s.model.trim()) {
                headers.push(("anthropic-beta", "server-side-fallback-2026-07-01".to_string()));
                body["fallbacks"] = json!("default");
            }
            (url, headers, body)
        }
        Provider::OpenaiCompatible => {
            let url = format!("{base}/chat/completions");
            let headers = vec![("authorization", format!("Bearer {key}"))];
            let body = json!({
                "model": s.model.trim(),
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user_prompt}
                ],
            });
            (url, headers, body)
        }
    }
}

fn extract_text(provider: Provider, body: &str) -> Result<String, AiError> {
    let v: Value = serde_json::from_str(body).map_err(|e| AiError::BadResponse(format!("not JSON ({e})")))?;
    match provider {
        Provider::Anthropic => {
            if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                let why = v.pointer("/stop_details/explanation").and_then(Value::as_str).unwrap_or("");
                return Err(AiError::Refused(why.to_string()));
            }
            let text: String = v
                .get("content")
                .and_then(Value::as_array)
                .map(|blocks| blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            if text.trim().is_empty() {
                return Err(AiError::BadResponse("no text in the reply".into()));
            }
            if v.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
                return Err(AiError::BadResponse("the reply was cut off (max_tokens); ask for a shorter song".into()));
            }
            Ok(text)
        }
        Provider::OpenaiCompatible => v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| AiError::BadResponse("no choices[0].message.content".into())),
    }
}

/// Send the prompt and return the model's text. Retries 429/5xx/network errors up to
/// [`MAX_RETRIES`] times with exponential backoff (1 s, 2 s, 4 s; honours `retry-after`).
pub fn generate(s: &AiSettings, user_prompt: &str, t: &dyn Transport, sleep: &dyn Fn(Duration)) -> Result<String, AiError> {
    let key = s.effective_key().ok_or(AiError::MissingKey(s.provider))?;
    if s.model.trim().is_empty() {
        return Err(AiError::MissingModel);
    }
    let base = s.base_url.trim();
    if !(base.starts_with("https://") || base.starts_with("http://")) || base.len() < 10 {
        return Err(AiError::InvalidUrl(base.to_string()));
    }
    let (url, headers, body) = build_request(s, &key, user_prompt);
    let mut attempt = 0;
    loop {
        let result = t.post_json(&url, &headers, &body);
        let retryable: AiError = match result {
            Ok(r) if (200..300).contains(&r.status) => return extract_text(s.provider, &r.body),
            Ok(r) if r.status == 401 || r.status == 403 => return Err(AiError::Auth(r.status, api_error_message(&r.body))),
            Ok(r) if r.status == 429 => {
                if attempt >= MAX_RETRIES {
                    return Err(AiError::RateLimited(api_error_message(&r.body)));
                }
                sleep(r.retry_after.unwrap_or(Duration::from_secs(1 << attempt)));
                attempt += 1;
                continue;
            }
            Ok(r) if r.status >= 500 => AiError::Server(r.status, api_error_message(&r.body)),
            Ok(r) => return Err(AiError::Http(r.status, api_error_message(&r.body))),
            Err(e) => AiError::Network(e),
        };
        if attempt >= MAX_RETRIES {
            return Err(retryable);
        }
        sleep(Duration::from_secs(1 << attempt));
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Call = (String, Vec<(String, String)>, Value);

    struct Mock {
        replies: Mutex<Vec<Result<HttpResponse, String>>>,
        calls: Mutex<Vec<Call>>,
    }

    impl Mock {
        fn new(mut replies: Vec<Result<HttpResponse, String>>) -> Self {
            replies.reverse();
            Mock { replies: Mutex::new(replies), calls: Mutex::new(Vec::new()) }
        }
        fn calls(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl Transport for Mock {
        fn post_json(&self, url: &str, headers: &[(&str, String)], body: &Value) -> Result<HttpResponse, String> {
            self.calls.lock().unwrap().push((url.into(), headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), body.clone()));
            self.replies.lock().unwrap().pop().expect("unexpected extra request")
        }
    }

    fn ok(body: Value) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status: 200, body: body.to_string(), retry_after: None })
    }
    fn status(code: u16) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status: code, body: r#"{"error":{"message":"nope"}}"#.into(), retry_after: None })
    }

    fn settings() -> AiSettings {
        AiSettings { api_key: "test-key".into(), ..AiSettings::default() }
    }

    #[test]
    fn anthropic_request_shape_and_text() {
        let m = Mock::new(vec![ok(json!({"content":[{"type":"thinking","thinking":""},{"type":"text","text":"{\"a\":1}"}],"stop_reason":"end_turn"}))]);
        let out = generate(&settings(), "make a song", &m, &|_| {}).unwrap();
        assert_eq!(out, "{\"a\":1}");
        let calls = m.calls.lock().unwrap();
        let (url, headers, body) = &calls[0];
        assert_eq!(url, "https://api.anthropic.com/v1/messages");
        assert!(headers.iter().any(|(k, v)| k == "x-api-key" && v == "test-key"));
        assert!(headers.iter().any(|(k, v)| k == "anthropic-version" && v == "2026-10-21"));
        assert_eq!(body["model"], "claude-opus-5-5");
        assert!(body.get("temperature").is_none());
        assert_eq!(body["fallbacks"], "default");
        assert!(headers.iter().any(|(k, v)| k == "anthropic-beta" && v == "server-side-fallback-2026-07-01"));
        assert_eq!(body["messages"][0]["content"], "make a song");
    }

    #[test]
    fn openai_compatible_shape() {
        let s = AiSettings { provider: Provider::OpenaiCompatible, base_url: "http://localhost:11434/v1/".into(), model: "local".into(), api_key: "k".into(), ..Default::default() };
        let m = Mock::new(vec![ok(json!({"choices":[{"message":{"content":"hi"}}]}))]);
        assert_eq!(generate(&s, "p", &m, &|_| {}).unwrap(), "hi");
        let calls = m.calls.lock().unwrap();
        assert_eq!(calls[0].0, "http://localhost:11434/v1/chat/completions");
        assert!(calls[0].1.iter().any(|(k, v)| k == "authorization" && v == "Bearer k"));
    }

    #[test]
    fn retries_429_and_5xx_with_backoff_then_succeeds() {
        let m = Mock::new(vec![status(429), status(503), status(529), ok(json!({"content":[{"type":"text","text":"x"}]}))]);
        let slept = Mutex::new(Vec::new());
        let out = generate(&settings(), "p", &m, &|d| slept.lock().unwrap().push(d));
        assert_eq!(out.unwrap(), "x");
        assert_eq!(m.calls(), 4);
        assert_eq!(*slept.lock().unwrap(), vec![Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)]);
    }

    #[test]
    fn gives_up_after_three_retries_with_readable_error() {
        let m = Mock::new(vec![status(429), status(429), status(429), status(429)]);
        let e = generate(&settings(), "p", &m, &|_| {}).unwrap_err();
        assert_eq!(m.calls(), 4);
        assert!(matches!(e, AiError::RateLimited(_)));
        assert!(e.to_string().contains("3 retries"));
        let m = Mock::new(vec![status(500), status(502), status(503), status(500)]);
        assert!(matches!(generate(&settings(), "p", &m, &|_| {}).unwrap_err(), AiError::Server(500, _)));
    }

    #[test]
    fn retry_after_header_is_honoured() {
        let m = Mock::new(vec![Ok(HttpResponse { status: 429, body: "{}".into(), retry_after: Some(Duration::from_secs(7)) }), ok(json!({"content":[{"type":"text","text":"x"}]}))]);
        let slept = Mutex::new(Vec::new());
        generate(&settings(), "p", &m, &|d| slept.lock().unwrap().push(d)).unwrap();
        assert_eq!(*slept.lock().unwrap(), vec![Duration::from_secs(7)]);
    }

    #[test]
    fn offline_is_retried_then_reported() {
        let m = Mock::new(vec![Err("dns error".into()), Err("dns error".into()), Err("dns error".into()), Err("dns error".into())]);
        let e = generate(&settings(), "p", &m, &|_| {}).unwrap_err();
        assert!(e.to_string().contains("internet connection"));
    }

    #[test]
    fn no_retry_on_auth_or_bad_request() {
        let m = Mock::new(vec![status(401)]);
        assert!(matches!(generate(&settings(), "p", &m, &|_| {}).unwrap_err(), AiError::Auth(401, _)));
        let m = Mock::new(vec![status(400)]);
        assert!(matches!(generate(&settings(), "p", &m, &|_| {}).unwrap_err(), AiError::Http(400, _)));
        assert_eq!(m.calls(), 1);
    }

    #[test]
    fn missing_key_model_url() {
        // Make sure the env fallback can't satisfy the key for this test.
        let s = AiSettings { provider: Provider::OpenaiCompatible, api_key: String::new(), model: "m".into(), base_url: "https://x.invalid/v1".into(), ..Default::default() };
        if std::env::var_os("OPENAI_API_KEY").is_none() {
            let m = Mock::new(vec![]);
            assert_eq!(generate(&s, "p", &m, &|_| {}).unwrap_err(), AiError::MissingKey(Provider::OpenaiCompatible));
            assert_eq!(m.calls(), 0);
        }
        let s = AiSettings { model: " ".into(), ..settings() };
        assert_eq!(generate(&s, "p", &Mock::new(vec![]), &|_| {}).unwrap_err(), AiError::MissingModel);
        let s = AiSettings { base_url: "ftp://x".into(), ..settings() };
        assert!(matches!(generate(&s, "p", &Mock::new(vec![]), &|_| {}).unwrap_err(), AiError::InvalidUrl(_)));
    }

    #[test]
    fn refusal_and_truncation_are_readable() {
        let m = Mock::new(vec![ok(json!({"content":[],"stop_reason":"refusal","stop_details":{"explanation":"policy"}}))]);
        assert!(matches!(generate(&settings(), "p", &m, &|_| {}).unwrap_err(), AiError::Refused(_)));
        let m = Mock::new(vec![ok(json!({"content":[{"type":"text","text":"{"}],"stop_reason":"max_tokens"}))]);
        assert!(generate(&settings(), "p", &m, &|_| {}).unwrap_err().to_string().contains("cut off"));
    }
}
