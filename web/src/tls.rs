//! 网页的 HTTPS 证书。
//!
//! 浏览器只在安全的页面（HTTPS 或 localhost）上提供 WebCodecs 视频解码，所以从其它电脑打开控制台必须用 HTTPS。
//! 默认用自签名证书（浏览器第一次打开时会提示不受信任，确认继续即可）；也可以换成自己的证书。
//!
//! `CertStore` 保存当前使用的证书和文件路径，支持从网页管理页直接重新生成自签名证书并热替换（不用重启容器）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result, bail};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tokio_rustls::TlsAcceptor;
use tracing::info;

pub struct Tls {
    pub acceptor: TlsAcceptor,
    /// 叶子证书的 SHA-256 指纹（浏览器的证书详情里能看到，可以核对）
    pub fingerprint: String,
}

/// 当前生效的 HTTPS 证书；文件路径存在时可以重新生成并立即替换（新连接使用新证书）
pub struct CertStore {
    files: Option<CertFiles>,
    current: RwLock<Tls>,
}

struct CertFiles {
    cert: PathBuf,
    key: PathBuf,
    names: Vec<String>,
}

impl CertStore {
    /// 读取证书；文件不存在时生成一张自签名证书写进去（之后重启都用它，浏览器就不会每次都提示）。
    pub fn load_or_generate(cert: &Path, key: &Path, names: &[String]) -> Result<Self> {
        let tls = load_or_generate(cert, key, names)?;
        Ok(Self {
            files: Some(CertFiles {
                cert: cert.to_path_buf(),
                key: key.to_path_buf(),
                names: names.to_vec(),
            }),
            current: RwLock::new(tls),
        })
    }

    /// 临时生成一张自签名证书（只在内存里，重启后会换一张）。
    pub fn ephemeral(names: &[String]) -> Result<Self> {
        Ok(Self {
            files: None,
            current: RwLock::new(generate(names)?),
        })
    }

    pub fn acceptor(&self) -> TlsAcceptor {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .acceptor
            .clone()
    }

    pub fn fingerprint(&self) -> String {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .fingerprint
            .clone()
    }

    /// 重新生成一张自签名证书，写到 `AIRHAND_WEB_CERT` / `AIRHAND_WEB_KEY` 两个文件并立即生效
    ///（已经在进行的连接继续用旧证书，新连接用新证书）。返回新的 SHA-256 指纹。
    pub fn regenerate(&self) -> Result<String> {
        let Some(files) = &self.files else {
            bail!(
                "没有配置 AIRHAND_WEB_CERT / AIRHAND_WEB_KEY，当前证书只在内存里，不能重新生成文件"
            );
        };
        let ck = rcgen::generate_simple_self_signed(files.names.clone())
            .context("can't generate the certificate")?;
        let cert_pem = ck.cert.pem();
        let key_pem = ck.signing_key.serialize_pem();
        let chain = vec![ck.cert.der().clone()];
        let key = PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der());
        let tls = build(chain, key.into())?;
        let fp = tls.fingerprint.clone();
        write_pair(
            &files.cert,
            &files.key,
            cert_pem.as_bytes(),
            key_pem.as_bytes(),
        )?;
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = tls;
        info!(
            fingerprint = %fp,
            cert = %files.cert.display(),
            key = %files.key.display(),
            "regenerated the web console HTTPS certificate"
        );
        Ok(fp)
    }
}

/// 两个文件先各自写到同目录的临时文件，再一起 rename，避免只写了一半导致证书和私钥不匹配。
fn write_pair(cert: &Path, key: &Path, cert_pem: &[u8], key_pem: &[u8]) -> Result<()> {
    for dir in [cert.parent(), key.parent()].into_iter().flatten() {
        std::fs::create_dir_all(dir).ok();
    }
    let cert_tmp = PathBuf::from(format!("{}.new", cert.display()));
    let key_tmp = PathBuf::from(format!("{}.new", key.display()));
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

/// 读取证书；文件不存在时生成一张自签名证书写进去（之后重启都用它，浏览器就不会每次都提示）。
pub fn load_or_generate(cert_path: &Path, key_path: &Path, names: &[String]) -> Result<Tls> {
    if !cert_path.exists() || !key_path.exists() {
        info!(
            "no HTTPS certificate found, generating a self-signed one: {}",
            cert_path.display()
        );
        let ck = rcgen::generate_simple_self_signed(names.to_vec())
            .context("can't generate the certificate")?;
        for dir in [cert_path.parent(), key_path.parent()]
            .into_iter()
            .flatten()
        {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(cert_path, ck.cert.pem())
            .with_context(|| format!("can't write the certificate: {}", cert_path.display()))?;
        std::fs::write(key_path, ck.signing_key.serialize_pem())
            .with_context(|| format!("can't write the private key: {}", key_path.display()))?;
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
    build(chain, key)
}

/// 临时生成一张自签名证书（只在内存里，重启后会换一张）。
pub fn generate(names: &[String]) -> Result<Tls> {
    let ck = rcgen::generate_simple_self_signed(names.to_vec())
        .context("can't generate the certificate")?;
    let key = PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der());
    build(vec![ck.cert.der().clone()], key.into())
}

fn build(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Tls> {
    let fingerprint = Sha256::digest(chain[0].as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .context("the certificate and private key don't match")?;
    // WebSocket 走 HTTP/1.1 的 Upgrade
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Tls {
        acceptor: TlsAcceptor::from(Arc::new(config)),
        fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_signed() {
        let a = generate(&["localhost".into(), "192.168.1.10".into()]).unwrap();
        assert_eq!(a.fingerprint.len(), 64);

        let dir = std::env::temp_dir().join(format!("airhand-web-tls-{}", std::process::id()));
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let first = load_or_generate(&cert, &key, &["localhost".into()]).unwrap();
        // 第二次读取同一张证书
        let again = load_or_generate(&cert, &key, &["localhost".into()]).unwrap();
        assert_eq!(first.fingerprint, again.fingerprint);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regenerate_replaces_files_and_takes_effect() {
        let dir = std::env::temp_dir().join(format!(
            "airhand-web-tls-regen-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let store = CertStore::load_or_generate(&cert, &key, &["localhost".into()]).unwrap();
        let before = store.fingerprint();
        let after = store.regenerate().unwrap();
        assert_ne!(before, after);
        assert_eq!(store.fingerprint(), after);
        let on_disk = CertStore::load_or_generate(&cert, &key, &["localhost".into()]).unwrap();
        assert_eq!(on_disk.fingerprint(), after);

        let ephemeral = CertStore::ephemeral(&["localhost".into()]).unwrap();
        assert!(ephemeral.regenerate().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
