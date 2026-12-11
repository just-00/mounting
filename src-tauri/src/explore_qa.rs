use crate::models::{LlmStatus, NormalizedRoute, PoiRecord};
use crate::poi;
use crate::regions::Regions;
use crate::routes;
use crate::state::AppState;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;

const LLM_ATTEMPT_TIMEOUT_SECS: u64 = 18;
const LLM_TOTAL_DEADLINE_SECS: u64 = 40;
const LLM_RATE_LIMIT_RETRY_DELAYS_MS: &[u64] = &[2_000, 4_000, 8_000];
const LLM_PROBE_TIMEOUT_SECS: u64 = 5;
const LLM_PROBE_RATE_LIMIT_RETRY_DELAY_MS: u64 = 400;
const LLM_STATUS_EVENT: &str = "llm-status";
const MAX_CANDIDATES: usize = 6;

type LlmProbeSlot = Arc<tokio::sync::Mutex<Option<LlmStatus>>>;
static LLM_PROBE_FLIGHT: LazyLock<Mutex<HashMap<String, LlmProbeSlot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const MAX_PUSHED: usize = 4;
const MAX_CANDIDATE_NETWORK: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmChatResponse {
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaCandidate {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub search_keyword: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaResolveRequest {
    pub request_id: String,
    pub candidates: Vec<QaCandidate>,
    #[serde(default)]
    pub city_code: String,
    #[serde(default)]
    pub city_name: String,
    #[serde(default)]
    pub district_name: String,
    #[serde(default)]
    pub street_name: String,
    #[serde(default)]
    pub question: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QaProgressPayload {
    request_id: String,
    message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QaItemPayload {
    request_id: String,
    kind: String,
    reason: String,
    poi: Option<PoiRecord>,
    route: Option<NormalizedRoute>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaDonePayload {
    pub request_id: String,
    pub names: Vec<String>,
    #[serde(default)]
    pub empty_hint: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ZhipuChatResponse {
    choices: Option<Vec<ZhipuChoice>>,
    error: Option<ZhipuError>,
    code: Option<serde_json::Value>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ZhipuChoice {
    message: Option<ZhipuMessage>,
}

#[derive(Debug, Deserialize)]
struct ZhipuMessage {
    content: Option<String>,
    reasoning_content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ZhipuError {
    code: Option<serde_json::Value>,
    message: Option<String>,
}

pub async fn llm_chat(
    state: &AppState,
    request_id: String,
    messages: Vec<ChatMessage>,
) -> Result<LlmChatResponse, String> {
    let cancel = state.begin_qa_request(request_id.clone());
    let (api_key, base_url, model) = state
        .with_config(|c| {
            (
                c.llm_api_key.clone(),
                c.llm_base_url.clone(),
                c.llm_model.clone(),
            )
        })
        .map_err(|e| e.to_string())?;
    let api_key = sanitize_api_key(&api_key);
    if api_key.is_empty() {
        return Err("请先在设置中填写问答 API Key".into());
    }
    let model = model.trim().to_string();
    if model.is_empty() {
        return Err("请先在设置中填写问答模型".into());
    }
    let url = match resolve_chat_completions_url(&base_url, &model) {
        Ok(url) => url,
        Err(err) => return Err(err),
    };
    eprintln!(
        "[qa] llm post url={url} model={model} key_chars={} has_dot={}",
        api_key.chars().count(),
        api_key.contains('.')
    );

    let work = run_llm_chat(api_key, url, model, messages, cancel.clone());
    tokio::select! {
        _ = cancel.cancelled() => Err("问答已取消".into()),
        result = tokio::time::timeout(
            std::time::Duration::from_secs(LLM_TOTAL_DEADLINE_SECS),
            work,
        ) => match result {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(err)) => {
                mark_llm_session_dead(&state.app, &err);
                Err(err)
            }
            Err(_) => Err("模型响应超时，请稍后再问".into()),
        }
    }
}

async fn run_llm_chat(
    api_key: String,
    url: String,
    model: String,
    messages: Vec<ChatMessage>,
    cancel: CancellationToken,
) -> Result<LlmChatResponse, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(LLM_ATTEMPT_TIMEOUT_SECS))
        .build()
        .map_err(|e| e.to_string())?;
    let mut body = serde_json::json!({
        "model": model,
        "messages": messages,
    });
    if url.contains("bigmodel.cn") {
        body["thinking"] = serde_json::json!({ "type": "disabled" });
    }

    let mut last_err = "模型调用失败".to_string();
    for attempt in 0..=LLM_RATE_LIMIT_RETRY_DELAYS_MS.len() {
        if cancel.is_cancelled() {
            return Err("问答已取消".into());
        }
        match post_chat(&client, &url, &api_key, &body, false).await {
            Ok(content) => return Ok(LlmChatResponse { content }),
            Err(err) => {
                last_err = err.clone();
                if let Some(delay_ms) = LLM_RATE_LIMIT_RETRY_DELAYS_MS.get(attempt) {
                    if is_rate_limit_error(&err) {
                        tokio::select! {
                            _ = cancel.cancelled() => return Err("问答已取消".into()),
                            _ = tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)) => {}
                        }
                        continue;
                    }
                }
                return Err(user_facing_llm_error(&err));
            }
        }
    }
    Err(user_facing_llm_error(&last_err))
}

const ZHIPU_CHAT_URL: &str = "https://open.bigmodel.cn/api/paas/v4/chat/completions";
const DEEPSEEK_CHAT_URL: &str = "https://api.deepseek.com/v1/chat/completions";
const OPENAI_CHAT_URL: &str = "https://api.openai.com/v1/chat/completions";
const DASHSCOPE_CHAT_URL: &str =
    "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions";
const MOONSHOT_CHAT_URL: &str = "https://api.moonshot.cn/v1/chat/completions";

fn sanitize_api_key(raw: &str) -> String {
    let mut key = raw.trim().trim_matches(['"', '\'']).trim().to_string();
    if key.len() >= 7 && key[..7].eq_ignore_ascii_case("bearer ") {
        key = key[7..].trim().to_string();
    }
    key.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{200b}' && *c != '\u{feff}')
        .collect()
}

fn resolve_chat_completions_url(base_url: &str, model: &str) -> Result<String, String> {
    let filled = base_url.trim();
    if !filled.is_empty() {
        return Ok(normalize_chat_completions_url(filled));
    }
    infer_chat_url_from_model(model).ok_or_else(|| {
        format!(
            "模型「{model}」无法自动判断服务商，请填写问答接口地址。地址留空时不会再默认调用智谱。"
        )
    })
}

fn infer_chat_url_from_model(model: &str) -> Option<String> {
    let name = model.trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    if name.contains("glm") || name.starts_with("chatglm") {
        return Some(ZHIPU_CHAT_URL.into());
    }
    if name.contains("deepseek") {
        return Some(DEEPSEEK_CHAT_URL.into());
    }
    if name.starts_with("gpt-")
        || name.starts_with("o1")
        || name.starts_with("o3")
        || name.starts_with("o4")
        || name.starts_with("chatgpt")
    {
        return Some(OPENAI_CHAT_URL.into());
    }
    if name.starts_with("qwen") || name.starts_with("qwq") {
        return Some(DASHSCOPE_CHAT_URL.into());
    }
    if name.starts_with("moonshot") || name.starts_with("kimi") {
        return Some(MOONSHOT_CHAT_URL.into());
    }
    None
}

fn normalize_chat_completions_url(raw: &str) -> String {
    let url = raw.trim().trim_end_matches('/');
    if url.ends_with("/chat/completions") {
        url.to_string()
    } else {
        format!("{url}/chat/completions")
    }
}

async fn post_chat(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: &serde_json::Value,
    allow_empty: bool,
) -> Result<String, String> {
    let response = client
        .post(url)
        .bearer_auth(api_key)
        .json(body)
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                "timeout".into()
            } else {
                format!("network:{err}")
            }
        })?;
    let status = response.status();
    let text = response.text().await.map_err(|e| format!("network:{e}"))?;
    if !status.is_success() {
        eprintln!(
            "[qa] llm http={} body={}",
            status.as_u16(),
            truncate_err(&text)
        );
    }
    if status.as_u16() == 429 {
        return Err("1302".into());
    }
    let parsed: ZhipuChatResponse =
        serde_json::from_str(&text).map_err(|_| format!("bad_json:{text}"))?;
    if let Some(error) = parsed.error {
        let code = json_code(&error.code);
        let message = error.message.unwrap_or_default();
        return Err(format!("{code}:{message}"));
    }
    if let Some(code) = parsed.code {
        let code = json_code(&Some(code));
        if !code.is_empty() && code != "200" && code != "0" {
            return Err(format!("{code}:{}", parsed.message.unwrap_or_default()));
        }
    }
    if !status.is_success() {
        return Err(format!("http:{}", status.as_u16()));
    }
    let message = parsed
        .choices
        .and_then(|choices| choices.into_iter().next())
        .and_then(|choice| choice.message);
    let content = message
        .as_ref()
        .and_then(|item| item.content.clone())
        .filter(|text| !text.trim().is_empty())
        .or_else(|| {
            message
                .as_ref()
                .and_then(|item| item.reasoning_content.clone())
        })
        .unwrap_or_default();
    if content.trim().is_empty() {
        if allow_empty {
            return Ok(String::new());
        }
        return Err("empty".into());
    }
    Ok(content)
}

