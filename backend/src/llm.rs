//! The model provider. One trait, so tests use a fake and another vendor can be added
//! without touching the features. The OpenAI implementation uses the Responses API with
//! `store: false` and sends everything inline: no Files, Batch or Assistants APIs, which
//! zero data retention doesn't cover.

use async_trait::async_trait;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub model: String,
    pub system: String,
    /// `(role, text)` with role `user` or `assistant`.
    pub messages: Vec<(&'static str, String)>,
    /// `(name, JSON schema)` for structured output; `None` for plain text.
    pub schema: Option<(&'static str, Value)>,
    pub max_output_tokens: u32,
}

#[derive(Debug, Clone, Default)]
pub struct LlmResponse {
    pub text: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("the AI service is unavailable ({0})")]
    Unavailable(String),
    #[error("the AI service returned something unexpected ({0})")]
    BadResponse(String),
}

#[async_trait]
pub trait Llm: Send + Sync {
    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError>;
    /// True when the moderation check flags the text.
    async fn flagged(&self, text: &str) -> Result<bool, LlmError>;
}

pub struct OpenAi {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    reasoning_effort: Option<String>,
}

impl OpenAi {
    pub fn new(api_key: String, base_url: String, reasoning_effort: Option<String>) -> OpenAi {
        OpenAi {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .expect("HTTP client builds"),
            api_key,
            base_url: base_url.trim_end_matches('/').to_string(),
            reasoning_effort,
        }
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, LlmError> {
        let res = self
            .http
            .post(format!("{}{path}", self.base_url))
            .bearer_auth(&self.api_key)
            .json(body)
            .send()
            .await
            .map_err(|e| LlmError::Unavailable(e.without_url().to_string()))?;
        let status = res.status();
        let v: Value = res
            .json()
            .await
            .map_err(|e| LlmError::BadResponse(e.without_url().to_string()))?;
        if !status.is_success() {
            // The error message may quote the request, so log only the type and code.
            let kind = v["error"]["type"].as_str().unwrap_or("unknown");
            let code = v["error"]["code"].as_str().unwrap_or("");
            return Err(LlmError::Unavailable(format!(
                "HTTP {status} {kind} {code}"
            )));
        }
        Ok(v)
    }
}

/// Build the Responses API body (public for tests).
pub fn responses_body(req: &LlmRequest, reasoning_effort: Option<&str>) -> Value {
    let input: Vec<Value> = req
        .messages
        .iter()
        .map(|(role, text)| json!({ "role": role, "content": text }))
        .collect();
    let mut body = json!({
        "model": req.model,
        "instructions": req.system,
        "input": input,
        "store": false,
        "max_output_tokens": req.max_output_tokens,
    });
    if let Some((name, schema)) = &req.schema {
        body["text"] = json!({
            "format": { "type": "json_schema", "name": name, "schema": schema, "strict": true }
        });
    }
    if let Some(effort) = reasoning_effort {
        body["reasoning"] = json!({ "effort": effort });
    }
    body
}

/// Pull the text and token counts out of a Responses API reply (public for tests).
pub fn parse_response(v: &Value) -> Result<LlmResponse, LlmError> {
    if v["status"].as_str() == Some("incomplete") {
        let why = v["incomplete_details"]["reason"]
            .as_str()
            .unwrap_or("unknown");
        return Err(LlmError::BadResponse(format!("incomplete: {why}")));
    }
    let mut text = String::new();
    for item in v["output"].as_array().into_iter().flatten() {
        if item["type"] != "message" {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("output_text") => text.push_str(part["text"].as_str().unwrap_or("")),
                Some("refusal") => return Err(LlmError::BadResponse("refused".into())),
                _ => {}
            }
        }
    }
    if text.is_empty() {
        return Err(LlmError::BadResponse("no text".into()));
    }
    Ok(LlmResponse {
        text,
        input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: v["usage"]["output_tokens"].as_u64().unwrap_or(0),
    })
}

#[async_trait]
impl Llm for OpenAi {
    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError> {
        let body = responses_body(&req, self.reasoning_effort.as_deref());
        parse_response(&self.post("/responses", &body).await?)
    }

    async fn flagged(&self, text: &str) -> Result<bool, LlmError> {
        let v = self
            .post(
                "/moderations",
                &json!({ "model": "omni-moderation-latest", "input": text }),
            )
            .await?;
        Ok(v["results"][0]["flagged"].as_bool().unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_has_store_false_and_schema() {
        let req = LlmRequest {
            model: "m".into(),
            system: "s".into(),
            messages: vec![("user", "hi".into())],
            schema: Some(("cards", json!({"type": "object"}))),
            max_output_tokens: 100,
        };
        let b = responses_body(&req, Some("low"));
        assert_eq!(b["store"], false);
        assert_eq!(b["text"]["format"]["type"], "json_schema");
        assert_eq!(b["text"]["format"]["strict"], true);
        assert_eq!(b["reasoning"]["effort"], "low");
        assert_eq!(b["input"][0]["role"], "user");
        assert!(responses_body(&req, None).get("reasoning").is_none());
    }

    #[test]
    fn parses_output_text_and_usage() {
        let v = json!({
            "status": "completed",
            "output": [
                {"type": "reasoning", "summary": []},
                {"type": "message", "content": [{"type": "output_text", "text": "hello"}]}
            ],
            "usage": {"input_tokens": 12, "output_tokens": 3}
        });
        let r = parse_response(&v).unwrap();
        assert_eq!(r.text, "hello");
        assert_eq!((r.input_tokens, r.output_tokens), (12, 3));
        assert!(parse_response(&json!({"status": "incomplete"})).is_err());
        assert!(parse_response(&json!({"output": []})).is_err());
    }
}
