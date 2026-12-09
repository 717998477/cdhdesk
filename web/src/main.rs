//! Airhand 网页控制台：控制端跑在服务器 / 容器里，在浏览器里使用。
//!
//! 浏览器打开这个服务的端口就是控制台（与桌面版同一套界面，见 `client/src`）。每个浏览器标签页
//! 通过 WebSocket 连到这里，各自有一个独立的控制端（见 [`console`]）：它用 QUIC 连接中转服务器，
//! 把画面原样转给浏览器，由浏览器用 WebCodecs 解码。
//!
//! 环境变量：
//! * `AIRHAND_SERVER`          中转服务器地址 `host:port`，默认 `127.0.0.1:4433`
//! * `AIRHAND_SERVER_FP`       中转服务器的证书指纹（服务器日志里打印的那个）；不设置则第一次连上时记下服务器的指纹，
//!   之后只认它（见 [`trust`]）
//! * `AIRHAND_SERVER_TRUST`    没有设置 `AIRHAND_SERVER_FP` 时，记下的指纹存在这个文件里。默认放在 `AIRHAND_WEB_CERT`
//!   所在的目录（`server-trust.txt`）；都没有设置时只记在内存里，重启后重新记
//! * `AIRHAND_WEB_IDENTITY`    网页控制台的端到端加密身份存在这个文件里（见 [`identity`]）。默认放在 `AIRHAND_WEB_CERT`
//!   所在的目录（`controller-key.txt`）；都没有设置时只记在内存里，重启后配对过的电脑要重新配对
//! * `AIRHAND_NAME`            被控端托盘里显示的控制端名称，默认 `Airhand Web`
//! * `AIRHAND_WEB_LISTEN`      监听地址（TCP），默认 `0.0.0.0:8080`。同一个端口同时支持 HTTP 和 HTTPS
//! * `AIRHAND_WEB_PASSWORD`    访问密码（浏览器弹出登录框）；不设置则不需要登录。账号名默认 `admin`
//! * `AIRHAND_WEB_USER`        初始账号名（默认 `admin`）
//! * `AIRHAND_WEB_ACCOUNT_FILE` 账号和密码存在这个文件里（一行账号、一行密码，网页里改过的写在这里），
//!   默认 `AIRHAND_WEB_DATA/console-account.txt` 或证书旁边的 `console-account.txt`
//! * `AIRHAND_WEB_CERT` / `AIRHAND_WEB_KEY`
//!   HTTPS 证书和私钥（PEM）。文件不存在时生成一张自签名证书写到这里；不设置则每次启动临时生成
//! * `AIRHAND_WEB_CERT_NAMES`  自动生成证书时写入的域名 / IP，逗号分隔，默认 `localhost`
//! * `AIRHAND_WEB_ACCOUNTS`     账号和"我的设备"存在这个文件里（JSON），默认放在 `AIRHAND_WEB_CERT` 所在的目录
//!   （`accounts.json`）；不设置时为 `AIRHAND_WEB_DATA/accounts.json`，都没有时只在内存里（重启就没了）
//! * `AIRHAND_WEB_ROOT`        控制台网页所在的目录（`client/` 里 `npm run build` 的输出），默认 `../client/dist`
//!   （在 `web/` 里 `cargo run` 时正好是它；Docker 镜像里另有设置）
//! * `RUST_LOG`                日志级别，默认 `info`

