//! The model provider. One trait, so tests use a fake and another vendor can be added
//! without touching the features. The OpenAI implementation uses the Responses API with
//! `store: false` and sends everything inline: no Files, Batch or Assistants APIs, which
//! zero data retention doesn't cover. The Ollama implementation talks to a model running on
//! the same computer, for free local prototyping in developer mode.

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

/// A local model served by [Ollama](https://ollama.com) through its `/api/chat` endpoint.
/// Nothing leaves the computer. Ollama has no moderation endpoint, so `flagged` is always
/// false, which is why the config allows Ollama only in developer mode.
pub struct Ollama {
    http: reqwest::Client,
    base_url: String,
    think: Option<bool>,
    num_ctx: u32,
}

impl Ollama {
    pub fn new(base_url: String, think: Option<bool>, num_ctx: u32) -> Ollama {
        Ollama {
            http: reqwest::Client::builder()
                // A laptop without a graphics card can take minutes for a batch of cards.
                .timeout(std::time::Duration::from_secs(600))
                .build()
                .expect("HTTP client builds"),
            base_url: base_url.trim_end_matches('/').to_string(),
            think,
            num_ctx,
        }
    }
}

/// Build the `/api/chat` body (public for tests).
pub fn ollama_body(req: &LlmRequest, think: Option<bool>, num_ctx: u32) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": req.system })];
    messages.extend(
        req.messages
            .iter()
            .map(|(role, text)| json!({ "role": role, "content": text })),
    );
    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "stream": false,
        "options": { "num_predict": req.max_output_tokens, "num_ctx": num_ctx },
    });
    if let Some((_, schema)) = &req.schema {
        // Ollama constrains the output to this JSON schema.
        body["format"] = schema.clone();
    }
    if let Some(t) = think {
        body["think"] = json!(t);
    }
    body
}

/// Pull the text and token counts out of an `/api/chat` reply (public for tests).
pub fn parse_ollama(v: &Value) -> Result<LlmResponse, LlmError> {
    if v["done_reason"].as_str() == Some("length") {
        return Err(LlmError::BadResponse(
            "incomplete: max_output_tokens".into(),
        ));
    }
    let text = v["message"]["content"].as_str().unwrap_or("").to_string();
    if text.trim().is_empty() {
        return Err(LlmError::BadResponse("no text".into()));
    }
    Ok(LlmResponse {
        text,
        input_tokens: v["prompt_eval_count"].as_u64().unwrap_or(0),
        output_tokens: v["eval_count"].as_u64().unwrap_or(0),
    })
}

#[async_trait]
impl Llm for Ollama {
    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError> {
        let body = ollama_body(&req, self.think, self.num_ctx);
        let res = self
            .http
            .post(format!("{}/api/chat", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                LlmError::Unavailable(format!(
                    "can't reach Ollama at {} (is it running?): {}",
                    self.base_url,
                    e.without_url()
                ))
            })?;
        let status = res.status();
        let v: Value = res
            .json()
            .await
            .map_err(|e| LlmError::BadResponse(e.without_url().to_string()))?;
        if !status.is_success() {
            // Ollama's errors are short and don't quote the request, e.g. "model not found".
            let msg = v["error"].as_str().unwrap_or("unknown");
            return Err(LlmError::Unavailable(format!(
                "Ollama HTTP {status}: {msg}"
            )));
        }
        parse_ollama(&v)
    }

    async fn flagged(&self, _text: &str) -> Result<bool, LlmError> {
        Ok(false)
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

    #[test]
    fn ollama_body_has_system_schema_and_limit() {
        let req = LlmRequest {
            model: "gemma4:e4b".into(),
            system: "s".into(),
            messages: vec![("user", "hi".into()), ("assistant", "yo".into())],
            schema: Some(("cards", json!({"type": "object"}))),
            max_output_tokens: 100,
        };
        let b = ollama_body(&req, Some(false), 8192);
        assert_eq!(b["options"]["num_ctx"], 8192);
        assert_eq!(b["stream"], false);
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][2]["content"], "yo");
        assert_eq!(b["format"]["type"], "object");
        assert_eq!(b["options"]["num_predict"], 100);
        assert_eq!(b["think"], false);
        let plain = LlmRequest {
            schema: None,
            ..req
        };
        let b = ollama_body(&plain, None, 8192);
        assert!(b.get("format").is_none() && b.get("think").is_none());
    }

    #[test]
    fn parses_ollama_reply() {
        let v = json!({
            "message": {"role": "assistant", "content": "hello"},
            "done": true, "done_reason": "stop",
            "prompt_eval_count": 20, "eval_count": 4
        });
        let r = parse_ollama(&v).unwrap();
        assert_eq!(r.text, "hello");
        assert_eq!((r.input_tokens, r.output_tokens), (20, 4));
        assert!(
            parse_ollama(&json!({"done_reason": "length", "message": {"content": "x"}})).is_err()
        );
        assert!(parse_ollama(&json!({"message": {"content": ""}})).is_err());
    }
}