pub fn llm_status_for_credentials(api_key: &str, model: &str) -> Option<LlmStatus> {
    if sanitize_api_key(api_key).is_empty() {
        return Some(LlmStatus {
            reachable: false,
            reason: Some("请先在设置中填写问答 API Key".into()),
        });
    }
    if model.trim().is_empty() {
        return Some(LlmStatus {
            reachable: false,
            reason: Some("请先在设置中填写问答模型".into()),
        });
    }
    None
}

pub fn llm_status_from_probe_result(result: Result<(), String>) -> LlmStatus {
    match result {
        Ok(()) => LlmStatus {
            reachable: true,
            reason: None,
        },
        Err(err) => LlmStatus {
            reachable: false,
            reason: Some(user_facing_llm_error(&err)),
        },
    }
}

fn is_llm_session_dead(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    err.contains("401")
        || err.contains("1002")
        || lower.contains("invalid api")
        || lower.contains("api key")
        || err.contains("鉴权")
        || err.contains("密钥")
        || err.contains("拒绝了")
        || err.contains("1113")
        || err.contains("余额")
        || err.contains("资源包")
}

async fn probe_llm(api_key: &str, model: &str, base_url: &str) -> LlmStatus {
    if let Some(status) = llm_status_for_credentials(api_key, model) {
        return status;
    }
    let url = match resolve_chat_completions_url(base_url, model) {
        Ok(url) => url,
        Err(err) => {
            return LlmStatus {
                reachable: false,
                reason: Some(err),
            };
        }
    };
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(LLM_PROBE_TIMEOUT_SECS))
        .build()
    {
        Ok(client) => client,
        Err(err) => return llm_status_from_probe_result(Err(format!("network:{err}"))),
    };
    let mut body = serde_json::json!({
        "model": model.trim(),
        "messages": [{ "role": "user", "content": "ping" }],
        "max_tokens": 1,
    });
    if url.contains("bigmodel.cn") {
        body["thinking"] = serde_json::json!({ "type": "disabled" });
    }
    let mut last_err = "模型调用失败".to_string();
    for attempt in 0..=1 {
        match post_chat(&client, &url, api_key, &body, true).await {
            Ok(_) => return llm_status_from_probe_result(Ok(())),
            Err(err) => {
                last_err = err;
                if attempt == 0 && is_rate_limit_error(&last_err) {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        LLM_PROBE_RATE_LIMIT_RETRY_DELAY_MS,
                    ))
                    .await;
                    continue;
                }
                return llm_status_from_probe_result(Err(last_err));
            }
        }
    }
    llm_status_from_probe_result(Err(last_err))
}

