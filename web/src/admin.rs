//! 网页控制台的"管理"：看已注册的账号、删掉占着控制码的旧设备、删账号、改控制台的访问密码。
//!
//! 这些接口挂在**受访问密码保护**的那套路由下（`/admin/api/...`），所以只有已经登进控制台的人能用。
//! 浏览器用 Cookie（见 `crate::auth`），不需要另做登录。

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::http::App;

/// `/admin/api` 下的路由（由 `http::router` 放进受密码保护的那一层）
pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/api/accounts", get(accounts))
        .route("/admin/api/device/delete", post(delete_device))
        .route("/admin/api/user/delete", post(delete_user))
        // 控制台的账号和密码（账号名 + 密码都要对才能登录）
        .route("/admin/api/console", get(console_state))
        .route("/admin/api/console/account", post(set_console_account))
        .route(
            "/admin/api/console-certificate/regenerate",
            post(regenerate_console_certificate),
        )
        .route(
            "/admin/api/relay-certificate/regenerate",
            post(regenerate_relay_certificate),
        )
        // 证书指纹：中继服务器的、控制台自己的（显示在"管理"页里，可复制或改固定指纹）
        .route(
            "/admin/api/fingerprint",
            get(fingerprints).post(set_fingerprint),
        )
        // 网页控制台连接的中转服务器地址和固定指纹（保存后新标签页立即使用新设置）
        .route(
            "/admin/api/server",
            get(server_config).post(set_server_config),
        )
        // 中继的接入令牌：看一眼 / 改掉（改了之后旧客户端会连不上，要用新令牌重新构建）
        .route(
            "/admin/api/access-token",
            get(access_token).post(set_access_token),
        )
        // 账号：改名 / 免原口令改口令
        .route("/admin/api/user/rename", post(rename_user))
        .route("/admin/api/user/password", post(set_user_password))
        // 中继上占着的控制码（含没登录账号的那台）：删了立即释放
        .route("/admin/api/codes", get(codes))
        .route("/admin/api/codes/release", post(release_code))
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
    /// 控制台现在有没有登录账号（没设的话谁都能进）
    password_set: bool,
    /// 控制台的账号名
    console_user: String,
}

