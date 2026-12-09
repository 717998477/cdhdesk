//! 网页控制台的"管理"：看已注册的账号、删掉占着控制码的旧设备、删账号、改控制台的访问密码。
//!
//! 这些接口挂在**受访问密码保护**的那套路由下（`/admin/api/...`），所以只有已经登进控制台的人能用。
//! 浏览器用 Cookie（见 `crate::auth`），不需要另做登录。

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::http::App;

/// `/admin/api` 下的路由（由 `http::router` 放进受密码保护的那一层）
pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/api/accounts", get(accounts))
        .route("/admin/api/device/delete", post(delete_device))
        .route("/admin/api/user/delete", post(delete_user))
        .route(
            "/admin/api/password",
            get(password_state).post(set_password),
        )
}

fn reply<T: Serialize>(code: StatusCode, body: T) -> Response {
    match serde_json::to_vec(&body) {
        Ok(bytes) => (code, [(header::CONTENT_TYPE, "application/json")], bytes).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "{}").into_response(),
    }
}

fn fail(code: StatusCode, msg: impl Into<String>) -> Response {
    #[derive(Serialize)]
    struct ErrorBody {
        error: String,
    }
    reply(code, ErrorBody { error: msg.into() })
}

fn read<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body)
        .map_err(|e| fail(StatusCode::BAD_REQUEST, format!("请求格式不对：{e}")))
}

/// 管理页的样子：账号 + 设备 + 访问密码有没有设
#[derive(Serialize)]
struct AdminView {
    users: Vec<crate::account::AdminUser>,
    /// 控制台现在有没有访问密码（没设的话谁都能进）
    password_set: bool,
}

fn view(app: &App) -> Response {
    let users = app.accounts.admin_users();
    let password_set = app
        .auth
        .lock()
        .map(|a| a.is_some())
        .unwrap_or(false);
    reply(
        StatusCode::OK,
        AdminView {
            users,
            password_set,
        },
    )
}

async fn accounts(State(app): State<Arc<App>>) -> Response {
    view(&app)
}

async fn delete_device(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    let d: Id = match read(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    if app.accounts.admin_delete_device(d.id.trim()) == 0 {
        return fail(StatusCode::NOT_FOUND, "列表里没有这台设备");
    }
    view(&app)
}

async fn delete_user(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    let d: Id = match read(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    app.accounts.admin_delete_user(d.id.trim());
    view(&app)
}

#[derive(Serialize)]
struct PasswordState {
    set: bool,
}

async fn password_state(State(app): State<Arc<App>>) -> Response {
    let set = app
        .auth
        .lock()
        .map(|a| a.is_some())
        .unwrap_or(false);
    reply(StatusCode::OK, PasswordState { set })
}

/// 设置 / 修改控制台的访问密码。`current`：现在的密码（还没设过时不用给）
async fn set_password(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Change {
        #[serde(default)]
        current: String,
        next: String,
    }
    let c: Change = match read(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let next = c.next.trim().to_string();
    if next.chars().count() < 6 {
        return fail(StatusCode::BAD_REQUEST, "密码要 6 位以上");
    }
    let auth = app.auth.lock().ok().and_then(|a| a.clone());
    match auth {
        Some(auth) => {
            // 已经设过密码：要拿出现在的密码（刚登录的 Cookie 也行）
            let ok =
                auth.verify(&c.current) || basic_password(&headers).is_some_and(|p| auth.verify(&p));
            if !ok {
                return fail(StatusCode::UNAUTHORIZED, "现在的密码不对");
            }
            auth.update(next.clone());
        }
        None => {
            // 还没设过：从这里设上，此后整个控制台就要密码了
            if let Ok(mut slot) = app.auth.lock() {
                *slot = Some(Arc::new(crate::auth::Auth::new(next.clone())));
            }
        }
    }
    if let Some(path) = &app.password_file {
        match std::fs::write(path, format!("{next}\n")) {
            Ok(()) => info!(path = %path.display(), "console password saved"),
            Err(e) => {
                return fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("密码已经生效，但没写进 {}：{e}（重启后会回到原来的）", path.display()),
                );
            }
        }
    }
    reply(StatusCode::OK, PasswordState { set: true })
}

/// 请求头里 Basic 的密码（用户名随意）
fn basic_password(headers: &HeaderMap) -> Option<String> {
    use base64::Engine;
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, encoded) = value.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let decoded = String::from_utf8_lossy(&decoded).to_string();
    Some(decoded.split_once(':').map_or("", |(_, p)| p).to_string())
}