fn llm_probe_fingerprint(api_key: &str, model: &str, base_url: &str) -> String {
    format!("{}|{}|{}", api_key.trim(), model.trim(), base_url.trim())
}

async fn probe_llm_singleflight(api_key: String, model: String, base_url: String) -> LlmStatus {
    let fingerprint = llm_probe_fingerprint(&api_key, &model, &base_url);
    let slot = {
        let mut map = LLM_PROBE_FLIGHT.lock().unwrap();
        map.entry(fingerprint.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(None)))
            .clone()
    };
    let mut guard = slot.lock().await;
    if let Some(existing) = guard.as_ref() {
        return existing.clone();
    }
    let status = probe_llm(&api_key, &model, &base_url).await;
    *guard = Some(status.clone());
    drop(guard);
    LLM_PROBE_FLIGHT.lock().unwrap().remove(&fingerprint);
    status
}

pub async fn ensure_llm_status(app: &AppHandle) -> Result<LlmStatus, String> {
    loop {
        let state = app.state::<AppState>();
        let (api_key, model, base_url) = state
            .with_config(|c| {
                (
                    c.llm_api_key.clone(),
                    c.llm_model.clone(),
                    c.llm_base_url.clone(),
                )
            })
            .map_err(|e| e.to_string())?;
        let fingerprint = state.llm_fingerprint();
        if let Some(status) = llm_status_for_credentials(&api_key, &model) {
            state.store_llm_status(&fingerprint, status.clone());
            let _ = app.emit(LLM_STATUS_EVENT, &status);
            return Ok(status);
        }
        if let Some(cached) = state.cached_llm_status(&fingerprint) {
            return Ok(cached);
        }
        let generation = state.llm_generation();
        let status = probe_llm_singleflight(api_key, model, base_url).await;
        if !state.commit_llm_status(generation, &fingerprint, status.clone()) {
            continue;
        }
        let _ = app.emit(LLM_STATUS_EVENT, &status);
        return Ok(status);
    }
}

