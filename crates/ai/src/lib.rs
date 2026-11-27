//! AI arrangement module.
//!
//! The language model only composes *structured data* following the contract in
//! [`contract`]; it never produces audio. A response is parsed, fully validated and
//! only then applied to a **copy** of the project — never partially.

pub mod apply;
pub mod client;
pub mod contract;
pub mod prompt;

pub use apply::apply_arrangement;
pub use client::{generate, AiError, AiSettings, HttpResponse, Provider, Transport, UreqTransport};
pub use contract::{parse_response, validate, Arrangement};

/// Full pipeline used by the app: request → parse → validate.
pub fn generate_arrangement(settings: &AiSettings, user_prompt: &str, transport: &dyn Transport) -> Result<Arrangement, String> {
    let text = generate(settings, user_prompt, transport, &|d| std::thread::sleep(d)).map_err(|e| e.to_string())?;
    let arr = parse_response(&text)?;
    validate(&arr).map_err(|errs| format!("The AI response was rejected:\n• {}", errs.join("\n• ")))?;
    Ok(arr)
}
