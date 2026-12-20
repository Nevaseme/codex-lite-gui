// Codex Lite Direct3D regression. Use a hidden HWND and actual GPU readback.
use super::{DirectXRenderer, DirectXDevices, path_axis};
use anyhow::Result;
use gpui::{ContentMask, Bounds, DevicePixels, Path, Scene, ScaledPixels, WindowBackgroundAppearance,
    linear_gradient, linear_color_stop, point, px, rgba, size};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::w;

struct Hidden(HWND);
impl Drop for Hidden {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.0); }
    }
}

fn curve(x: f32, y: f32, scale: f32, cut: bool) -> Path<ScaledPixels> {
    let p = |a, b| point(px(x + a), px(y + b));
    let mut path = Path::new(p(0., 0.));
    path.line_to(p(28., 3.));
    path.curve_to(p(14., 27.), p(39., 16.));
    path.line_to(p(0., 0.));
    path.content_mask = ContentMask {
        bounds: Bounds::new(p(if cut { 7. } else { -1. }, -2.), size(px(42.), px(34.))),
    };
    path.color = linear_gradient(
        40.,
        linear_color_stop(rgba(0x0088ffab), 0.),
        linear_color_stop(rgba(0xff1144ff), 1.),
    );
    path.scale(scale)
}

#[test]
fn path_rectangles_contain_each_visible_pixel() {
    for limit in [1, 2, 31, 32, 33, 511, 2220, 16384] {
        for first in [-125.9, -0.7, 0., 1.3, 19.5, 70.5, 512.4, 15625.5] {
            for last in [first, first + 1., first + 47.4, 16384.] {
                let (origin, size) = path_axis(first, last, limit);
                assert_eq!(origin % 2, 0);
                assert!(size > 0 && size <= limit && origin < limit);
                if last > 0. && first < limit as f32 {
                    assert!(origin as f32 <= first.max(0.));
                    assert!((origin + size) as f32 >= last.min(limit as f32));
                }
            }
        }
    }
}

#[test]
fn path_pixels_match_full_viewport() -> Result<()> {
    let hwnd = Hidden(unsafe {
        CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP,
            0, 0, 48, 48, None, None, None, None)?
    });
    let devices = DirectXDevices::new()?;
    let mut r = DirectXRenderer::new(hwnd.0, &devices, true)?;
    assert!(r.resources.as_ref().unwrap().compact_paths, "Requires D3D11");
    let empty = Scene::default();
    let bg = WindowBackgroundAppearance::Opaque;
    for (w, h, scale) in [(731, 479, 1.), (1111, 693, 1.5), (2220, 1373, 2.)] {
        r.resize(size(DevicePixels(w), DevicePixels(h)))?;
        r.render(&empty, bg)?;
        assert!(r.resources.as_ref().unwrap().paths.is_none());
        for (i, locations) in [
            vec![(303.25, 176.75, false)],
            vec![(-8.5, -5.2, false), (w as f32/scale-12., h as f32/scale-10., true)],
            vec![(20.5, 55.25, false), (35.75, 56.3, true), (89., 200., true)],
            vec![(130.25, 20.3, true), (331.7, 205.6, false)],
        ].into_iter().enumerate() {
            let mut scene = Scene::default();
            for (x,y,cut) in locations {
                scene.insert_primitive(curve(x,y,scale,cut));
            }
            scene.finish();
            let res = r.resources.as_mut().unwrap();
            res.paths = None;
            res.compact_paths = false;
            let reference = r.render_to_image(&scene, bg)?;
            assert!(reference.pixels().any(|v| v.0[0] < 250), "empty reference");
            let res = r.resources.as_mut().unwrap();
            res.paths = None;
            res.compact_paths = true;
            let actual = r.render_to_image(&scene, bg)?;
            let mismatch = reference.as_raw().iter().zip(actual.as_raw()).filter(|(a,b)| a!=b).count();
            let tex = r.resources.as_ref().unwrap().paths.as_ref().unwrap();
            println!("{}x{} case {} scratch {}x{} differing channels {}", w,h,i,tex.width,tex.height,mismatch);
            assert_eq!(mismatch,0);
            if i == 0 {
                assert!(tex.width <= 96 && tex.height <= 96);
            }
        }
        for _ in 0..24 { r.render(&empty, bg)?; }
        assert!(r.resources.as_ref().unwrap().paths.is_none());
    }
    Ok(())
}
