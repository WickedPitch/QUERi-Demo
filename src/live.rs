use crate::stream_protocol::{SseDecoder, StreamFrame};
use reqwest::{Client, Url, redirect::Policy};
use serde_json::{Value, json};
use std::{env, time::Duration};

pub struct Dispatch {
    url: Url,
    model: String,
    pub prompt: String,
}

impl Dispatch {
    pub fn prepare(prompt: &str) -> Result<Self, &'static str> {
        let raw = env::var("QUERI_DEMO_ENDPOINT").map_err(|_| "Set QUERI_DEMO_ENDPOINT.")?;
        let url = Url::parse(&raw).map_err(|_| "Invalid endpoint.")?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || url.scheme() == "http" && local)
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.path().ends_with("/chat/completions")
        {
            return Err("Use a full HTTPS Chat Completions endpoint, or HTTP on numeric loopback.");
        }
        let model = env::var("QUERI_DEMO_MODEL").map_err(|_| "Set QUERI_DEMO_MODEL.")?;
        if model.is_empty()
            || model.len() > 200
            || !model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c))
        {
            return Err("Invalid model ID.");
        }
        Ok(Self {
            url,
            model,
            prompt: prompt.to_owned(),
        })
    }

    pub fn preview(&self) -> String {
        format!(
            "One request to {}\nModel {} | Maximum output 256 tokens\nOnly user message: {}\nMay incur provider charges. /send approves this request. /cancel discards it.",
            self.url,
            self.model,
            self.prompt.escape_default()
        )
    }

    pub async fn generate(&self, mut emit: impl FnMut(&str)) -> Result<String, &'static str> {
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| "HTTP setup failed.")?;
        let body = json!({"model":self.model,"stream":true,"max_tokens":256,
            "messages":[{"role":"user","content":self.prompt}]});
        let mut request = client.post(self.url.clone()).json(&body);
        if let Ok(key) = env::var("QUERI_DEMO_API_KEY") {
            request = request.bearer_auth(key);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| "Connection failed or timed out.")?;
        if !response.status().is_success() {
            return Err("Provider declined the request.");
        }
        if !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case("text/event-stream"))
            })
        {
            return Err("Provider did not return an event stream.");
        }
        let mut decoder = SseDecoder::new(262144, 32768).map_err(|_| "Invalid stream limit.")?;
        let mut answer = String::new();
        let mut stopped = false;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Interrupted HTTP response.")?
        {
            for frame in decoder
                .push(&chunk)
                .map_err(|_| "Invalid or oversized event stream.")?
            {
                let StreamFrame::Data(bytes) = frame else {
                    continue;
                };
                let event: Value =
                    serde_json::from_slice(&bytes).map_err(|_| "Invalid event JSON.")?;
                let choices = event["choices"].as_array().ok_or("Missing choices.")?;
                if choices.is_empty() && event["usage"].is_object() {
                    continue;
                }
                if stopped || choices.len() != 1 {
                    return Err("Unexpected choices.");
                }
                let choice = &choices[0];
                let delta = &choice["delta"];
                if choice["index"].as_u64() != Some(0)
                    || !delta.is_object()
                    || !(delta["role"].is_null() || delta["role"] == "assistant")
                    || !delta["tool_calls"].is_null()
                    || !delta["function_call"].is_null()
                {
                    return Err("Expected assistant text.");
                }
                if !delta["content"].is_null() {
                    let text = delta["content"].as_str().ok_or("Expected text.")?;
                    if answer.len() + text.len() > 16384 {
                        return Err("Answer exceeds the display limit.");
                    }
                    answer.push_str(text);
                    emit(text);
                }
                if !choice["finish_reason"].is_null() {
                    if choice["finish_reason"] != "stop" {
                        return Err("Provider did not finish the answer.");
                    }
                    stopped = true;
                }
            }
        }
        decoder.finish().map_err(|_| "Incomplete event stream.")?;
        if !stopped || answer.trim().is_empty() {
            return Err("Incomplete text response.");
        }
        Ok(answer)
    }
}
