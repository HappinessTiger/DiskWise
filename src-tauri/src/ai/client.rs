use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::ai::config::AiProviderConfig;
use crate::ai::context::DiagnosisContext;
use crate::error::{AppResult, DiskWiseError};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiDiagnosisResult {
    pub identity: String,
    /// "safe" | "rebuildable" | "guided" | "protected"
    pub safety_tier: String,
    pub can_delete_directly: bool,
    pub explanation: String,
    pub risks: String,
    pub recommended_steps: Vec<String>,
    pub confidence: String,
    pub model_used: String,
    pub latency_ms: u64,
    pub raw_fallback: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiChatResponse {
    choices: Vec<OpenAiChoice>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    message: OpenAiMessage,
}

#[derive(Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParsedAiPayload {
    identity: Option<String>,
    safety_tier: Option<String>,
    can_delete_directly: Option<bool>,
    explanation: Option<String>,
    risks: Option<String>,
    recommended_steps: Option<Vec<String>>,
    confidence: Option<String>,
}

fn build_http_client(timeout_secs: u64) -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(12))
        .user_agent("DiskWise/0.1.0")
        .build()
        .map_err(|e| DiskWiseError::Other(format!("Failed to initialize HTTP client: {}", e)))
}

fn chat_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{}/chat/completions", trimmed)
    }
}

/// Sends a lightweight 1-turn ping to verify API URL, model ID, and credentials.
pub async fn test_ai_provider_connection(cfg: &AiProviderConfig) -> AppResult<String> {
    if !cfg.is_ready() {
        return Err(DiskWiseError::Other(
            "请先填写完整的 Base URL、Model 名称及 API Key（本地 Ollama 可不填 Key）。".into(),
        ));
    }

    let client = build_http_client(20)?;
    let url = chat_completions_url(&cfg.base_url);
    let start = Instant::now();

    let body = serde_json::json!({
        "model": cfg.model.trim(),
        "messages": [
            { "role": "user", "content": "Reply with OK only." }
        ],
        "max_tokens": 16,
        "temperature": 0.0
    });

    let mut req = client.post(&url).json(&body);
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| DiskWiseError::Other(format!("请求失败（请检查网络/代理或 Base URL）：{}", e)))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = text.chars().take(240).collect();
        return Err(DiskWiseError::Other(format!(
            "接口返回错误 HTTP {}：{}",
            status.as_u16(),
            snippet
        )));
    }

    let parsed: OpenAiChatResponse = serde_json::from_str(&text)
        .map_err(|e| DiskWiseError::Other(format!("接口响应格式不是标准 OpenAI 兼容 JSON：{}", e)))?;

    let reply = parsed
        .choices
        .first()
        .and_then(|c| c.message.content.clone())
        .unwrap_or_else(|| "OK".to_string());

    Ok(format!(
        "连接成功（耗时 {} ms，模型响应：{}）",
        start.elapsed().as_millis(),
        reply.trim().chars().take(40).collect::<String>()
    ))
}

/// Calls the user's configured OpenAI-compatible LLM API to diagnose an unfamiliar Windows
/// directory or large file into a structured, conservative safety report.
pub async fn run_ai_diagnosis_request(
    cfg: &AiProviderConfig,
    ctx: &DiagnosisContext,
    locale: &str,
) -> AppResult<AiDiagnosisResult> {
    if !cfg.is_ready() {
        return Err(DiskWiseError::Other(
            "尚未配置 AI 模型接口，请先点击「配置模型接口」填写 API Key，或点击「复制脱敏提示词」免费手动咨询。".into(),
        ));
    }

    let start = Instant::now();
    let client = build_http_client(45)?;
    let url = chat_completions_url(&cfg.base_url);

    let lang_instruction = if locale == "en-US" {
        "Respond strictly in English."
    } else {
        "所有文本字段请严格使用简洁易懂的简体中文（人话解释）。"
    };

    let system_prompt = format!(
        "You are a conservative Windows disk space & software safety analyst built into DiskWise.\n\
         Your top priority is DATA SAFETY: never tell a user to directly delete a folder if it might contain \
         login cookies, browser profiles, chat history, project drafts, databases, or OS components — even if \
         the folder is misleadingly named 'cache' (for example, AdsPower's .ADSPOWER_GLOBAL\\cache contains browser profiles!).\n\
         {lang_instruction}\n\
         Return ONLY a valid JSON object (no markdown fences, no extra prose) with these exact camelCase keys:\n\
         {{\n\
           \"identity\": \"Short software name & folder role\",\n\
           \"safetyTier\": \"safe | rebuildable | guided | protected\",\n\
           \"canDeleteDirectly\": true or false,\n\
           \"explanation\": \"Plain-language explanation of what created this item and why it is large\",\n\
           \"risks\": \"Concrete risks or pitfalls if deleted directly (or '无明显风险' / 'Minimal risk' if truly safe)\",\n\
           \"recommendedSteps\": [\"Step 1\", \"Step 2\"],\n\
           \"confidence\": \"high | medium | low\"\n\
         }}\n\
         Safety tier rules:\n\
         - safe: pure temp/installer leftovers with zero data loss risk\n\
         - rebuildable: caches/indexes/shaders/AI weights that apps regenerate\n\
         - guided: contains user profiles, cookies, chat history, drafts, games, or VHDX — must clean inside app or relocate, NOT blind-delete\n\
         - protected: core Windows OS or personal work files — never delete"
    );

    let body = serde_json::json!({
        "model": cfg.model.trim(),
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": ctx.prompt_text }
        ],
        "temperature": 0.2,
        "max_tokens": 900
    });

    let mut req = client.post(&url).json(&body);
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| DiskWiseError::Other(format!("AI 接口请求失败：{}", e)))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = text.chars().take(280).collect();
        return Err(DiskWiseError::Other(format!(
            "AI 接口返回 HTTP {}：{}",
            status.as_u16(),
            snippet
        )));
    }

    let chat: OpenAiChatResponse = serde_json::from_str(&text)
        .map_err(|e| DiskWiseError::Other(format!("解析 AI 响应失败：{}", e)))?;
    let content = chat
        .choices
        .first()
        .and_then(|c| c.message.content.clone())
        .unwrap_or_default();

    let latency_ms = start.elapsed().as_millis() as u64;
    Ok(parse_ai_response_content(
        &content,
        cfg.model.trim(),
        latency_ms,
        &ctx.name,
    ))
}

