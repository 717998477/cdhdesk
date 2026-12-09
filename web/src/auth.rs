//! 控制台的登录：**账号 + 密码**（HTTP Basic）。
//!
//! 用浏览器自带的登录框，不需要单独的登录页。登录成功后再发一个 Cookie：并不是所有浏览器都会在 WebSocket
//! 握手时带上 Basic 凭据，Cookie 则一定会带。Cookie 的值由账号和密码推导而来，所以服务重启后不用重新登录；
//! 改账号或密码后旧的 Cookie 立即失效。
//!
//! 账号和密码都可以在网页的"管理"页里改（见 [`crate::admin`]），存在 `console-account.txt` 里（一行账号、一行密码）。

use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE, SET_COOKIE, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::http::{App, Conn};

const COOKIE_NAME: &str = "airhand_auth";

/// 没设过的时候用的账号名
pub const DEFAULT_USER: &str = "admin";

pub struct Auth {
    /// 账号和密码都可以在网页控制台里改：改了之后旧的 Cookie 立即失效
    account: RwLock<(String, String)>,
}

impl Auth {
    pub fn new(user: String, password: String) -> Self {
        Self {
            account: RwLock::new((user, password)),
        }
    }

    /// 现在的账号和密码
    fn current(&self) -> (String, String) {
        self.account
            .read()
            .map(|a| a.clone())
            .unwrap_or_else(|_| (DEFAULT_USER.to_string(), String::new()))
    }

    /// 现在的账号名
    pub fn user(&self) -> String {
        self.current().0
    }

    /// 换账号和密码（网页控制台里改的）
    pub fn update(&self, user: String, password: String) {
        if let Ok(mut a) = self.account.write() {
            *a = (user, password);
        }
    }

    /// `user` 和 `password` 是不是现在这一对
    pub fn verify(&self, user: &str, password: &str) -> bool {
        let (u, p) = self.current();
        same(user.trim(), &u) & same(password, &p)
    }

    /// Cookie 的值由账号和密码推导而来：改了之后旧的 Cookie 就不认了
    fn token(&self) -> String {
        let (user, password) = self.current();
        hex(&Sha256::digest(
            [
                b"airhand-web-session\0".as_slice(),
                user.as_bytes(),
                b"\0".as_slice(),
                password.as_bytes(),
            ]
            .concat(),
        ))
    }

    /// 请求带着有效的 Cookie
    fn cookie_ok(&self, headers: &HeaderMap) -> bool {
        let token = self.token();
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|kv| kv.trim().strip_prefix(COOKIE_NAME)?.strip_prefix('='))
            .any(|v| same(v, &token))
    }

    /// `None`：没有提供凭据；`Some(ok)`：提供了，是否正确
    fn basic(&self, headers: &HeaderMap) -> Option<bool> {
        let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
        let (scheme, encoded) = value.trim().split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("basic") {
            return None;
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .ok()?;
        let decoded = String::from_utf8_lossy(&decoded);
        let (user, password) = decoded.split_once(':')?;
        Some(self.verify(user, password))
    }

    fn set_cookie(&self, secure: bool) -> HeaderValue {
        let secure = if secure { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Strict{secure}",
            self.token()
        ))
        .expect("valid cookie")
    }
}

/// 中间件：没有设置账号时直接放行
pub async fn check(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let auth = app.auth.lock().ok().and_then(|a| a.clone());
    let Some(auth) = auth else {
        return next.run(req).await;
    };
    if auth.cookie_ok(req.headers()) {
        return next.run(req).await;
    }
    match auth.basic(req.headers()) {
        Some(true) => {
            let secure = req.extensions().get::<Conn>().is_some_and(|c| c.tls);
            let mut res = next.run(req).await;
            res.headers_mut()
                .append(SET_COOKIE, auth.set_cookie(secure));
            res
        }
        Some(false) => {
            // 账号或密码不对：放慢一点，让暴力猜测更难
            tokio::time::sleep(Duration::from_millis(700)).await;
            unauthorized()
        }
        None => unauthorized(),
    }
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(
            WWAT,
            HeaderValue::from_static(r#"Basic realm="Airhand", charset="UTF-8""#),
        )],
        "Airhand: sign in required",
    )
        .into_response()
}

const WWAT: axum::http::header::HeaderName = WWW_AUTHENTICATE;

/// 比较时间与内容无关（先各自取哈希，再逐字节比较）
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(axum::http::HeaderName, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(k.clone(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn basic_and_cookie() {
        let auth = Auth::new("admin".into(), "s3cret:x".into());
        let basic = |user_pass: &str| {
            let enc = base64::engine::general_purpose::STANDARD.encode(user_pass);
            auth.basic(&headers(&[(AUTHORIZATION, &format!("Basic {enc}"))]))
        };
        assert_eq!(basic("admin:s3cret:x"), Some(true));
        assert_eq!(basic("someone:s3cret:x"), Some(false));
        assert_eq!(basic("admin:wrong"), Some(false));
        assert_eq!(basic("nocolon"), None);
        assert_eq!(auth.basic(&headers(&[(AUTHORIZATION, "Bearer x")])), None);
        assert_eq!(auth.basic(&HeaderMap::new()), None);

        let cookie = auth.set_cookie(true);
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.ends_with("; Secure"), "{cookie}");
        let pair = cookie.split(';').next().unwrap();
        assert!(auth.cookie_ok(&headers(&[(COOKIE, &format!("a=b; {pair}; c=d"))])));
        assert!(!auth.cookie_ok(&headers(&[(COOKIE, "airhand_auth=nope")])));
        assert!(!auth.cookie_ok(&HeaderMap::new()));
        // 换了账号，旧 Cookie 失效
        auth.update("boss".into(), "s3cret:x".into());
        assert!(auth.verify("boss", "s3cret:x"));
        assert!(!auth.verify("admin", "s3cret:x"));
        assert!(!auth.cookie_ok(&headers(&[(COOKIE, pair)])));
        // 只换密码，旧 Cookie 也失效
        auth.update("boss".into(), "other".into());
        assert!(auth.verify("boss", "other"));
        assert!(!auth.cookie_ok(&headers(&[(COOKIE, pair)])));
    }
}