mod account;
mod admin;
mod auth;
mod console;
mod http;
mod identity;
mod tls;
mod trust;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use airhand_link::LinkConfig;
use anyhow::{Context, Result, bail, ensure};
use tracing::{info, warn};

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_or(key: &str, default: &str) -> String {
    env(key).unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,quinn=warn,quinn_proto=warn".into()),
        )
        .init();

    let server = env_or("AIRHAND_SERVER", "127.0.0.1:4433");
    let fingerprint = env("AIRHAND_SERVER_FP").unwrap_or_default();
    let name = env_or("AIRHAND_NAME", "Airhand Web");
    let os = format!("{} (web console)", std::env::consts::OS);
    let mut link = LinkConfig::new(server.trim(), &fingerprint, name, os)
        .context("invalid AIRHAND_SERVER_FP")?;
    if !link.pinned() {
        let trust_file = env("AIRHAND_SERVER_TRUST").map(PathBuf::from).or_else(|| {
            env("AIRHAND_WEB_CERT")
                .and_then(|c| Some(Path::new(&c).parent()?.join("server-trust.txt")))
        });
        match trust_file {
            Some(path) => {
                info!(
                    "AIRHAND_SERVER_FP is not set: the relay server's certificate is remembered on the first connection ({}) and a different one is refused later",
                    path.display()
                );
                link = link.with_store(Arc::new(trust::FileTrust::new(path)));
            }
            None => warn!(
                "AIRHAND_SERVER_FP is not set: the relay server's certificate is remembered on the first connection, but only until restart (set AIRHAND_SERVER_TRUST to keep it, or AIRHAND_SERVER_FP to pin it)"
            ),
        }
    }

    let listen: SocketAddr = env_or("AIRHAND_WEB_LISTEN", "0.0.0.0:8080")
        .parse()
        .context("invalid AIRHAND_WEB_LISTEN")?;
    let root = PathBuf::from(env_or("AIRHAND_WEB_ROOT", "../client/dist"));
    ensure!(
        root.join("index.html").is_file(),
        "the console isn't built: {} has no index.html (run `npm run build` in client/, or set AIRHAND_WEB_ROOT)",
        root.display()
    );

    let names: Vec<String> = env_or("AIRHAND_WEB_CERT_NAMES", "localhost")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let tls = match (env("AIRHAND_WEB_CERT"), env("AIRHAND_WEB_KEY")) {
        (Some(cert), Some(key)) => {
            tls::load_or_generate(Path::new(&cert), Path::new(&key), &names)?
        }
        (None, None) => tls::generate(&names)?,
        _ => bail!("set both AIRHAND_WEB_CERT and AIRHAND_WEB_KEY, or neither"),
    };
    info!("HTTPS certificate SHA-256 fingerprint: {}", tls.fingerprint);

    let data = env("AIRHAND_WEB_DATA").map(PathBuf::from);
    // 账号文件：一行账号、一行密码。网页里改过的优先，其次是环境变量里的初始账号
    let account_file = env("AIRHAND_WEB_ACCOUNT_FILE")
        .map(PathBuf::from)
        .or_else(|| {
            data.clone()
                .map(|d| d.join("console-account.txt"))
                .or_else(|| {
                    env("AIRHAND_WEB_CERT")
                        .and_then(|c| Some(Path::new(&c).parent()?.join("console-account.txt")))
                })
        });
    let saved = account_file
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| {
            let mut lines = text.lines().map(str::trim);
            let user = lines.next().unwrap_or_default().to_string();
            let pass = lines.next().unwrap_or_default().to_string();
            (user, pass)
        })
        .filter(|(u, p)| !p.is_empty() && !u.is_empty());
    let account = saved.or_else(|| {
        env("AIRHAND_WEB_PASSWORD").map(|p| {
            (
                env("AIRHAND_WEB_USER").unwrap_or_else(|| auth::DEFAULT_USER.to_string()),
                p,
            )
        })
    });
    if account.is_some() {
        info!("console account is in effect (change the user name and password on the 管理 page)");
    }
    if account.is_none() {
        info!(
            "AIRHAND_WEB_PASSWORD is not set: anyone who can reach this port can use the console (a control code is still needed for each computer)"
        );
    }
    let identity_file = env("AIRHAND_WEB_IDENTITY").map(PathBuf::from).or_else(|| {
        env("AIRHAND_WEB_CERT")
            .and_then(|c| Some(Path::new(&c).parent()?.join("controller-key.txt")))
    });
    let accounts = account::Accounts::load(account::store_path(
        env("AIRHAND_WEB_CERT").as_deref().map(Path::new),
        data.as_deref(),
    ));
    let admin_url = env("AIRHAND_ADMIN_URL").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let admin_token = env("AIRHAND_ADMIN_TOKEN").unwrap_or_default();
    if admin_url.is_some() {
        info!("admin page can list and release control codes on the relay");
    }
    let app = Arc::new(http::App {
        link: Arc::new(link),
        admin_url,
        admin_token,
        auth: std::sync::Mutex::new(
            account.map(|(u, p)| Arc::new(auth::Auth::new(u, p))),
        ),
        account_file,
        console_fp: tls.fingerprint.clone(),
        accounts,
        identity: identity::load(identity_file.as_deref()),
    });
    let router = http::router(app.clone(), &root);
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("can't listen on {listen}"))?;
    info!(
        relay = %app.link.server,
        pinned = app.link.pinned(),
        "Airhand web console listening on {listen} (HTTP and HTTPS on the same port). Open http://localhost:{port} on this computer, or https://<this computer's address>:{port} from other computers",
        port = listen.port(),
    );

    http::serve(listener, router, tls.acceptor, shutdown_signal()).await;
    info!("shutting down…");
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = term.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
