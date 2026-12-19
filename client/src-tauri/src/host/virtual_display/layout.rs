use airhand_proto::handshake::{ExtensionPosition, ExtensionResolution};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExtensionLayout {
    pub size: ExtensionResolution,
    pub position: ExtensionPosition,
}

#[cfg(any(windows, target_os = "macos", test))]
#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[cfg(any(windows, target_os = "macos", test))]
impl ExtensionLayout {
    /// 沿所选边贴住最外侧的一块屏，同侧齐平时优先主屏。不能只取桌面包围盒的左上角：
    /// 错落排列时那样可能和所有屏都不相邻。Windows 用像素，macOS 用点（扩展屏为 1x）。
    pub(super) fn origin(self, local: impl IntoIterator<Item = Bounds>) -> Option<(i32, i32)> {
        use ExtensionPosition::*;
        let edge = local.into_iter().min_by_key(|b| {
            let dist = match self.position {
                Left => i64::from(b.x),
                Right => -(i64::from(b.x) + i64::from(b.width)),
                Above => i64::from(b.y),
                Below => -(i64::from(b.y) + i64::from(b.height)),
            };
            (dist, (b.x, b.y) != (0, 0))
        })?;
        let (x, y) = (i64::from(edge.x), i64::from(edge.y));
        let (x, y) = match self.position {
            Left => (x - i64::from(self.size.width), y),
            Right => (x + i64::from(edge.width), y),
            Above => (x, y - i64::from(self.size.height)),
            Below => (x, y + i64::from(edge.height)),
        };
        Some((x.try_into().ok()?, y.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attaches_to_an_exposed_edge_even_with_offset_or_negative_displays() {
        use ExtensionPosition::*;
        let main = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left = Bounds {
            x: -1600,
            y: -300,
            width: 1600,
            height: 900,
        };
        let size = ExtensionResolution {
            width: 800,
            height: 1200,
        };
        let origin = |position| {
            ExtensionLayout { size, position }
                .origin([left, main])
                .unwrap()
        };
        assert_eq!(origin(Left), (-2400, -300));
        assert_eq!(origin(Above), (-1600, -1500));
        assert_eq!(origin(Right), (1920, 0));
        assert_eq!(origin(Below), (0, 1080));
        let layout = ExtensionLayout {
            size,
            position: Above,
        };
        assert_eq!(
            layout.origin([Bounds { y: 0, ..left }, main]),
            Some((0, -1200))
        );
        assert_eq!(layout.origin([]), None);
    }
}
