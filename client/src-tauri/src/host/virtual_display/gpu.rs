//! MttVDD 按显卡的 DXGI 名称选渲染设备。让虚拟屏在能硬件编码的显卡上渲染，
//! 桌面复制才能把纹理直接交给同一块显卡上的编码器（#69）。

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use airhand_proto::session::Codec;
use anyhow::{Context, Result, anyhow, ensure};
use tracing::{debug, warn};

use crate::host::{capture, encoder};
use crate::status::StatusHub;

/// 交给 MttVDD（读 adapter.txt，没有时按显存大小选）。
pub(super) const DEFAULT: &str = "default";

/// 被控端当前的设置。正在使用的虚拟屏不动，下一次启用时再读。
static PREFERENCE: LazyLock<Mutex<Option<String>>> =
    LazyLock::new(|| Mutex::new(crate::config::settings().virtual_display_gpu.clone()));

pub(crate) fn preference() -> String {
    PREFERENCE.lock().unwrap().clone().unwrap_or_default()
}

/// 设置页只列名称，不为打开设置而启动编码器。MttVDD 不能区分同名的显卡。
pub(crate) fn names() -> Result<Vec<String>> {
    let mut names = Vec::new();
    for (name, _) in capture::hardware_adapters()? {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

pub(crate) fn set(hub: &StatusHub, gpu: String) {
    if let Err(e) = save(hub, gpu) {
        warn!("can't save the virtual display GPU: {e:#}");
    }
}

/// 托盘发来的名字在被控端再核对一次。保存成功后才通知设置页，不能把没写进去的值显示成已保存。
fn save(hub: &StatusHub, gpu: String) -> Result<()> {
    ensure!(
        hub.borrow().host.virtual_display_gpu.is_some(),
        "virtual display unavailable"
    );
    ensure!(
        gpu.is_empty() || gpu == DEFAULT || names()?.contains(&gpu),
        "unknown virtual display GPU"
    );
    let mut preference = PREFERENCE.lock().unwrap();
    crate::config::save_virtual_display_gpu(&gpu)?;
    *preference = (!gpu.is_empty()).then(|| gpu.clone());
    hub.send_modify(|s| s.host.virtual_display_gpu = Some(gpu));
    Ok(())
}

/// 每次启用前重新枚举，显卡可能已被插拔或停用。驱动探测可能卡住，不能耽误补屏或防窥结束时恢复本机显示器。
pub(super) fn render_gpu() -> Result<String> {
    let configured = PREFERENCE.lock().unwrap().clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("airhand-display-gpu".into())
        .spawn(move || {
            let _ = tx.send(detect(configured.as_deref()));
        })?;
    rx.recv_timeout(Duration::from_secs(3))
        .context("waiting for the virtual display GPU probe")?
}

fn detect(configured: Option<&str>) -> Result<String> {
    // 上一次超时的线程可能还卡在显卡驱动里，不要每次启用都再卡住一个。
    static PROBE: Mutex<()> = Mutex::new(());
    let _guard = PROBE
        .try_lock()
        .map_err(|_| anyhow!("a virtual display GPU probe is still running"))?;
    let adapters = capture::hardware_adapters()?;
    Ok(select(configured, &adapters, encoder::probe_adapter).to_owned())
}

fn select<'a, T>(
    configured: Option<&str>,
    adapters: &'a [(String, T)],
    mut probe: impl FnMut(&T, Codec) -> Result<bool>,
) -> &'a str {
    if let Some(requested) = configured {
        if requested.eq_ignore_ascii_case(DEFAULT) {
            return DEFAULT;
        }
        // 写 DXGI 返回的原名。驱动找不到指定的卡时会静默改选显存最大的，先在这里报出来。
        let key = requested.to_lowercase();
        if let Some((name, _)) = adapters
            .iter()
            .find(|(name, _)| name.trim().to_lowercase() == key)
        {
            return name;
        }
        warn!(
            requested,
            available = ?adapters.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            "config.toml: virtual_display_gpu not found, using the driver's default"
        );
        return DEFAULT;
    }
    // 只有一块显卡时驱动本来就会选它，不为此额外启动一次编码器。
    if adapters.len() < 2 {
        return DEFAULT;
    }
    for codec in [Codec::AV1, Codec::H265] {
        for (name, adapter) in adapters {
            match probe(adapter, codec) {
                Ok(true) => {
                    debug!(gpu = name, ?codec, "encoder probe succeeded");
                    return name;
                }
                Ok(false) => {}
                Err(e) => debug!(gpu = name, ?codec, "encoder probe failed: {e:#}"),
            }
        }
    }
    DEFAULT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_name_overrides_encoding_support_and_must_match_in_full() {
        let adapters = [
            ("RTX 3090".into(), ()),
            ("NVIDIA GeForce RTX 4080".into(), ()),
        ];
        let pick = |name| select(Some(name), &adapters, |_, _| panic!("unexpected probe"));
        assert_eq!(pick("nvidia geforce rtx 4080"), "NVIDIA GeForce RTX 4080");
        assert_eq!(pick("RTX 4080"), DEFAULT);
        assert_eq!(pick("default"), DEFAULT);
    }

    #[test]
    fn no_encoder_probe_without_a_choice() {
        let adapters = [("GPU".into(), ())];
        for list in [&adapters[..], &adapters[..0]] {
            assert_eq!(
                select(None, list, |_, _| panic!("unexpected probe")),
                DEFAULT
            );
        }
    }

    #[test]
    fn tries_av1_on_every_gpu_before_hevc_then_defers_to_the_driver() {
        let adapters = [("RTX 3090".into(), 1), ("RTX 4080".into(), 2)];
        let gpu = select(None, &adapters, |&id, codec| {
            Ok(codec == Codec::H265 || (id == 2 && codec == Codec::AV1))
        });
        assert_eq!(gpu, "RTX 4080");
        let gpu = select(None, &adapters, |&id, codec| {
            if codec == Codec::AV1 {
                anyhow::bail!("registered but unusable");
            }
            Ok(id == 1 && codec == Codec::H265)
        });
        assert_eq!(gpu, "RTX 3090");
        assert_eq!(select(None, &adapters, |_, _| Ok(false)), DEFAULT);
    }

    /// 只探测，不改显示设置：`cargo test --lib virtual_display_gpu_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn virtual_display_gpu_probe() {
        let start = std::time::Instant::now();
        let gpu = render_gpu().unwrap();
        println!("virtual display GPU: {gpu} ({:?})", start.elapsed());
        let hub = crate::status::new_hub();
        hub.send_modify(|s| s.host.virtual_display_gpu = Some(String::new()));
        for name in names().unwrap() {
            save(&hub, name.clone()).unwrap();
            assert_eq!(render_gpu().unwrap(), name);
            println!("manual: {name}");
        }
        save(&hub, String::new()).unwrap();
    }
}
