//! An offscreen 32-bit premultiplied bitmap with a Direct2D DC render
//! target: what the layered companion window shows (UpdateLayeredWindow)
//! and what the tray icon is drawn into.

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, ID2D1DCRenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateBitmap, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO, ULW_ALPHA, UpdateLayeredWindow};
use windows::core::Interface;

use super::render::Renderer;
use crate::ui::draw::Scene;
use crate::ui::theme::Palette;

pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    rt: ID2D1DCRenderTarget,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
}

impl Surface {
    /// `width` x `height` DIPs at `scale` (1.0 = 96 DPI).
    pub fn new(r: &Renderer, width: f32, height: f32, scale: f32) -> windows::core::Result<Surface> {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let (w, h) = (
            (width * scale).ceil().max(1.0) as i32,
            (height * scale).ceil().max(1.0) as i32,
        );
        // SAFETY: GDI objects owned by the Surface and freed on error or in Drop.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bitmap.into());
            let rt = match r.factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            }) {
                Ok(rt) => rt,
                Err(e) => {
                    SelectObject(dc, old);
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            if let Err(e) = rt.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
            ) {
                drop(rt);
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                return Err(e);
            }
            Ok(Surface {
                dc,
                bitmap,
                old,
                rt,
                width: w,
                height: h,
                scale,
            })
        }
    }

    /// Clear to transparent and draw `scene`.
    pub fn paint(&self, r: &Renderer, scene: &Scene, p: &Palette) -> windows::core::Result<()> {
        // SAFETY: drawing on the bound target.
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F::default()));
            let base = self.rt.cast()?;
            let drawn = r.draw(&base, scene, p);
            self.rt.EndDraw(None, None)?;
            drawn
        }
    }

    /// Show the bitmap as `hwnd`'s content at (x, y), in physical pixels.
    pub fn present(&self, hwnd: HWND, x: i32, y: i32) -> windows::core::Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the window is layered; the DC holds the bitmap.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y }),
                Some(&SIZE {
                    cx: self.width,
                    cy: self.height,
                }),
                Some(self.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    /// The bitmap as an icon (its alpha is the mask).
    pub fn icon(&self) -> windows::core::Result<HICON> {
        // SAFETY: the icon copies both bitmaps; the mask is freed here.
        unsafe {
            let mask = CreateBitmap(self.width, self.height, 1, 1, None);
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: self.bitmap,
            });
            let _ = DeleteObject(mask.into());
            icon
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: undo what new() did.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::{Op, Rect};
    use crate::ui::theme::Rgba;
    use windows::Win32::Graphics::Gdi::{BITMAP, GdiFlush, GetObjectW};

    /// Reads only the test's private offscreen DIB.
    fn bgra(surface: &Surface, x: f32, y: f32) -> [u8; 4] {
        let x = (x * surface.scale) as i32;
        let y = (y * surface.scale) as i32;
        assert!((0..surface.width).contains(&x) && (0..surface.height).contains(&y));
        let mut info = BITMAP::default();
        // SAFETY: paint finished, the surface owns a top-down 32-bit DIB
        // throughout the read and the pixel is within its allocated bounds.
        unsafe {
            GdiFlush().ok().unwrap();
            let bytes = size_of::<BITMAP>() as i32;
            assert_eq!(
                GetObjectW(surface.bitmap.into(), bytes, Some((&raw mut info).cast())),
                bytes
            );
            assert!(!info.bmBits.is_null());
            let offset = (info.bmWidthBytes * y + 4 * x) as usize;
            info.bmBits.cast::<u8>().add(offset).cast::<[u8; 4]>().read()
        }
    }

    #[test]
    fn group_opacity_and_translation_are_scoped_at_each_dpi() {
        let renderer = Renderer::new().unwrap();
        let palette = Palette::light();
        let mut scene = Scene::default();
        scene.push(Op::Layer {
            shift_x: 20.0,
            opacity: 0.5,
        });
        scene.push(Op::Clip(Some(Rect::new(0.0, 0.0, 10.0, 10.0))));
        // Overlapping opaque fills must fade once as a single group.
        for _ in 0..2 {
            scene.fill(Rect::new(0.0, 0.0, 16.0, 16.0), 0.0, Rgba::WHITE);
        }
        scene.push(Op::Clip(None));
        scene.push(Op::EndLayer);
        scene.drop_mark(0.0, 16.0, 16.0);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let surface = Surface::new(&renderer, 40.0, 32.0, scale).unwrap();
            surface.paint(&renderer, &scene, &palette).unwrap();
            assert_eq!(bgra(&surface, 5.0, 5.0), [0; 4]);
            assert!((126..=129).contains(&bgra(&surface, 25.0, 5.0)[3]));
            assert_eq!(bgra(&surface, 33.0, 5.0), [0; 4]);
            assert_eq!(bgra(&surface, 9.0, 25.0)[3], 255);
        }
    }

    #[test]
    fn tray_activity_dot_is_drawn_only_while_active() {
        let renderer = Renderer::new().unwrap();
        let surface = Surface::new(&renderer, 18.0, 18.0, 2.0).unwrap();
        for running in [true, false] {
            let mut scene = Scene::default();
            scene.push(Op::StatusIcon {
                size: 18.0,
                ink: Rgba::BLACK,
                running,
            });
            surface.paint(&renderer, &scene, &Palette::light()).unwrap();
            let dot = bgra(&surface, 15.0, 15.0);
            if running {
                assert_eq!(&dot[2..], &[255, 255]);
                assert!(dot[0].abs_diff(51) <= 1 && dot[1].abs_diff(98) <= 1);
            } else {
                assert_eq!(dot, [0; 4]);
            }
        }
    }
}