pub fn mark_llm_session_dead(app: &AppHandle, message: &str) {
    if !is_llm_session_dead(message) {
        return;
    }
    let state = app.state::<AppState>();
    let fingerprint = state.llm_fingerprint();
    if fingerprint.starts_with('|') {
        return;
    }
    if let Some(existing) = state.cached_llm_status(&fingerprint) {
        if !existing.reachable {
            return;
        }
    }
    let status = llm_status_from_probe_result(Err(message.to_string()));
    state.store_llm_status(&fingerprint, status.clone());
    let _ = app.emit(LLM_STATUS_EVENT, &status);
}

fn json_code(value: &Option<serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Number(num)) => num.to_string(),
        _ => String::new(),
    }
}

fn is_rate_limit_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    err == "1302"
        || err.starts_with("1301:")
        || err.starts_with("1302:")
        || err.starts_with("1305:")
        || err.contains("http:429")
        || lower.contains("rate limit")
        || err.contains("并发")
        || err.contains("频率超限")
        || err.contains("请求过于频繁")
        || err.contains("系统繁忙")
}

fn truncate_err(err: &str) -> String {
    let trimmed = err.trim().replace('\n', " ");
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn user_facing_llm_error(err: &str) -> String {
    eprintln!("[qa] llm error {}", truncate_err(err));
    let lower = err.to_ascii_lowercase();
    if err == "timeout" {
        return "模型响应超时，请稍后再问".into();
    }
    if is_rate_limit_error(err) {
        return "模型接口限流，请稍后再问".into();
    }
    if err.starts_with("network:") {
        return "无法连接模型接口，请检查网络和接口地址后重试".into();
    }
    if err == "empty" {
        return "模型返回了空内容，请稍后再问".into();
    }
    if err.contains("401")
        || err.contains("1002")
        || lower.contains("invalid api")
        || lower.contains("api key")
        || err.contains("鉴权")
        || err.contains("密钥")
    {
        return "当前接口拒绝了 API Key。接口地址留空会发往智谱；请确认 Key 和地址是同一家，并重新完整复制（智谱 Key 中间有英文句点，不要带 Bearer）。".into();
    }
    if err.contains("1113") || err.contains("余额") || err.contains("资源包") {
        return "模型账号余额不足，或当前模型需要付费".into();
    }
    if err.contains("1211") || err.contains("模型不存在") || lower.contains("model_not_found")
    {
        return "问答模型不存在，请在设置里核对模型名".into();
    }
    if err.contains("1110") || err.contains("账户异常") {
        return "模型账号异常，请到对应开放平台检查".into();
    }
    if err.contains("1210") {
        return "模型参数不被接受，请稍后再问".into();
    }
    format!("模型暂时无法回答（{}）", truncate_err(err))
}

pub async fn resolve_candidates(
    app: AppHandle,
    request: QaResolveRequest,
) -> Result<QaDonePayload, String> {
    let state = app.state::<AppState>();
    let Some(cancel) = state.qa_token_if_current(&request.request_id) else {
        return Ok(QaDonePayload {
            request_id: request.request_id,
            names: Vec::new(),
            empty_hint: None,
        });
    };
    if cancel.is_cancelled() {
        return Ok(QaDonePayload {
            request_id: request.request_id,
            names: Vec::new(),
            empty_hint: None,
        });
    }

    let work = run_resolve(app.clone(), request.clone(), cancel.clone());
    tokio::select! {
        _ = cancel.cancelled() => Ok(QaDonePayload {
            request_id: request.request_id,
            names: Vec::new(),
            empty_hint: None,
        }),
        result = work => result,
    }
}

async fn run_resolve(
    app: AppHandle,
    request: QaResolveRequest,
    cancel: CancellationToken,
) -> Result<QaDonePayload, String> {
    let mut names = Vec::new();
    let mut seen_pois = HashSet::new();
    let mut seen_routes = HashSet::new();
    let mut network_used = 0usize;
    let candidates: Vec<QaCandidate> = request
        .candidates
        .iter()
        .take(MAX_CANDIDATES)
        .cloned()
        .collect();
    let total = candidates.len();

    for (index, candidate) in candidates.iter().enumerate() {
        if cancel.is_cancelled() {
            break;
        }
        if names.len() >= MAX_PUSHED {
            break;
        }
        emit_progress(
            &app,
            &request.request_id,
            &format!("正在核对第 {}/{} 条：{}…", index + 1, total, candidate.name),
        );
        match candidate.kind.as_str() {
            "route" => {
                if let Some(route) = resolve_route(
                    &app,
                    candidate,
                    &request,
                    &mut network_used,
                    &mut seen_routes,
                    false,
                )
                .await?
                {
                    let title = route.title.clone();
                    emit_item(
                        &app,
                        &request.request_id,
                        "route",
                        &candidate.reason,
                        None,
                        Some(route),
                    );
                    names.push(title);
                }
            }
            _ => {
                if let Some(poi) =
                    resolve_spot(&app, candidate, &request, &mut network_used, &mut seen_pois)
                        .await?
                {
                    let name = poi.name.clone();
                    emit_item(
                        &app,
                        &request.request_id,
                        "spot",
                        &candidate.reason,
                        Some(poi),
                        None,
                    );
                    names.push(name);
                }
            }
        }
    }

    let mut empty_hint = None;
    if names.is_empty() && !cancel.is_cancelled() {
        emit_progress(&app, &request.request_id, "正在用当前区域兜底检索…");
        if let Some(poi) = fallback_local_poi(&app, &request, &mut seen_pois)? {
            let name = poi.name.clone();
            emit_item(&app, &request.request_id, "spot", "", Some(poi), None);
            names.push(name);
        } else if let Some(route) = fallback_city_route(&app, &request, &mut seen_routes).await? {
            let title = route.title.clone();
            emit_item(&app, &request.request_id, "route", "", None, Some(route));
            names.push(title);
        }
        if names.is_empty() {
            empty_hint =
                Some("这边暂时对不上已有景点或路线，换个地名或切到「路线」页搜索。".into());
        }
    }

    let payload = QaDonePayload {
        request_id: request.request_id.clone(),
        names: names.clone(),
        empty_hint,
    };
    let _ = app.emit("explore-qa-done", &payload);
    Ok(payload)
}

async fn resolve_spot(
    app: &AppHandle,
    candidate: &QaCandidate,
    request: &QaResolveRequest,
    network_used: &mut usize,
    seen: &mut HashSet<String>,
) -> Result<Option<PoiRecord>, String> {
    let state = app.state::<AppState>();
    let (city_code, city_name, province_name) =
        resolve_city_ref(&state.regions, candidate, request);
    let query = if candidate.name.trim().is_empty() {
        candidate.search_keyword.trim()
    } else {
        candidate.name.trim()
    };
    if query.is_empty() {
        return Ok(None);
    }

    if let Some(poi) = state
        .with_db(|db| {
            let list = db.get_pois_by_city(&city_code)?;
            Ok(pick_best_poi(&list, query))
        })
        .map_err(|e| e.to_string())?
    {
        if seen.insert(poi.poi_id.clone()) {
            return Ok(Some(poi));
        }
        return Ok(None);
    }

    if state.is_cache_only() {
        return Ok(None);
    }
    if *network_used >= MAX_CANDIDATE_NETWORK {
        return Ok(None);
    }
    *network_used += 1;
    let amap_key = state.effective_amap_key();
    let fetched =
        poi::search_keyword_pois(&amap_key, &city_code, &city_name, &province_name, query)
            .await
            .unwrap_or_else(|err| {
                poi::mark_amap_session_dead(app, &err.to_string());
                Vec::new()
            });
    let Some(best) = pick_best_poi(&fetched, query) else {
        return Ok(None);
    };
    let fetched_at = chrono::Utc::now().to_rfc3339();
    let stored = state
        .with_db(|db| {
            db.upsert_poi(&best, &fetched_at)?;
            db.get_poi_by_id(&best.poi_id)
        })
        .map_err(|e| e.to_string())?;
    let poi = stored.unwrap_or(best);
    if seen.insert(poi.poi_id.clone()) {
        Ok(Some(poi))
    } else {
        Ok(None)
    }
}

async fn resolve_route(
    app: &AppHandle,
    candidate: &QaCandidate,
    request: &QaResolveRequest,
    network_used: &mut usize,
    seen: &mut HashSet<String>,
    ignore_network_cap: bool,
) -> Result<Option<NormalizedRoute>, String> {
    let keyword = if !candidate.search_keyword.trim().is_empty() {
        candidate.search_keyword.trim().to_string()
    } else {
        candidate.name.trim().to_string()
    };
    if keyword.is_empty() {
        return Ok(None);
    }
    let (city_code, city_name, _) =
        resolve_city_ref(&app.state::<AppState>().regions, candidate, request);
    let _ = city_code;
    search_one_route(
        app,
        &keyword,
        &city_name,
        network_used,
        seen,
        ignore_network_cap,
    )
    .await
}

async fn search_one_route(
    app: &AppHandle,
    keyword: &str,
    city_name: &str,
    network_used: &mut usize,
    seen: &mut HashSet<String>,
    ignore_network_cap: bool,
) -> Result<Option<NormalizedRoute>, String> {
    let state = app.state::<AppState>();
    let cache = {
        let guard = state.route_cache.lock().unwrap();
        guard
            .as_ref()
            .ok_or_else(|| "cache not initialized".to_string())?
            .clone()
    };
    let cached = cache
        .read_search("2bulu", keyword, 1, "0")
        .map_err(|e| e.to_string())?;
    let routes = if let Some((mut list, _)) = cached {
        state
            .with_db(|db| {
                for route in &mut list {
                    routes::enrich_route(db, route);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        list
    } else {
        if !ignore_network_cap && *network_used >= MAX_CANDIDATE_NETWORK {
            return Ok(None);
        }
        if !ignore_network_cap {
            *network_used += 1;
        }
        let providers = state
            .with_config(|c| {
                c.route_providers
                    .iter()
                    .map(|(k, v)| (k.clone(), v.enabled))
                    .collect()
            })
            .map_err(|e| e.to_string())?;
        let storage_root = state.storage_root().map_err(|e| e.to_string())?;
        let mut response = routes::search_all(
            &cache,
            keyword,
            &providers,
            false,
            &storage_root,
            1,
            "0",
            false,
        )
        .await
        .map_err(|e| e.to_string())?;
        state
            .with_db(|db| {
                routes::enrich_search_response(db, &mut response);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        response.routes
    };

    let Some(route) = pick_best_route(&routes, keyword, city_name) else {
        return Ok(None);
    };
    let key = format!("{}:{}", route.provider, route.external_id);
    if seen.insert(key) {
        Ok(Some(route))
    } else {
        Ok(None)
    }
}

fn fallback_local_poi(
    app: &AppHandle,
    request: &QaResolveRequest,
    seen: &mut HashSet<String>,
) -> Result<Option<PoiRecord>, String> {
    if request.city_code.is_empty() {
        return Ok(None);
    }
    let state = app.state::<AppState>();
    let list = state
        .with_db(|db| db.get_pois_by_city(&request.city_code))
        .map_err(|e| e.to_string())?;
    let tokens = question_tokens(&request.question);
    let ranked = {
        let mut scored: Vec<(i32, &PoiRecord)> = list
            .iter()
            .filter(|poi| !seen.contains(&poi.poi_id))
            .filter_map(|poi| {
                let mut score = 0;
                for token in &tokens {
                    score = score.max(poi_match_score(poi, token));
                }
                if !request.district_name.is_empty()
                    && (poi.district_name == request.district_name
                        || poi.address.contains(&request.district_name))
                {
                    score += 5;
                }
                (score > 0).then_some((score, poi))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().next().map(|(_, poi)| poi.clone())
    };
    if let Some(poi) = ranked {
        seen.insert(poi.poi_id.clone());
        return Ok(Some(poi));
    }
    Ok(None)
}

async fn fallback_city_route(
    app: &AppHandle,
    request: &QaResolveRequest,
    seen: &mut HashSet<String>,
) -> Result<Option<NormalizedRoute>, String> {
    let keyword = if !request.district_name.trim().is_empty() {
        request.district_name.trim()
    } else {
        request.city_name.trim()
    };
    if keyword.is_empty() {
        return Ok(None);
    }
    let mut unused = 0usize;
    search_one_route(app, keyword, &request.city_name, &mut unused, seen, true).await
}

fn resolve_city_ref(
    regions: &Regions,
    candidate: &QaCandidate,
    request: &QaResolveRequest,
) -> (String, String, String) {
    if let Some((province, code, name)) = regions.find_city_by_name_hint(&candidate.city) {
        return (code, name, province);
    }
    let province = regions
        .find_city(&request.city_code)
        .map(|(province, _)| province)
        .unwrap_or_default();
    let city_name = if request.city_name.is_empty() {
        regions
            .find_city(&request.city_code)
            .map(|(_, name)| name)
            .unwrap_or_default()
    } else {
        request.city_name.clone()
    };
    (request.city_code.clone(), city_name, province)
}

fn emit_progress(app: &AppHandle, request_id: &str, message: &str) {
    let _ = app.emit(
        "explore-qa-progress",
        QaProgressPayload {
            request_id: request_id.into(),
            message: message.into(),
        },
    );
}

fn emit_item(
    app: &AppHandle,
    request_id: &str,
    kind: &str,
    reason: &str,
    poi: Option<PoiRecord>,
    route: Option<NormalizedRoute>,
) {
    let _ = app.emit(
        "explore-qa-item",
        QaItemPayload {
            request_id: request_id.into(),
            kind: kind.into(),
            reason: reason.into(),
            poi,
            route,
        },
    );
}

pub fn strip_poi_suffix(name: &str) -> String {
    let trimmed = name.trim();
    for suffix in [
        "自然保护区",
        "保护区",
        "国家森林公园",
        "森林公园",
        "风景名胜区",
        "风景区",
        "景区",
        "公园",
    ] {
        if let Some(stripped) = trimmed.strip_suffix(suffix) {
            let next = stripped.trim();
            if next.chars().count() >= 2 {
                return next.to_string();
            }
        }
    }
    trimmed.to_string()
}

fn poi_match_score(poi: &PoiRecord, query: &str) -> i32 {
    let query = query.trim();
    if query.chars().count() < 2 {
        return 0;
    }
    let q = strip_poi_suffix(query);
    let n = strip_poi_suffix(&poi.name);
    if poi.name == query {
        100
    } else if n == q {
        90
    } else if poi.name.contains(query) || query.contains(&poi.name) {
        70
    } else if !q.is_empty() && (n.contains(&q) || q.contains(&n)) {
        60
    } else {
        0
    }
}

fn pick_best_poi(list: &[PoiRecord], query: &str) -> Option<PoiRecord> {
    list.iter()
        .filter_map(|poi| {
            let score = poi_match_score(poi, query);
            (score > 0).then_some((score, poi))
        })
        .max_by_key(|(score, poi)| {
            (
                *score,
                scenic_rank(&poi.scenic_level),
                rating_value(&poi.rating),
            )
        })
        .map(|(_, poi)| poi.clone())
}

fn pick_best_route(
    list: &[NormalizedRoute],
    keyword: &str,
    city_name: &str,
) -> Option<NormalizedRoute> {
    if list.is_empty() {
        return None;
    }
    let q = strip_poi_suffix(keyword);
    let city_short = city_name.trim_end_matches('市');
    let scored: Vec<(i32, &NormalizedRoute)> = list
        .iter()
        .map(|route| {
            let hay = format!(
                "{} {}",
                route.location.clone().unwrap_or_default(),
                route.title
            );
            let mut score = 0;
            if hay.contains(keyword) || (!q.is_empty() && hay.contains(&q)) {
                score += 50;
            }
            if !city_name.is_empty() && (hay.contains(city_name) || hay.contains(city_short)) {
                score += 20;
            }
            score += (route.popularity.unwrap_or(0).clamp(0, 2000) / 100) as i32;
            (score, route)
        })
        .collect();
    scored
        .iter()
        .filter(|(score, route)| *score >= 50 || route_in_city(route, city_name))
        .max_by_key(|(score, route)| (*score, route.popularity.unwrap_or(0)))
        .map(|(_, route)| (*route).clone())
}

fn route_in_city(route: &NormalizedRoute, city_name: &str) -> bool {
    if city_name.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {}",
        route.location.clone().unwrap_or_default(),
        route.title
    );
    let short = city_name.trim_end_matches('市');
    hay.contains(city_name) || hay.contains(short)
}

fn scenic_rank(level: &str) -> i32 {
    if level.contains("5A") {
        5
    } else if level.contains("4A") {
        4
    } else if level.contains("3A") {
        3
    } else if level.contains("2A") {
        2
    } else {
        0
    }
}

fn rating_value(rating: &str) -> i32 {
    (rating.trim().parse::<f32>().unwrap_or(0.0) * 10.0) as i32
}

fn question_tokens(question: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = question.chars().filter(|c| !c.is_whitespace()).collect();
    for window in chars.windows(2) {
        let token: String = window.iter().collect();
        if token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&c))
        {
            tokens.push(token);
        }
    }
    for part in question.split(|c: char| c.is_whitespace() || "，。？、；,.?!".contains(c)) {
        let part = part.trim();
        if part.chars().count() >= 2 {
            tokens.push(part.to_string());
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_poi(name: &str, id: &str) -> PoiRecord {
        PoiRecord {
            poi_id: id.into(),
            name: name.into(),
            city_code: "330100".into(),
            city_name: "杭州市".into(),
            province_name: "浙江省".into(),
            latitude: 30.0,
            longitude: 120.0,
            address: String::new(),
            types: String::new(),
            cover_url: String::new(),
            parent_id: String::new(),
            scenic_level: "5A景区".into(),
            rating: "4.8".into(),
            open_time: String::new(),
            tel: String::new(),
            website: String::new(),
            district_code: String::new(),
            district_name: String::new(),
            favorited: false,
            visited: false,
            spot_id: None,
        }
    }

    #[test]
    fn strips_scenic_suffix() {
        assert_eq!(strip_poi_suffix("杭州西湖风景名胜区"), "杭州西湖");
        assert_eq!(strip_poi_suffix("西湖"), "西湖");
    }

    #[test]
    fn matches_short_query_to_full_poi_name() {
        let pois = vec![sample_poi("杭州西湖风景名胜区", "1")];
        let picked = pick_best_poi(&pois, "西湖").unwrap();
        assert_eq!(picked.poi_id, "1");
    }

    #[test]
    fn duplicate_names_share_score_winner() {
        let pois = vec![
            sample_poi("西湖", "a"),
            sample_poi("杭州西湖风景名胜区", "b"),
        ];
        let first = pick_best_poi(&pois, "西湖").unwrap();
        let second = pick_best_poi(&pois, "西湖风景名胜区").unwrap();
        assert_eq!(first.poi_id, second.poi_id);
    }

    #[test]
    fn sanitize_api_key_strips_bearer_quotes_and_space() {
        assert_eq!(sanitize_api_key("  abc.def  "), "abc.def");
        assert_eq!(sanitize_api_key("Bearer abc.def"), "abc.def");
        assert_eq!(sanitize_api_key("\"abc.def\""), "abc.def");
        assert_eq!(sanitize_api_key("abc.\ndef"), "abc.def");
    }

    #[test]
    fn llm_probe_classifies_without_network() {
        let missing_key = llm_status_for_credentials("", "deepseek-chat").unwrap();
        assert!(!missing_key.reachable);
        assert!(missing_key.reason.unwrap().contains("API Key"));

        let missing_model = llm_status_for_credentials("sk-test", "").unwrap();
        assert!(!missing_model.reachable);
        assert!(missing_model.reason.unwrap().contains("模型"));

        let ok = llm_status_from_probe_result(Ok(()));
        assert!(ok.reachable);
        assert!(ok.reason.is_none());

        let unauthorized = llm_status_from_probe_result(Err("401:invalid api key".into()));
        assert!(!unauthorized.reachable);
        assert!(unauthorized.reason.unwrap().contains("API Key"));

        let balance = llm_status_from_probe_result(Err("1113:余额不足".into()));
        assert!(!balance.reachable);
        assert!(balance.reason.unwrap().contains("余额"));

        let timeout = llm_status_from_probe_result(Err("timeout".into()));
        assert!(!timeout.reachable);
        assert!(timeout.reason.unwrap().contains("超时"));

        assert!(is_llm_session_dead("当前接口拒绝了 API Key。请确认 Key"));
        assert!(is_llm_session_dead("模型账号余额不足，或当前模型需要付费"));
        assert!(!is_llm_session_dead("模型接口限流，请稍后再问"));
        assert!(!is_llm_session_dead("模型响应超时，请稍后再问"));
    }

    #[test]
    fn llm_errors_keep_actionable_reason() {
        assert!(user_facing_llm_error("401:invalid api key").contains("API Key"));
        assert!(user_facing_llm_error("empty").contains("空内容"));
        assert!(user_facing_llm_error("1211:模型不存在").contains("模型不存在"));
        assert!(user_facing_llm_error("bad_json:oops").contains("bad_json"));
        assert!(user_facing_llm_error("1302").contains("限流"));
        assert!(!user_facing_llm_error("1302").contains("智谱"));
        assert!(is_rate_limit_error("1302"));
        assert!(is_rate_limit_error("1305:并发超限"));
        assert!(!is_rate_limit_error("bad_json:id429xxx"));
    }

    #[test]
    fn chat_url_appends_completions_when_needed() {
        assert_eq!(
            normalize_chat_completions_url("https://open.bigmodel.cn/api/paas/v4/chat/completions"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/chat/completions"
        );
    }

    #[test]
    fn empty_url_follows_model_not_zhipu_by_default() {
        assert_eq!(
            resolve_chat_completions_url("", "deepseek-chat").unwrap(),
            DEEPSEEK_CHAT_URL
        );
        assert_eq!(
            resolve_chat_completions_url("", "glm-4.7-flash").unwrap(),
            ZHIPU_CHAT_URL
        );
        assert_eq!(
            resolve_chat_completions_url("", "gpt-4o-mini").unwrap(),
            OPENAI_CHAT_URL
        );
        assert!(resolve_chat_completions_url("", "my-local-model")
            .unwrap_err()
            .contains("无法自动判断"));
        assert_eq!(
            resolve_chat_completions_url("https://api.siliconflow.cn/v1", "deepseek-chat").unwrap(),
            "https://api.siliconflow.cn/v1/chat/completions"
        );
    }
}
