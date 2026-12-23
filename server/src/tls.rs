//! 证书加载 / 自动生成。
//!
//! 首次启动时如果证书不存在，会生成一张自签名证书写到证书路径（默认是服务端程序旁边的 `data/` 文件夹，
//! 不存在就创建；Docker 镜像里设成了 `/data`，即 `docker-compose.yml` 旁边的 `data/` 目录），并在日志中打印其 SHA-256 指纹。
//! 把指纹填入客户端 `client/src-tauri/src/config.rs`（或构建时的 `AIRHAND_SERVER_FP` 环境变量，
//! 桌面版和 Android 都是；已经装好的客户端是 `config.toml` 里的 `server_fp`，Android 在应用的设置里改），
//! 以及网页控制台的 `AIRHAND_SERVER_FP` 环境变量，即可启用证书固定，防止中间人攻击。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tracing::info;

pub struct LoadedCert {
    pub chain: Vec<CertificateDer<'static>>,
    pub key: PrivateKeyDer<'static>,
    pub fingerprint: String,
}

pub fn load_or_generate(cert_path: &Path, key_path: &Path, names: &[String]) -> Result<LoadedCert> {
    if !cert_path.exists() || !key_path.exists() {
        info!(
            "no certificate found, generating a self-signed one: {}",
            cert_path.display()
        );
        let ck = rcgen::generate_simple_self_signed(names.to_vec())
            .context("can't generate the certificate")?;
        if let Some(dir) = cert_path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        if let Some(dir) = key_path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(cert_path, ck.cert.pem()).context("can't write the certificate")?;
        std::fs::write(key_path, ck.signing_key.serialize_pem())
            .context("can't write the private key")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(key_path, std::fs::Permissions::from_mode(0o600));
        }
    }

    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_path)
        .with_context(|| format!("can't read the certificate: {}", cert_path.display()))?
        .collect::<Result<_, _>>()
        .context("can't parse the certificate")?;
    anyhow::ensure!(
        !chain.is_empty(),
        "the certificate file is empty: {}",
        cert_path.display()
    );
    let key = PrivateKeyDer::from_pem_file(key_path)
        .with_context(|| format!("can't read the private key: {}", key_path.display()))?;

    let fingerprint = fingerprint(&chain[0]);
    Ok(LoadedCert {
        chain,
        key,
        fingerprint,
    })
}

/// 重新生成一张自签名证书，原子替换证书和私钥文件。调用方再用新的 [`LoadedCert`] 更新 QUIC 监听配置。
pub fn regenerate(cert_path: &Path, key_path: &Path, names: &[String]) -> Result<LoadedCert> {
    let ck = rcgen::generate_simple_self_signed(names.to_vec())
        .context("can't generate the certificate")?;
    let cert_pem = ck.cert.pem();
    let key_pem = ck.signing_key.serialize_pem();
    let chain = vec![ck.cert.der().clone()];
    let key = PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der());
    let fingerprint = fingerprint(&chain[0]);
    write_pair(cert_path, key_path, cert_pem.as_bytes(), key_pem.as_bytes())?;
    info!(%fingerprint, cert = %cert_path.display(), "regenerated the relay certificate");
    Ok(LoadedCert {
        chain,
        key: key.into(),
        fingerprint,
    })
}

/// 先写临时文件再一起 rename，避免只写了一半导致证书和私钥不匹配。
fn write_pair(cert: &Path, key: &Path, cert_pem: &[u8], key_pem: &[u8]) -> Result<()> {
    for dir in [cert.parent(), key.parent()].into_iter().flatten() {
        std::fs::create_dir_all(dir).ok();
    }
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = |path: &Path| {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".new.{}.{n}", std::process::id()));
        PathBuf::from(path.parent().unwrap_or(Path::new("."))).join(name)
    };
    let cert_tmp = tmp(cert);
    let key_tmp = tmp(key);
    std::fs::write(&cert_tmp, cert_pem)
        .with_context(|| format!("can't write the new certificate: {}", cert_tmp.display()))?;
    std::fs::write(&key_tmp, key_pem)
        .with_context(|| format!("can't write the new private key: {}", key_tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&key_tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&cert_tmp, cert)
        .with_context(|| format!("can't replace the certificate: {}", cert.display()))?;
    std::fs::rename(&key_tmp, key)
        .with_context(|| format!("can't replace the private key: {}", key.display()))?;
    Ok(())
}

pub fn fingerprint(cert: &CertificateDer<'_>) -> String {
    let digest = Sha256::digest(cert.as_ref());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
