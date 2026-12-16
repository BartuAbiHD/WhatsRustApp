//! Decodes cached images off the UI thread.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

use eframe::egui::{self, ColorImage, TextureHandle};

/// Enough for a few screens; the cache is simply cleared when full.
const CAPACITY: usize = 60;
const MAX_SIDE: u32 = 1280;

type Decoded = (PathBuf, Option<ColorImage>);

pub struct Textures {
    loaded: HashMap<PathBuf, Option<TextureHandle>>,
    pending: HashSet<PathBuf>,
    sender: mpsc::Sender<Decoded>,
    receiver: mpsc::Receiver<Decoded>,
}

impl Default for Textures {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            loaded: HashMap::new(),
            pending: HashSet::new(),
            sender,
            receiver,
        }
    }
}

impl Textures {
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((path, image)) = self.receiver.try_recv() {
            if self.loaded.len() >= CAPACITY {
                self.loaded.clear();
            }
            let texture = image.map(|image| {
                ctx.load_texture(path.to_string_lossy(), image, egui::TextureOptions::LINEAR)
            });
            self.pending.remove(&path);
            self.loaded.insert(path, texture);
        }
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// `None` while loading or if the file is not a readable image.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        if let Some(texture) = self.loaded.get(path) {
            return texture.clone();
        }
        if self.pending.insert(path.to_path_buf()) {
            let (sender, path, ctx) = (self.sender.clone(), path.to_path_buf(), ctx.clone());
            std::thread::spawn(move || {
                let image = decode(&path);
                // Fails only when the window is already gone.
                let _ = sender.send((path, image));
                ctx.request_repaint();
            });
        }
        None
    }
}

fn decode(path: &Path) -> Option<ColorImage> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    // Images come from other people: bound what a crafted file can allocate.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    if image.width() > MAX_SIDE || image.height() > MAX_SIDE {
        image = image.thumbnail(MAX_SIDE, MAX_SIDE);
    }
    let rgba = image.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
