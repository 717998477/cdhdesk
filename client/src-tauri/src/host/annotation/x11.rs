//! X Shape 的可见区域只包含笔迹，输入区域始终为空。不依赖合成器或透明窗口支持。
//! 每个窗口独占一条连接，关闭时 X server 一并释放窗口、pixmap 和 GC。
use super::{DisplayInfo, Stroke};
use crate::host::x11::X11;
use anyhow::Result;
use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    CapStyle, ChangeGCAux, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CoordMode,
    CreateGCAux, CreateWindowAux, Gcontext, JoinStyle, Pixmap, Point, Rectangle, StackMode,
    WindowClass,
};

pub(super) struct Window {
    x: X11,
    id: u32,
    bounds: Rectangle,
    image: Pixmap,
    mask: Pixmap,
    ink: Gcontext,
    shape: Gcontext,
}

impl Window {
    pub fn new(d: &DisplayInfo) -> Result<Self> {
        let x = X11::connect()?;
        let c = &x.conn;
        let depth = x.screen().root_depth;
        let (width, height) = (
            i16::try_from(d.width)? as u16,
            i16::try_from(d.height)? as u16,
        );
        let id = c.generate_id()?;
        let image = c.generate_id()?;
        let mask = c.generate_id()?;
        c.create_pixmap(depth, image, x.root(), width, height)?
            .check()?;
        c.create_pixmap(1, mask, x.root(), width, height)?.check()?;
        c.create_window(
            depth,
            id,
            x.root(),
            d.x.try_into()?,
            d.y.try_into()?,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            x.screen().root_visual,
            &CreateWindowAux::new()
                .background_pixmap(image)
                .override_redirect(1u32),
        )?
        .check()?;
        // 不支持 Shape 1.1 就不显示，不能让整个屏幕被拦住。
        c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, id, 0, 0, &[])?
            .check()?;
        let gc = |drawable| -> Result<_> {
            let gc = c.generate_id()?;
            c.create_gc(
                gc,
                drawable,
                &CreateGCAux::new()
                    .cap_style(CapStyle::ROUND)
                    .join_style(JoinStyle::ROUND),
            )?
            .check()?;
            Ok(gc)
        };
        let ink = gc(image)?;
        let shape = gc(mask)?;
        Ok(Self {
            x,
            id,
            bounds: Rectangle {
                x: 0,
                y: 0,
                width,
                height,
            },
            image,
            mask,
            ink,
            shape,
        })
    }

    pub fn paint(&self, strokes: &[&Stroke]) -> Result<()> {
        let c = &self.x.conn;
        c.change_gc(self.shape, &ChangeGCAux::new().foreground(0u32))?;
        c.poly_fill_rectangle(self.mask, self.shape, &[self.bounds])?;
        for s in strokes {
            let points: Vec<_> = s
                .points
                .iter()
                .map(|&[x, y]| Point {
                    x: x as i16,
                    y: y as i16,
                })
                .collect();
            let [border, ink] = s.pens();
            for (target, gc, (width, color)) in [
                (self.mask, self.shape, (border.0, 1)),
                (self.image, self.ink, border),
                (self.image, self.ink, ink),
            ] {
                c.change_gc(
                    gc,
                    &ChangeGCAux::new()
                        .foreground(color)
                        .line_width(width as u32),
                )?;
                c.poly_line(CoordMode::ORIGIN, target, gc, &points)?;
            }
        }
        c.shape_mask(SO::SET, SK::BOUNDING, self.id, 0, 0, self.mask)?
            .check()?;
        c.clear_area(false, self.id, 0, 0, 0, 0)?;
        c.configure_window(
            self.id,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?;
        c.map_window(self.id)?.check()?;
        Ok(())
    }
}
