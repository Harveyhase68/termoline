//! Debug builds only: with `TERMOLINE_SHOT=<file.bmp>` the window saves a picture
//! of itself and closes. `TERMOLINE_VIEW` may contain "hex", "send" or "info".

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static REQUESTED: AtomicBool = AtomicBool::new(false);
static SAVED: AtomicBool = AtomicBool::new(false);

pub fn tick(app: &mut crate::app::App, ctx: &egui::Context) {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let Ok(path) = std::env::var("TERMOLINE_SHOT") else { return };
    let start = START.get_or_init(|| {
        app.show_for_screenshot(&std::env::var("TERMOLINE_VIEW").unwrap_or_default());
        Instant::now()
    });
    let wait = std::env::var("TERMOLINE_WAIT").ok().and_then(|s| s.parse().ok()).unwrap_or(8u64);
    if start.elapsed().as_secs() >= wait && !REQUESTED.swap(true, Ordering::SeqCst) {
        let repaint = ctx.clone();
        ctx.request_screenshot(move |image| {
            let _ = std::fs::write(&path, bmp(&image));
            SAVED.store(true, Ordering::SeqCst);
            repaint.request_repaint();
        });
    }
    if SAVED.load(Ordering::SeqCst) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// A 32-bit top-down bitmap.
fn bmp(image: &egui::ColorImage) -> Vec<u8> {
    let [w, h] = image.resolution();
    let mut out = Vec::with_capacity(54 + w * h * 4);
    out.extend_from_slice(b"BM");
    for v in [(54 + w * h * 4) as u32, 0, 54, 40, w as u32, (-(h as i32)) as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, 32, 0]);
    out.resize(54, 0);
    for p in image.pixels() {
        out.extend_from_slice(&[p.b(), p.g(), p.r(), 255]);
    }
    out
}
