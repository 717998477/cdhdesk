//! 发布者在 CI 签名（.github/scripts/sign-update.mjs）。GitHub API 只用于发现候选版本。
//! 不信任镜像给出的链接、大小或摘要；验签后从仓库、版本和本机平台重建下载地址。

use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use serde::Deserialize;

use super::{Asset, Release};

pub(super) const PUBLIC_KEY: Option<&str> = match option_env!("AIRHAND_UPDATE_PUBLIC_KEY") {
    Some(k) if !k.is_empty() => Some(k),
    _ => None,
};

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
struct Manifest {
    format: String,
    repo: String,
    version: String,
    prerelease: bool,
    assets: HashMap<String, File>,
}

#[derive(Deserialize)]
struct File {
    size: u64,
    sha256: String,
}

/// `candidate` 来自 pick，只用它的语义化版本和预发布标记。签名覆盖 payload 原始 UTF-8，不重新序列化。
pub(super) fn verify(
    text: &str,
    key: &str,
    repo: &str,
    candidate: &Release,
    suffix: &str,
    proxy: &str,
) -> Option<Release> {
    let envelope: Envelope = serde_json::from_str(text).ok()?;
    // Node / Android 用 X.509 SPKI，ring 接受其中的未压缩 SEC1 公钥。只认 id-ecPublicKey + prime256v1。
    const P256_SPKI: &[u8] = b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\x00";
    let der = STANDARD.decode(key).ok()?;
    let point = der.strip_prefix(P256_SPKI)?;
    let signature = STANDARD.decode(envelope.signature).ok()?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point)
        .verify(envelope.payload.as_bytes(), &signature)
        .ok()?;
    let signed: Manifest = serde_json::from_str(&envelope.payload).ok()?;
    if signed.format != "airhand-update-v1"
        || signed.repo != repo
        || signed.version != candidate.version
        || signed.prerelease != candidate.prerelease
    {
        return None;
    }
    let version = signed.version;
    let name = format!("Airhand_{version}_{suffix}");
    let file = signed.assets.get(&name)?;
    if !(1..=super::install::MAX_SIZE).contains(&file.size) {
        return None;
    }
    let releases = format!("https://github.com/{repo}/releases");
    Some(Release {
        page: format!("{releases}/tag/v{version}"),
        asset: Asset {
            url: format!("{proxy}{releases}/download/v{version}/{name}"),
            name,
            size: file.size,
            sha256: Some(airhand_link::secure::unhex32(&file.sha256)?),
            sums: None,
        },
        version,
        prerelease: signed.prerelease,
    })
}
