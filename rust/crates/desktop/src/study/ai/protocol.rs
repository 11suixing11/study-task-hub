use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};
use url::{Host, Url};

use super::{Config, Result};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::study) enum Protocol {
    Chat,
    Responses,
    Anthropic,
    Gemini,
    OllamaChat,
    OllamaGenerate,
    DashScope,
    AzureChat,
    Cohere,
    LmStudio,
}

impl Protocol {
    pub const ALL: [Self; 10] = [
        Self::Chat,
        Self::Responses,
        Self::Anthropic,
        Self::Gemini,
        Self::OllamaChat,
        Self::OllamaGenerate,
        Self::DashScope,
        Self::AzureChat,
        Self::Cohere,
        Self::LmStudio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "OpenAI 兼容 · Chat Completions",
            Self::Responses => "OpenAI · Responses",
            Self::Anthropic => "Anthropic · Messages",
            Self::Gemini => "Gemini · generateContent",
            Self::OllamaChat => "Ollama · Chat",
            Self::OllamaGenerate => "Ollama · Generate",
            Self::DashScope => "通义千问 · DashScope 原生",
            Self::AzureChat => "Azure OpenAI · Chat v1",
            Self::Cohere => "Cohere · Chat v2",
            Self::LmStudio => "LM Studio · Chat v1",
        }
    }

    pub fn base(self) -> &'static str {
        match self {
            Self::Chat | Self::Responses => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OllamaChat | Self::OllamaGenerate => "http://127.0.0.1:11434",
            Self::DashScope => "https://dashscope.aliyuncs.com/api/v1",
            Self::AzureChat => "",
            Self::Cohere => "https://api.cohere.com/v2",
            Self::LmStudio => "http://127.0.0.1:1234/api/v1",
        }
    }

    // Accept a service root, versioned base (including a reverse-proxy prefix), or full URL.
    fn path(self, base: &str, model: &str) -> Result<String> {
        let gemini;
        let (version, route) = match self {
            Self::Chat => ("v1", "chat/completions"),
            Self::Responses => ("v1", "responses"),
            Self::Anthropic => ("v1", "messages"),
            Self::Gemini => {
                let name = model.strip_prefix("models/").unwrap_or(model);
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return Err("请填写 Gemini 模型 ID");
                }
                gemini = format!("models/{name}:generateContent");
                ("v1beta", gemini.as_str())
            }
            Self::OllamaChat => ("api", "chat"),
            Self::OllamaGenerate => ("api", "generate"),
            Self::DashScope => ("api/v1", "services/aigc/text-generation/generation"),
            Self::AzureChat => ("openai/v1", "chat/completions"),
            Self::Cohere => ("v2", "chat"),
            Self::LmStudio => ("api/v1", "chat"),
        };
        let path = base.trim_end_matches('/');
        if path.ends_with(&format!("/{route}")) {
            return Ok(path.into());
        }
        if self == Self::Gemini && path.ends_with(":generateContent") {
            return Err("接口地址中的模型与填写的模型不一致");
        }
        if path.is_empty() {
            return Ok(format!("/{version}/{route}"));
        }
        if self == Self::AzureChat && path.ends_with("/openai") {
            return Ok(format!("{path}/v1/{route}"));
        }
        Ok(format!("{path}/{route}"))
    }

    fn body(self, model: &str, prompt: &str) -> Value {
        let messages = json!([{"role":"user", "content":prompt}]);
        match self {
            Self::Chat | Self::AzureChat | Self::Cohere => {
                json!({"model":model, "messages":messages, "stream":false})
            }
            Self::Responses | Self::LmStudio => {
                json!({"model":model, "input":prompt, "store":false, "stream":false})
            }
            Self::Anthropic => json!({"model":model, "messages":messages, "max_tokens":4096}),
            Self::Gemini => json!({"contents":[{"role":"user","parts":[{"text":prompt}]}]}),
            Self::OllamaChat => {
                json!({"model":model,"messages":messages,"stream":false,"format":"json"})
            }
            Self::OllamaGenerate => {
                json!({"model":model,"prompt":prompt,"stream":false,"format":"json"})
            }
            Self::DashScope => {
                json!({"model":model,"input":{"messages":messages},"parameters":{"result_format":"message"}})
            }
        }
    }

    fn extract(self, reply: &Value) -> Option<String> {
        if !reply["error"].is_null() {
            return None;
        }
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let output = match self {
            Self::Chat | Self::AzureChat | Self::DashScope => {
                let root = if self == Self::DashScope {
                    &reply["output"]
                } else {
                    reply
                };
                let first = &root["choices"][0];
                if !finished(&first["finish_reason"], &["stop"])
                    || !first["message"]["refusal"].is_null()
                {
                    return None;
                }
                let content = &first["message"]["content"];
                text(content).or_else(|| blocks(content, "text"))
            }
            Self::Responses | Self::LmStudio => {
                if !finished(&reply["status"], &["completed"]) {
                    return None;
                }
                if self == Self::Responses && reply.get("output").is_none() {
                    return text(&reply["output_text"]).filter(|s| !s.trim().is_empty());
                }
                let message = reply["output"]
                    .as_array()?
                    .iter()
                    .find(|item| item["type"] == "message")?;
                if !finished(&message["status"], &["completed"]) {
                    return None;
                }
                if self == Self::LmStudio {
                    text(&message["content"])
                } else {
                    blocks(&message["content"], "output_text")
                }
            }
            Self::Anthropic => {
                if !finished(&reply["stop_reason"], &["end_turn", "stop_sequence"]) {
                    return None;
                }
                blocks(&reply["content"], "text")
            }
            Self::Cohere => {
                if !finished(&reply["finish_reason"], &["COMPLETE"]) {
                    return None;
                }
                blocks(&reply["message"]["content"], "text")
            }
            Self::Gemini => {
                let first = &reply["candidates"][0];
                if !finished(&first["finishReason"], &["STOP"]) {
                    return None;
                }
                Some(
                    first["content"]["parts"]
                        .as_array()?
                        .iter()
                        .filter(|part| part["thought"] != true)
                        .filter_map(|part| part["text"].as_str())
                        .collect(),
                )
            }
            Self::OllamaChat | Self::OllamaGenerate => {
                if reply["done"] != true || !finished(&reply["done_reason"], &["stop"]) {
                    return None;
                }
                if self == Self::OllamaChat {
                    text(&reply["message"]["content"])
                } else {
                    text(&reply["response"])
                }
            }
        }?;
        (!output.trim().is_empty()).then_some(output)
    }
}

