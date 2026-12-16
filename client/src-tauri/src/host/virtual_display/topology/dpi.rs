//! Windows 的逐屏缩放属于 CCD 源，不是路径的 scaling（图像拉伸方式）。
//! -3/-4 是未公开的 DisplayConfig 包。先探测、检查范围，设完读回；不支持时
//! 保持 Windows 的设置，不写注册表，也不用更改全局 DPI 的接口。

use anyhow::{Result, ensure};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_HEADER as Header, DISPLAYCONFIG_DEVICE_INFO_TYPE as Kind,
    DISPLAYCONFIG_PATH_SOURCE_INFO as Source, DisplayConfigGetDeviceInfo,
    DisplayConfigSetDeviceInfo,
};

const STEPS: [u16; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

#[repr(C)]
#[derive(Default)]
struct Get {
    header: Header,
    min: i32,
    current: i32,
    max: i32,
}

#[repr(C)]
struct Set {
    header: Header,
    relative: i32,
}

fn header<T>(source: &Source, kind: i32) -> Header {
    Header {
        r#type: Kind(kind),
        size: size_of::<T>() as u32,
        adapterId: source.adapterId,
        id: source.id,
    }
}

impl Get {
    fn read(source: &Source) -> Result<Self> {
        let mut packet = Self {
            header: header::<Self>(source, -3),
            ..Self::default()
        };
        // 传整个包的地址，Windows 会越过公共头写入后三个字段。
        let r = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut packet).cast()) };
        ensure!(r == 0, "can't read display scale ({r})");
        ensure!(packet.percent().is_some(), "unknown Windows scaling range");
        Ok(packet)
    }

    // min 对应 100%，0 是这块屏幕自己的推荐值。自定义全局 DPI 可能返回哨兵值。
    fn percent(&self) -> Option<u16> {
        if self.min > 0
            || self.max < 0
            || self.max.checked_sub(self.min)? >= STEPS.len() as i32
            || !(self.min..=self.max).contains(&self.current)
        {
            return None;
        }
        STEPS.get((self.current - self.min) as usize).copied()
    }

    fn relative(&self, percent: Option<u16>, clamp: bool) -> Option<i32> {
        self.percent()?;
        let Some(percent) = percent else {
            return Some(0);
        };
        let index = STEPS.iter().position(|&p| p == percent)?;
        let step = self.min + index as i32;
        (clamp || step <= self.max).then_some(step.min(self.max))
    }
}

pub(super) fn current(source: &Source) -> Option<u16> {
    Get::read(source).ok()?.percent()
}

pub(super) fn apply(source: &Source, percent: Option<u16>, inherit: bool) -> Result<()> {
    let before = Get::read(source)?;
    let Some(relative) = before.relative(percent, inherit) else {
        anyhow::bail!("unsupported scale {percent:?}");
    };
    if before.current == relative {
        return Ok(());
    }
    let packet = Set {
        header: header::<Set>(source, -4),
        relative,
    };
    let r = unsafe { DisplayConfigSetDeviceInfo(std::ptr::from_ref(&packet).cast()) };
    ensure!(r == 0, "can't change virtual display scale ({r})");
    let after = Get::read(source)?;
    ensure!(
        after.current == relative,
        "Windows didn't apply display scale"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_percentage_not_the_primary_s_relative_step() {
        let primary = Get {
            min: -3,
            current: -1,
            max: 4,
            ..Get::default()
        };
        let secondary = Get {
            min: -1,
            current: 0,
            max: 2,
            ..Get::default()
        };
        assert_eq!(primary.percent(), Some(150));
        assert_eq!(secondary.relative(primary.percent(), true), Some(1));
        assert_eq!(secondary.relative(None, false), Some(0));
        assert_eq!(secondary.relative(Some(200), true), Some(2));
        assert_eq!(secondary.relative(Some(200), false), None);
        assert_eq!(primary.relative(Some(300), true), Some(4));
        assert_eq!(primary.relative(Some(111), false), None);
    }

    #[test]
    fn invalid_or_custom_ranges_are_not_written() {
        for (min, current, max) in [
            (1, 1, 1),
            (-1, 123456, 5),
            (i32::MIN, 0, i32::MAX),
            (-2, 0, 20),
        ] {
            let range = Get {
                min,
                current,
                max,
                ..Get::default()
            };
            assert_eq!(range.percent(), None);
            assert_eq!(range.relative(Some(125), true), None);
        }
        assert_eq!(size_of::<Get>(), 32);
        assert_eq!(size_of::<Set>(), 24);
    }
}