fn view(app: &App) -> Response {
    let users = app.accounts.admin_users();
    let auth = app.auth.lock().ok().and_then(|a| a.clone());
    let password_set = auth.is_some();
    let console_user = auth.map(|a| a.user()).unwrap_or_default();
    reply(
        StatusCode::OK,
        AdminView {
            users,
            password_set,
            console_user,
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
    let Some(code) = app.accounts.admin_delete_device(d.id.trim()) else {
        return fail(StatusCode::NOT_FOUND, "列表里没有这台设备");
    };
    // 删了就从服务器上一起放掉：不然这个码要等它闲置很久（或者对方换码后 7 天）才能给别人用
    if !code.is_empty() {
        let released = release(&app, &code).await;
        if !released {
            info!(
                code,
                "device deleted, but the relay did not release the code"
            );
        }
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
    // 这个账号的所有设备都删掉，控制码也一起从服务器上放掉
    let codes: Vec<String> = app
        .accounts
        .admin_users()
        .into_iter()
        .find(|u| u.id == d.id.trim())
        .map(|u| u.devices.into_iter().map(|x| x.code).collect())
        .unwrap_or_default();
    app.accounts.admin_delete_user(d.id.trim());
    for code in codes.iter().filter(|c| !c.is_empty()) {
        release(&app, code).await;
    }
    view(&app)
}

async fn rename_user(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Rename {
        id: String,
        name: String,
    }
    let r: Rename = match read(&body) {
        Ok(r) => r,
        Err(x) => return x,
    };
    match app.accounts.admin_rename_user(r.id.trim(), &r.name) {
        Ok(_) => view(&app),
        Err(e) => fail(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn set_user_password(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Reset {
        id: String,
        next: String,
    }
    let r: Reset = match read(&body) {
        Ok(r) => r,
        Err(x) => return x,
    };
    match app.accounts.admin_set_password(r.id.trim(), &r.next) {
        Ok(()) => view(&app),
        Err(e) => fail(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

/// 中继上现在绑定着的控制码（包括没有登录账号的那些设备）：`code` / `last_seen` / `in_accounts`
async fn codes(State(app): State<Arc<App>>) -> Response {
    let Some(url) = &app.admin_url else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "没设中继的管理端口（启动时设 AIRHAND_ADMIN_URL / AIRHAND_ADMIN_TOKEN）",
        );
    };
    let list = match relay_get(url, &app.admin_token, "/codes").await {
        Ok(list) => list,
        Err(e) => return fail(StatusCode::BAD_GATEWAY, format!("中继没有回答：{e}")),
    };
    // 中继现在也会保存被控端上报的配对码；账号列表里的配对码作为旧版中继/客户端的兜底
    let mut known: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for u in app.accounts.admin_users() {
        for d in u.devices {
            let c = d.code.replace(' ', "");
            if c.is_empty() {
                continue;
            }
            let pairing = d.pairing.trim().to_string();
            if !pairing.is_empty() {
                known.insert(c, pairing);
            } else {
                known.entry(c).or_default();
            }
        }
    }
    #[derive(Serialize)]
    struct Row {
        code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pairing: Option<String>,
        last_seen: i64,
        /// 这个码在账号的列表里有没有对应的设备（没有就是"没登录账号、只连了中继"的）
        in_accounts: bool,
    }
    let rows: Vec<Row> = list
        .into_iter()
        .map(|(code, last_seen, relay_pairing)| {
            let key = code.replace(' ', "");
            let pairing = Some(relay_pairing.trim().to_string())
                .filter(|p| !p.is_empty())
                .or_else(|| known.get(&key).filter(|p| !p.is_empty()).cloned());
            Row {
                in_accounts: known.contains_key(&key),
                pairing,
                code,
                last_seen,
            }
        })
        .collect();
    reply(StatusCode::OK, rows)
}

async fn release_code(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Release {
        code: String,
    }
    let r: Release = match read(&body) {
        Ok(r) => r,
        Err(x) => return x,
    };
    if !release(&app, r.code.trim()).await {
        return fail(
            StatusCode::BAD_GATEWAY,
            "中继没有回答（或者没有设 AIRHAND_ADMIN_URL / AIRHAND_ADMIN_TOKEN）",
        );
    }
    reply(StatusCode::OK, serde_json::json!({ "released": true }))
}

/// 让中继立即释放一个控制码。返回有没有成功
async fn release(app: &App, code: &str) -> bool {
    let Some(url) = &app.admin_url else {
        return false;
    };
    let body = serde_json::json!({ "code": code }).to_string();
    matches!(
        relay_post(url, &app.admin_token, "/release", &body).await,
        Ok(true)
    )
}

#[derive(Serialize)]
struct ConsoleState {
    set: bool,
    user: String,
}

async fn console_state(State(app): State<Arc<App>>) -> Response {
    let auth = app.auth.lock().ok().and_then(|a| a.clone());
    match auth {
        Some(a) => reply(
            StatusCode::OK,
            ConsoleState {
                set: true,
                user: a.user(),
            },
        ),
        None => reply(
            StatusCode::OK,
            ConsoleState {
                set: false,
                user: String::new(),
            },
        ),
    }
}

/// 改控制台的账号名 / 密码。`current`：现在的密码（已经用 Cookie 登录着时可以不填）。
/// `user`：新账号名（不填就保持）；`password`：新密码（不填就保持）
async fn set_console_account(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    #[derive(Deserialize)]
    struct Change {
        #[serde(default)]
        current: String,
        #[serde(default)]
        user: String,
        #[serde(default)]
        password: String,
    }
    let c: Change = match read(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let user = c.user.trim().to_string();
    let password = c.password.trim().to_string();
    if user.is_empty() && password.is_empty() {
        return fail(StatusCode::BAD_REQUEST, "账号名和密码至少改一个");
    }
    if !user.is_empty() {
        if user.chars().count() < 2 || user.chars().count() > 32 {
            return fail(StatusCode::BAD_REQUEST, "账号名要 2 到 32 个字符");
        }
        if user.contains([':', ' ', '\n', '\r', '\0']) {
            return fail(StatusCode::BAD_REQUEST, "账号名里不能有冒号、空格或换行");
        }
    }
    if !password.is_empty() && password.chars().count() < 6 {
        return fail(StatusCode::BAD_REQUEST, "密码要 6 位以上");
    }
    let auth = app.auth.lock().ok().and_then(|a| a.clone());
    let (final_user, final_password) = match auth {
        Some(auth) => {
            // 已经设过：要拿出现在的密码（Cookie 登录着的、或者带了 Basic 的都不用再给）
            let given = basic_credentials(&headers);
            let ok = (!c.current.trim().is_empty() && auth.verify(&auth.user(), c.current.trim()))
                || given.as_ref().is_some_and(|(u, p)| auth.verify(u, p));
            if !ok {
                return fail(StatusCode::UNAUTHORIZED, "现在的密码不对");
            }
            let user = if user.is_empty() { auth.user() } else { user };
            let password = if password.is_empty() {
                // 只改账号名时密码不动：从请求的凭据里拿现在的密码
                given
                    .as_ref()
                    .map(|(_, p)| p.clone())
                    .unwrap_or_else(|| c.current.trim().to_string())
            } else {
                password
            };
            auth.update(user.clone(), password.clone());
            (user, password)
        }
        None => {
            // 还没设过：从这里设上，此后整个控制台都要账号 + 密码
            let user = if user.is_empty() {
                crate::auth::DEFAULT_USER.to_string()
            } else {
                user
            };
            if password.chars().count() < 6 {
                return fail(StatusCode::BAD_REQUEST, "第一次设置时密码要 6 位以上");
            }
            if let Ok(mut slot) = app.auth.lock() {
                *slot = Some(Arc::new(crate::auth::Auth::new(
                    user.clone(),
                    password.clone(),
                )));
            }
            (user, password)
        }
    };
    if let Some(path) = &app.account_file {
        match std::fs::write(path, format!("{final_user}\n{final_password}\n")) {
            Ok(()) => info!(path = %path.display(), "console account saved"),
            Err(e) => {
                return fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(
                        "账号已经生效，但没写进 {}：{e}（重启后会回到原来的）",
                        path.display()
                    ),
                );
            }
        }
    }
    reply(
        StatusCode::OK,
        ConsoleState {
            set: true,
            user: final_user,
        },
    )
}

async fn server_config(State(app): State<Arc<App>>) -> Response {
    reply(StatusCode::OK, app.server.config())
}

async fn set_server_config(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Set {
        server: String,
        #[serde(default)]
        fingerprint: String,
        #[serde(default)]
        token: String,
    }
    let s: Set = match read(&body) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match app.server.set(&s.server, &s.fingerprint, &s.token) {
        Ok(cfg) => reply(StatusCode::OK, cfg),
        Err(e) => fail(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

#[derive(Serialize)]
struct Fingerprints {
    /// 中继服务器的证书指纹（客户端"服务器设置"里填的那个）。第一次连接时记下的也算
    relay: Option<String>,
    /// 是否固定了指纹（false = 第一次连接记下的）
    relay_pinned: bool,
    /// 控制台自己的 HTTPS 证书指纹
    console: String,
}

fn current_fingerprints(app: &App) -> Fingerprints {
    let link = app.server.current();
    Fingerprints {
        relay: link.trusted_fingerprint(),
        relay_pinned: link.pinned(),
        console: app.certs.fingerprint(),
    }
}

/// 重新生成网页控制台自己的 HTTPS 证书（cert.pem / key.pem），并让新连接立即生效。
async fn regenerate_console_certificate(State(app): State<Arc<App>>) -> Response {
    match app.certs.regenerate() {
        Ok(fingerprint) => {
            info!(%fingerprint, "web console HTTPS certificate regenerated from the admin page");
            reply(
                StatusCode::OK,
                serde_json::json!({
                    "fingerprint": fingerprint,
                    "fingerprints": current_fingerprints(&app),
                }),
            )
        }
        Err(e) => fail(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn fingerprints(State(app): State<Arc<App>>) -> Response {
    reply(StatusCode::OK, current_fingerprints(&app))
}

/// 让中继服务器重新生成它自己的 QUIC 证书（cert.pem / key.pem）并立即用于新连接；
/// 成功后网页控制台自动记住新指纹，其它已固定的客户端需要同步填入新指纹。
async fn regenerate_relay_certificate(State(app): State<Arc<App>>) -> Response {
    let Some(url) = &app.admin_url else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "没设中继的管理端口（启动时设 AIRHAND_ADMIN_URL / AIRHAND_ADMIN_TOKEN）",
        );
    };
    let text = match relay_call(
        url,
        &app.admin_token,
        "POST",
        "/certificate/regenerate",
        Some("{}"),
    )
    .await
    {
        Ok(text) => text,
        Err(e) => return fail(StatusCode::BAD_GATEWAY, format!("中继没有回答：{e}")),
    };
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return fail(StatusCode::BAD_GATEWAY, format!("中继回答格式不对：{e}")),
    };
    let Some(fingerprint) = v.get("fingerprint").and_then(|x| x.as_str()) else {
        return fail(
            StatusCode::BAD_GATEWAY,
            format!("中继没有返回新指纹：{text}"),
        );
    };
    let current = app.server.config();
    if let Err(e) = app.server.set(&current.server, fingerprint, &current.token) {
        return fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("中继证书已更换，但网页控制台保存新指纹失败：{e:#}"),
        );
    }
    info!(%fingerprint, "relay certificate regenerated from the web console");
    reply(
        StatusCode::OK,
        serde_json::json!({
            "fingerprint": fingerprint,
            "fingerprints": current_fingerprints(&app),
        }),
    )
}

/// 改网页控制台信任的中继证书指纹：只改固定指纹，不会更换中继服务器自己的证书。
/// 空字符串 = 不固定，清掉自动记住的记录，下次连接重新记。
async fn set_fingerprint(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Set {
        #[serde(default)]
        fingerprint: String,
    }
    let s: Set = match read(&body) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let current = app.server.config();
    match app
        .server
        .set(&current.server, s.fingerprint.trim(), &current.token)
    {
        Ok(_) => {
            info!("relay certificate fingerprint changed from the web console");
            reply(StatusCode::OK, current_fingerprints(&app))
        }
        Err(e) => fail(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

/// 中继现在的接入令牌
async fn access_token(State(app): State<Arc<App>>) -> Response {
    let Some(url) = &app.admin_url else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "没设中继的管理端口（启动时设 AIRHAND_ADMIN_URL / AIRHAND_ADMIN_TOKEN）",
        );
    };
    match relay_call(url, &app.admin_token, "GET", "/access-token", None).await {
        Ok(text) => {
            let v: serde_json::Value =
                serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
            reply(
                StatusCode::OK,
                serde_json::json!({ "token": v.get("token").and_then(|t| t.as_str()).unwrap_or("") }),
            )
        }
        Err(e) => fail(StatusCode::BAD_GATEWAY, format!("中继没有回答：{e}")),
    }
}

async fn set_access_token(State(app): State<Arc<App>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Set {
        token: String,
    }
    let s: Set = match read(&body) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let token = s.token.trim().to_string();
    if token.chars().count() < 4 || token.chars().count() > 128 {
        return fail(StatusCode::BAD_REQUEST, "接入令牌要 4 到 128 个字符");
    }
    let Some(url) = &app.admin_url else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "没设中继的管理端口（启动时设 AIRHAND_ADMIN_URL / AIRHAND_ADMIN_TOKEN）",
        );
    };
    let body = serde_json::json!({ "token": token }).to_string();
    match relay_call(url, &app.admin_token, "POST", "/access-token", Some(&body)).await {
        Ok(_) => {
            // 网页控制台自己也是客户端：跟着保存新令牌，刷新页面后自动用新令牌重连
            let current = app.server.config();
            if let Err(e) = app
                .server
                .set(&current.server, &current.fingerprint, &token)
            {
                return fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("中继已换上新令牌，但网页控制台保存它失败：{e}"),
                );
            }
            info!("relay access token changed from the web console");
            reply(StatusCode::OK, serde_json::json!({ "token": token }))
        }
        Err(e) => fail(StatusCode::BAD_GATEWAY, format!("中继没有回答：{e}")),
    }
}

/// 请求头里 Basic 的账号和密码
fn basic_credentials(headers: &HeaderMap) -> Option<(String, String)> {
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
    let (u, p) = decoded.split_once(':')?;
    Some((u.to_string(), p.to_string()))
}

/// 跟中继的后台端口说一句话（`url` 形如 `airhand-server:6679`，没有协议前缀）。
/// 用裸 TCP 拼一行请求：那边就是个小服务，不值得为它拉一个 HTTP 客户端进来。
async fn relay_call(
    url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let addr = url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    let mut stream = tokio::net::TcpStream::connect(addr)
        .await
        .map_err(|e| format!("连不上 {addr}：{e}"))?;
    let body = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nhost: {addr}\r\nx-admin-token: {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    if !body.is_empty() {
        stream
            .write_all(body.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
    }
    stream.flush().await.map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        stream.read_to_end(&mut buf),
    )
    .await
    .map_err(|_| "超时".to_string())?
    .map_err(|e| e.to_string())?;
    let _ = read;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "回答不完整".to_string())?;
    let head = String::from_utf8_lossy(&buf[..split]).to_string();
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "看不懂的回答".to_string())?;
    let body = String::from_utf8_lossy(&buf[split + 4..]).to_string();
    if status != 200 {
        return Err(format!("中继回了 {status}: {body}"));
    }
    Ok(body)
}

/// 中继上绑定着的控制码（`code` 已格式化成 6 位字符）
async fn relay_get(
    url: &str,
    token: &str,
    path: &str,
) -> Result<Vec<(String, i64, String)>, String> {
    let body = relay_call(url, token, "GET", path, None).await?;
    #[derive(serde::Deserialize)]
    struct Row {
        code: String,
        #[serde(default)]
        pairing: String,
        #[serde(default)]
        last_seen: i64,
    }
    let rows: Vec<Row> = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| (r.code, r.last_seen, r.pairing))
        .collect())
}

async fn relay_post(url: &str, token: &str, path: &str, body: &str) -> Result<bool, String> {
    let text = relay_call(url, token, "POST", path, Some(body)).await?;
    Ok(serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("released").and_then(|b| b.as_bool()))
        .unwrap_or(true))
}