fn finished(reason: &Value, valid: &[&str]) -> bool {
    reason.is_null() || reason.as_str().is_some_and(|s| valid.contains(&s))
}
fn blocks(value: &Value, kind: &str) -> Option<String> {
    Some(
        value
            .as_array()?
            .iter()
            .filter(|part| part["type"] == kind)
            .filter_map(|part| part["text"].as_str())
            .collect(),
    )
}

pub(super) struct Endpoint {
    url: Url,
    pub local: bool,
}

impl Endpoint {
    pub(super) fn origin(&self) -> String {
        self.url.origin().ascii_serialization()
    }
}

impl Config {
    pub(super) fn endpoint(&self) -> Result<Endpoint> {
        let raw = self.base.trim();
        if raw.len() > 2048
            || raw.contains(['\\', '?', '#', '@'])
            || raw.chars().any(char::is_whitespace)
            || !(raw.starts_with("http://") || raw.starts_with("https://"))
        {
            return Err("请填写不含账号、参数或片段的接口地址");
        }
        let mut url = Url::parse(raw).map_err(|_| "接口地址无效")?;
        let local = match url.host().ok_or("缺少主机地址")? {
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
            Host::Domain("localhost") => {
                // Never depend on DNS or ambient proxies to keep HTTP on this machine.
                url.set_ip_host(std::net::Ipv4Addr::LOCALHOST.into())
                    .map_err(|_| "本机地址无效")?;
                true
            }
            _ => false,
        };
        if !local && url.scheme() != "https" {
            return Err("远程接口必须使用 HTTPS，HTTP 仅限本机");
        }
        if self.model.trim().is_empty()
            || self.model.len() > 256
            || self
                .model
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("请填写模型 ID 或部署名，不能包含空格");
        }
        if self.key.len() > 4096 || !self.key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("密钥过长或含空白、非法字符");
        }
        url.set_path(&self.protocol.path(url.path(), &self.model)?);
        Ok(Endpoint { url, local })
    }

    pub(super) fn request(
        &self,
        agent: &Agent,
        endpoint: &Endpoint,
        prompt: &str,
    ) -> Result<String> {
        let mut request = agent
            .post(endpoint.url.as_str())
            .header("content-type", "application/json");
        if self.protocol == Protocol::Anthropic {
            request = request.header("anthropic-version", "2023-06-01");
        }
        if !self.key.is_empty() {
            request = match self.protocol {
                Protocol::Anthropic => request.header("x-api-key", &self.key),
                Protocol::Gemini => request.header("x-goog-api-key", &self.key),
                Protocol::AzureChat => request.header("api-key", &self.key),
                _ => request.header("authorization", format!("Bearer {}", self.key)),
            };
        }
        let body = self.protocol.body(&self.model, prompt);
        // Never forward the URL, raw HTTP errors, provider messages or response bodies to diagnostics.
        let mut response = request
            .send(body.to_string().as_bytes())
            .map_err(|err| match err {
                ureq::Error::Timeout(_) => "模型请求超时",
                ureq::Error::NativeTls(_) | ureq::Error::Tls(_) => "无法验证模型接口的安全连接",
                _ => "无法连接模型，请检查地址和服务状态",
            })?;
        match response.status().as_u16() {
            200..=299 => {}
            300..=399 => return Err("模型接口发生跳转，请改填最终地址"),
            401 | 403 => return Err("模型鉴权失败，请检查密钥和权限"),
            429 => return Err("模型限流或额度不足，请稍后再试"),
            400..=499 => return Err("模型请求被拒绝，请检查协议、地址和模型 ID"),
            _ => return Err("模型服务暂不可用"),
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|_| "模型响应过大或读取失败")?;
        let reply: Value = serde_json::from_slice(&bytes).map_err(|_| "模型接口未返回 JSON")?;
        self.protocol
            .extract(&reply)
            .ok_or("模型未返回完整答案，请核对协议或模型状态")
    }
}

pub(super) fn client() -> Agent {
    Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into()
}
