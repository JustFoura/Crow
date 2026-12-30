use std::{
    net::{SocketAddr, TcpListener},
    sync::{Arc, RwLock},
};

use aes_gcm::aead::{OsRng, rand_core::RngCore};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    browser::ActivePage,
    navigation::{SearchEngine, resolve_input},
};

#[derive(Clone)]
struct ApiState {
    active_page: Arc<RwLock<ActivePage>>,
    search_engine: Arc<RwLock<SearchEngine>>,
    token: Arc<str>,
}

#[derive(Deserialize)]
struct NavigateBody {
    url: String,
    search_engine: Option<String>,
}

#[derive(Serialize)]
struct ApiError {
    error: String,
}

pub async fn bind() -> anyhow::Result<(String, tokio::net::TcpListener)> {
    let std_listener = TcpListener::bind("127.0.0.1:0")?;
    std_listener.set_nonblocking(true)?;
    let address: SocketAddr = std_listener.local_addr()?;
    let listener = tokio::net::TcpListener::from_std(std_listener)?;
    Ok((address.to_string(), listener))
}

/// Generates an unguessable token for this launch of the local agent API.
pub fn generate_token() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn router(
    active_page: Arc<RwLock<ActivePage>>,
    search_engine: Arc<RwLock<SearchEngine>>,
    token: String,
) -> Router {
    let state = ApiState {
        active_page,
        search_engine,
        token: Arc::from(token),
    };
    Router::new()
        .route("/api/status", get(status))
        .route("/api/navigate", post(navigate))
        .route("/api/navigation/{action}", post(navigation))
        .route("/api/page", get(page))
        .route("/api/tools", get(tools))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_agent_token,
        ))
        .with_state(state)
}

async fn require_agent_token(
    State(state): State<ApiState>,
    request: Request,
    next: Next,
) -> Response {
    let provided = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if !token_matches(&state.token, provided) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            Json(ApiError {
                error: "Missing or invalid agent token".into(),
            }),
        )
            .into_response();
    }
    next.run(request).await
}

fn token_matches(expected: &str, provided: Option<&str>) -> bool {
    let Some(provided) = provided else {
        return false;
    };
    if provided.len() != expected.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (expected, provided) in expected.bytes().zip(provided.bytes()) {
        difference |= expected ^ provided;
    }
    difference == 0
}

async fn status(State(state): State<ApiState>) -> impl IntoResponse {
    let active_page = state
        .active_page
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let browser = active_page.snapshot.read().await.clone();
    Json(
        json!({"browser":"Crow Browser","engine":"Chromium","browserState":browser,"agentApi":"loopback"}),
    )
}

async fn navigate(
    State(state): State<ApiState>,
    Json(body): Json<NavigateBody>,
) -> impl IntoResponse {
    let input = body.url.trim();
    if input.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "url cannot be empty".into(),
            }),
        )
            .into_response();
    }
    let selected_engine = *state
        .search_engine
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let engine = body
        .search_engine
        .as_deref()
        .and_then(SearchEngine::from_api_name)
        .unwrap_or(selected_engine);
    let Some(target) = resolve_input(input, engine) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "url cannot be empty".into(),
            }),
        )
            .into_response();
    };
    let active_page = state
        .active_page
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match active_page
        .client
        .request("Page.navigate", json!({"url":target}))
        .await
    {
        Ok(result) => (
            StatusCode::ACCEPTED,
            Json(json!({"accepted":true,"url":target,"result":result})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: error.to_string(),
            }),
        )
            .into_response(),
    }
}

async fn navigation(
    State(state): State<ApiState>,
    Path(action): Path<String>,
) -> impl IntoResponse {
    if !matches!(action.as_str(), "reload" | "back" | "forward") {
        return (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "action must be back, forward, or reload".into(),
            }),
        )
            .into_response();
    }
    let active_page = state
        .active_page
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match action.as_str() {
        "reload" => match active_page
            .client
            .request("Page.reload", json!({"ignoreCache":false}))
            .await
        {
            Ok(_) => (
                StatusCode::ACCEPTED,
                Json(json!({"accepted":true,"action":"reload"})),
            )
                .into_response(),
            Err(error) => (
                StatusCode::BAD_GATEWAY,
                Json(ApiError {
                    error: error.to_string(),
                }),
            )
                .into_response(),
        },
        "back" | "forward" => {
            let history = match active_page
                .client
                .request("Page.getNavigationHistory", json!({}))
                .await
            {
                Ok(value) => value,
                Err(error) => {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(ApiError {
                            error: error.to_string(),
                        }),
                    )
                        .into_response();
                }
            };
            let index = history
                .get("currentIndex")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let next = if action == "back" {
                index - 1
            } else {
                index + 1
            };
            let entry_id = history
                .get("entries")
                .and_then(Value::as_array)
                .and_then(|entries| entries.get(next.max(0) as usize))
                .and_then(|entry| entry.get("id"));
            let Some(entry_id) = entry_id else {
                return (
                    StatusCode::CONFLICT,
                    Json(ApiError {
                        error: format!("Cannot go {action}"),
                    }),
                )
                    .into_response();
            };
            match active_page
                .client
                .request("Page.navigateToHistoryEntry", json!({"entryId":entry_id}))
                .await
            {
                Ok(_) => (
                    StatusCode::ACCEPTED,
                    Json(json!({"accepted":true,"action":action})),
                )
                    .into_response(),
                Err(error) => (
                    StatusCode::BAD_GATEWAY,
                    Json(ApiError {
                        error: error.to_string(),
                    }),
                )
                    .into_response(),
            }
        }
        _ => unreachable!("navigation action validated above"),
    }
}

async fn page(State(state): State<ApiState>) -> impl IntoResponse {
    let expression = "JSON.stringify({url: location.href, title: document.title, text: (document.body?.innerText || '').slice(0, 20000)})";
    let active_page = state
        .active_page
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match active_page
        .client
        .request(
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
        )
        .await
    {
        Ok(result) => {
            let value = result
                .pointer("/result/value")
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .unwrap_or_else(|| json!({}));
            {
                let mut snapshot = active_page.snapshot.write().await;
                snapshot.url = value
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or(&snapshot.url)
                    .to_owned();
                snapshot.title = value
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                snapshot.loading = false;
            }
            (StatusCode::OK, Json(value)).into_response()
        }
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: error.to_string(),
            }),
        )
            .into_response(),
    }
}

async fn tools() -> impl IntoResponse {
    Json(json!({
        "protocolPlan": "See docs/AGENT-MCP.md for the MCP integration spec.",
        "auth": "Authorization: Bearer <token printed at startup>",
        "tools": [
            {"name":"browser.navigate","method":"POST","path":"/api/navigate","input":{"url":"string"}},
            {"name":"browser.get_page","method":"GET","path":"/api/page","output":{"url":"string","title":"string","text":"string"}},
            {"name":"browser.back","method":"POST","path":"/api/navigation/back"},
            {"name":"browser.forward","method":"POST","path":"/api/navigation/forward"},
            {"name":"browser.reload","method":"POST","path":"/api/navigation/reload"},
            {"name":"browser.status","method":"GET","path":"/api/status"}
        ]
    }))
}

#[cfg(test)]
mod tests {
    use super::token_matches;

    #[test]
    fn token_must_match_exactly() {
        assert!(token_matches("correct-token", Some("correct-token")));
        assert!(!token_matches("correct-token", Some("wrong-token")));
        assert!(!token_matches("correct-token", Some("correct-token ")));
        assert!(!token_matches("correct-token", None));
    }
}