pub(crate) fn parse_ai_response_content(
    raw_content: &str,
    model_used: &str,
    latency_ms: u64,
    fallback_name: &str,
) -> AiDiagnosisResult {
    let json_candidate = extract_json_object(raw_content);
    if let Some(json_str) = json_candidate {
        if let Ok(parsed) = serde_json::from_str::<ParsedAiPayload>(&json_str) {
            let tier = normalize_tier(parsed.safety_tier.as_deref().unwrap_or("guided"));
            let can_delete = parsed.can_delete_directly.unwrap_or(false)
                && (tier == "safe" || tier == "rebuildable");
            return AiDiagnosisResult {
                identity: parsed
                    .identity
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| fallback_name.to_string()),
                safety_tier: tier,
                can_delete_directly: can_delete,
                explanation: parsed.explanation.unwrap_or_default(),
                risks: parsed.risks.unwrap_or_default(),
                recommended_steps: parsed.recommended_steps.unwrap_or_default(),
                confidence: parsed.confidence.unwrap_or_else(|| "medium".to_string()),
                model_used: model_used.to_string(),
                latency_ms,
                raw_fallback: None,
            };
        }
    }

    // Graceful fallback if a smaller model returns plain text / markdown instead of strict JSON
    AiDiagnosisResult {
        identity: fallback_name.to_string(),
        safety_tier: "guided".to_string(),
        can_delete_directly: false,
        explanation: raw_content.trim().to_string(),
        risks: String::new(),
        recommended_steps: Vec::new(),
        confidence: "low".to_string(),
        model_used: model_used.to_string(),
        latency_ms,
        raw_fallback: Some(raw_content.trim().to_string()),
    }
}

fn normalize_tier(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "safe" => "safe".to_string(),
        "rebuildable" => "rebuildable".to_string(),
        "protected" => "protected".to_string(),
        _ => "guided".to_string(),
    }
}

fn extract_json_object(text: &str) -> Option<String> {
    let trimmed = text.trim();
    // Strip ```json ... ``` fences if present
    let unfenced = if trimmed.starts_with("```") {
        let mut lines = trimmed.lines();
        let _ = lines.next();
        let collected: Vec<&str> = lines.take_while(|l| !l.trim().starts_with("```")).collect();
        collected.join("\n")
    } else {
        trimmed.to_string()
    };

    let start = unfenced.find('{')?;
    let end = unfenced.rfind('}')?;
    if end > start {
        Some(unfenced[start..=end].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ai_fenced_json_payload() {
        let raw = r#"```json
{
  "identity": "AdsPower Fingerprint Browser Profiles",
  "safetyTier": "guided",
  "canDeleteDirectly": false,
  "explanation": "Stores per-profile Chromium user data.",
  "risks": "Deleting directly may wipe unsynced cookies.",
  "recommendedSteps": ["Clean inside AdsPower Settings"],
  "confidence": "high"
}
```"#;
        let res = parse_ai_response_content(raw, "deepseek-chat", 420, "cache");
        assert_eq!(res.identity, "AdsPower Fingerprint Browser Profiles");
        assert_eq!(res.safety_tier, "guided");
        assert!(!res.can_delete_directly);
        assert_eq!(res.recommended_steps.len(), 1);
    }

    #[test]
    fn test_parse_ai_plain_text_fallback_stays_safe() {
        let raw = "This looks like a custom backup folder. Please inspect manually.";
        let res = parse_ai_response_content(raw, "local-model", 100, "mystery");
        assert_eq!(res.safety_tier, "guided");
        assert!(!res.can_delete_directly);
        assert!(res.explanation.contains("custom backup folder"));
    }
}
