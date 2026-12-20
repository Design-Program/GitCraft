//! `--screenshot <file.png>`: draw ~120 frames, save the window picture, exit.

use eframe::egui;
use std::path::PathBuf;

pub struct Shot {
    path: PathBuf,
    frames: u32,
    requested_at: Option<u32>,
}

impl Shot {
    pub fn new(path: PathBuf) -> Self {
        Shot {
            path,
            frames: 0,
            requested_at: None,
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        self.frames += 1;
        let due = match self.requested_at {
            None => self.frames >= 120,
            Some(at) => self.frames >= at + 90,
        };
        if due {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.requested_at = Some(self.frames);
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(parent) = self.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save_with_format(&self.path, image::ImageFormat::Png);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.frames > 1200 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
