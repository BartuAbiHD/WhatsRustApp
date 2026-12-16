//! Message history (virtualised).

use crate::i18n::t;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use eframe::egui::{self, Align2, Color32, FontId, Galley, Pos2, Rect, Sense, Vec2};

use crate::{
    app::UiAction,
    audio::Playback,
    media,
    model::{Chat, Kind, Message, Status, is_group},
    ui::{short_time, textures::Textures},
};

const PADDING: f32 = 8.0;
const GAP: f32 = 4.0;
const META_HEIGHT: f32 = 16.0;
const NAME_HEIGHT: f32 = 18.0;
const QUOTE_HEIGHT: f32 = 40.0;
const REACTIONS_HEIGHT: f32 = 22.0;
const FILE_SIZE: Vec2 = Vec2::new(260.0, 46.0);
const AUDIO_SIZE: Vec2 = Vec2::new(320.0, 56.0);
/// Room beside a bubble for the quick forward button.
const SIDE_BUTTON: f32 = 40.0;
const IMAGE_SIZE: Vec2 = Vec2::new(280.0, 220.0);
const STICKER_SIZE: Vec2 = Vec2::new(150.0, 150.0);
/// Offered in the message menu.
const QUICK_REACTIONS: [&str; 6] = ["👍", "❤", "😂", "😮", "😢", "🙏"];
/// The server refuses later changes.
const EDIT_WINDOW: i64 = 15 * 60;
const REVOKE_WINDOW: i64 = 48 * 60 * 60;

/// Cached row heights, so only visible rows are laid out each frame.
#[derive(Default)]
pub struct ConversationView {
    chat: String,
    width: f32,
    heights: HashMap<String, (u64, f32)>,
    /// Message to bring into view once it is loaded.
    pub jump_to: Option<String>,
}

/// What a row needs besides the message itself.
pub struct Media<'a> {
    pub dir: &'a Path,
    pub textures: &'a mut Textures,
    pub downloading: &'a HashSet<String>,
    pub failed: &'a HashSet<String>,
    pub playback: Option<Playback>,
}

fn caption(message: &Message) -> &str {
    if message.deleted {
        t("This message was deleted")
    } else {
        &message.text
    }
}

fn media_size(message: &Message) -> Option<Vec2> {
    match message.attachment.kind {
        Kind::Text => None,
        Kind::Image => Some(IMAGE_SIZE),
        Kind::Sticker => Some(STICKER_SIZE),
        Kind::Audio | Kind::Voice => Some(AUDIO_SIZE),
        _ => Some(FILE_SIZE),
    }
}

impl ConversationView {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        chat: &Chat,
        messages: &[Message],
        media: &mut Media<'_>,
        actions: &mut Vec<UiAction>,
    ) {
        let width = ui.available_width();
        if self.chat != chat.id || (self.width - width).abs() > 1.0 {
            self.chat.clone_from(&chat.id);
            self.width = width;
            self.heights.clear();
        }
        let group = is_group(&chat.id);
        let max_text = (width * 0.7).max(IMAGE_SIZE.x);
        let mut tops = Vec::with_capacity(messages.len());
        let mut total = 0.0;
        for message in messages {
            tops.push(total);
            // Everything that can change a row's height after it was first measured.
            let signature = (message.text.len() as u64) << 3
                | u64::from(message.deleted)
                | u64::from(!message.reactions.is_empty()) << 1
                | u64::from(message.edited) << 2;
            let height = match self.heights.get(&message.id) {
                Some((known, height)) if *known == signature => *height,
                _ => {
                    let height = measure(ui, message, group, max_text).1.y + GAP;
                    self.heights.insert(message.id.clone(), (signature, height));
                    height
                }
            };
            total += height;
        }

        let mut area = egui::ScrollArea::vertical()
            .id_salt(&chat.id)
            .auto_shrink(false)
            .stick_to_bottom(true);
        let target = self
            .jump_to
            .as_ref()
            .and_then(|id| messages.iter().position(|m| m.id == *id));
        if let Some(index) = target {
            self.jump_to = None;
            area = area.vertical_scroll_offset((tops[index] - 40.0).max(0.0));
        }
        area.show_viewport(ui, |ui, viewport| {
            ui.set_height(total);
            let origin = ui.min_rect().min;
            let first = tops
                .partition_point(|top| *top <= viewport.min.y)
                .saturating_sub(1);
            for (message, top) in messages.iter().zip(&tops).skip(first) {
                if *top > viewport.max.y {
                    break;
                }
                let row = Row {
                    message,
                    group,
                    at: Pos2::new(origin.x, origin.y + top),
                    width,
                    max_text,
                };
                bubble(ui, &row, media, actions);
            }
        });
    }
}

struct Row<'a> {
    message: &'a Message,
    group: bool,
    at: Pos2,
    width: f32,
    max_text: f32,
}

/// The laid out text and the size of the whole bubble.
fn measure(ui: &egui::Ui, message: &Message, group: bool, max_text: f32) -> (Arc<Galley>, Vec2) {
    let color = if message.deleted {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().strong_text_color()
    };
    let text = ui.painter().layout(
        caption(message).to_owned(),
        FontId::proportional(14.0),
        color,
        max_text,
    );
    let named = group && !message.from_me;
    let mut size = Vec2::new(
        text.size().x.max(if named { 160.0 } else { 100.0 }),
        META_HEIGHT,
    );
    if !caption(message).is_empty() {
        size.y += text.size().y;
    }
    if named {
        size.y += NAME_HEIGHT;
    }
    if message.quote.is_some() {
        size.x = size.x.max(220.0);
        size.y += QUOTE_HEIGHT;
    }
    if let Some(media) = media_size(message) {
        size.x = size.x.max(media.x);
        size.y += media.y + 4.0;
    }
    if !message.reactions.is_empty() {
        size.y += REACTIONS_HEIGHT;
    }
    (text, size + Vec2::splat(2.0 * PADDING))
}

fn bubble(ui: &mut egui::Ui, row: &Row<'_>, media: &mut Media<'_>, actions: &mut Vec<UiAction>) {
    let message = row.message;
    let (text, size) = measure(ui, message, row.group, row.max_text);
    let left = if message.from_me {
        row.at.x + row.width - size.x - 14.0
    } else {
        row.at.x + 2.0
    };
    let rect = Rect::from_min_size(Pos2::new(left, row.at.y), size);
    let mut response = ui.interact(rect, ui.scope_id().with(&message.id), Sense::click());

    let fill = match (message.from_me, ui.visuals().dark_mode) {
        (true, true) => Color32::from_rgb(0, 92, 75),
        (true, false) => Color32::from_rgb(217, 253, 211),
        (false, true) => Color32::from_rgb(45, 52, 56),
        (false, false) => Color32::from_rgb(235, 237, 239),
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let inner = rect.shrink(PADDING);
    let painter = ui
        .painter()
        .with_clip_rect(inner.expand(2.0).intersect(ui.clip_rect()));
    let mut cursor = inner.min;
    if row.group && !message.from_me {
        painter.text(
            cursor,
            Align2::LEFT_TOP,
            &message.sender_name,
            FontId::proportional(13.0),
            sender_color(&message.sender, ui.visuals().dark_mode),
        );
        cursor.y += NAME_HEIGHT;
    }
    if let Some(quote) = &message.quote {
        let area = Rect::from_min_size(cursor, Vec2::new(inner.width(), QUOTE_HEIGHT - 4.0));
        painter.rect_filled(area, 4.0, Color32::from_black_alpha(40));
        let clip = painter.with_clip_rect(area.intersect(painter.clip_rect()));
        clip.text(
            area.min + Vec2::new(6.0, 2.0),
            Align2::LEFT_TOP,
            &quote.author,
            FontId::proportional(12.0),
            ui.visuals().hyperlink_color,
        );
        clip.text(
            area.min + Vec2::new(6.0, 18.0),
            Align2::LEFT_TOP,
            quote.text.lines().next().unwrap_or_default(),
            FontId::proportional(12.0),
            ui.visuals().weak_text_color(),
        );
        cursor.y += QUOTE_HEIGHT;
    }
    if let Some(area) = media_size(message) {
        let area = Rect::from_min_size(cursor, area);
        response |= if matches!(message.attachment.kind, Kind::Audio | Kind::Voice) {
            audio_row(ui, message, area, media, actions)
        } else {
            attachment(ui, message, area, media, actions)
        };
        cursor.y += area.height() + 4.0;
    }
    if !caption(message).is_empty() {
        let height = text.size().y;
        painter.galley(cursor, text, ui.visuals().strong_text_color());
        cursor.y += height;
    }
    if !message.reactions.is_empty() {
        let summary: Vec<String> = message
            .reactions
            .iter()
            .map(|(emoji, count)| match count {
                1 => emoji.clone(),
                n => format!("{emoji} {n}"),
            })
            .collect();
        painter.text(
            cursor + Vec2::new(0.0, 3.0),
            Align2::LEFT_TOP,
            summary.join("  "),
            FontId::proportional(14.0),
            ui.visuals().strong_text_color(),
        );
    }

    let mut meta = short_time(message.timestamp);
    if message.edited && !message.deleted {
        meta = format!("{} · {meta}", t("edited"));
    }
    if message.from_me && !message.deleted {
        let mark = match message.status {
            Status::Failed => format!(" · {}", t("not sent")),
            Status::Pending => format!(" · {}", t("sending")),
            Status::Sent => " ✓".to_owned(),
            Status::Delivered | Status::Read => " ✓✓".to_owned(),
        };
        meta.push_str(&mark);
    }
    let meta_label = meta.clone();
    // Read receipts are coloured, like the two blue ticks.
    let meta_color = if message.from_me && message.status == Status::Read {
        Color32::from_rgb(52, 140, 235)
    } else {
        ui.visuals().weak_text_color()
    };
    ui.painter().text(
        inner.max,
        Align2::RIGHT_BOTTOM,
        meta,
        FontId::proportional(11.0),
        meta_color,
    );
    response.widget_info(|| {
        let who = if message.from_me {
            t("You")
        } else {
            &message.sender_name
        };
        let body = if caption(message).is_empty() {
            message.attachment.kind.label()
        } else {
            caption(message)
        };
        let label = format!("{who}: {body}. {meta_label}");
        egui::WidgetInfo::labeled(egui::Role::Label, true, label)
    });
    let on_server = !matches!(message.status, Status::Pending | Status::Failed);
    if message.attachment.kind != Kind::Text && !message.deleted && on_server {
        let x = if message.from_me {
            rect.left() - SIDE_BUTTON / 2.0
        } else {
            rect.right() + SIDE_BUTTON / 2.0
        };
        forward_button(ui, message, Pos2::new(x, rect.center().y), rect, actions);
    }
    response.context_menu(|ui| menu(ui, message, media.dir, actions));
}

fn sender_color(sender: &str, dark: bool) -> Color32 {
    const PALETTE: [(u8, u8, u8); 6] = [
        (37, 211, 102),
        (83, 189, 235),
        (255, 138, 101),
        (186, 104, 200),
        (255, 193, 7),
        (240, 98, 146),
    ];
    let index = sender.bytes().map(usize::from).sum::<usize>() % PALETTE.len();
    let (r, g, b) = PALETTE[index];
    let color = Color32::from_rgb(r, g, b);
    // Darkened on light bubbles to stay readable.
    if dark {
        color
    } else {
        color.lerp_to_gamma(Color32::BLACK, 0.35)
    }
}

/// Appears while the pointer is over the message or the button itself.
fn forward_button(
    ui: &mut egui::Ui,
    message: &Message,
    center: Pos2,
    bubble: Rect,
    actions: &mut Vec<UiAction>,
) {
    let area = Rect::from_center_size(center, Vec2::splat(30.0));
    let id = ui.scope_id().with(("forward", &message.id));
    let response = ui
        .interact(area, id, Sense::click())
        .on_hover_text(t("Forward…"));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Forward…")));
    if !ui.rect_contains_pointer(bubble.union(area)) && !response.has_focus() {
        return;
    }
    let fill = if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    ui.painter().circle_filled(center, 15.0, fill);
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        "↪",
        FontId::proportional(18.0),
        ui.visuals().strong_text_color(),
    );
    if response.clicked() {
        actions.push(UiAction::Forward(message.id.clone()));
    }
}

fn clock(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Play button, seek bar and length of a recording.
fn audio_row(
    ui: &mut egui::Ui,
    message: &Message,
    area: Rect,
    media: &mut Media<'_>,
    actions: &mut Vec<UiAction>,
) -> egui::Response {
    let attachment = &message.attachment;
    let ready = media::cache_path(media.dir, &message.chat, &message.id, attachment).exists();
    let playback = media.playback.as_ref().filter(|p| p.id == message.id);
    let playing = playback.is_some_and(|p| p.playing);
    let strong = ui.visuals().strong_text_color();
    let weak = ui.visuals().weak_text_color();

    let button = Rect::from_min_size(area.min + Vec2::new(0.0, 8.0), Vec2::splat(32.0));
    let id = ui.scope_id().with(("play", &message.id));
    let response = ui.interact(button, id, Sense::click());
    let name = if playing { t("Pause") } else { t("Play") };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let painter = ui.painter();
    let center = button.center();
    if media.downloading.contains(&message.id) {
        egui::Spinner::new().paint_at(ui, button.shrink(6.0));
    } else if playing {
        for offset in [-5.0, 5.0] {
            let bar = Rect::from_center_size(center + Vec2::new(offset, 0.0), Vec2::new(5.0, 18.0));
            painter.rect_filled(bar, 1.0, strong);
        }
    } else {
        let points =
            [(-6.0, -10.0), (10.0, 0.0), (-6.0, 10.0)].map(|(x, y)| center + Vec2::new(x, y));
        painter.add(egui::Shape::convex_polygon(
            points.to_vec(),
            strong,
            egui::Stroke::NONE,
        ));
    }
    if response.clicked() {
        actions.push(UiAction::PlayAudio(message.id.clone()));
    }

    let track = Rect::from_min_max(
        Pos2::new(button.right() + 10.0, area.top() + 14.0),
        Pos2::new(area.right() - 54.0, area.top() + 34.0),
    );
    let fraction = playback.map_or(0.0, |p| {
        p.position.as_secs_f32() / p.duration.as_secs_f32().max(0.001)
    });
    let id = ui.scope_id().with(("seek", &message.id));
    let seek = ui.interact(track, id, Sense::click_and_drag());
    if ready
        && (seek.clicked() || seek.dragged())
        && let Some(pointer) = seek.interact_pointer_pos()
    {
        let target = (pointer.x - track.left()) / track.width();
        actions.push(UiAction::SeekAudio(message.id.clone(), target));
    }
    let y = track.center().y;
    let knob = track.left() + track.width() * fraction.clamp(0.0, 1.0);
    let accent = Color32::from_rgb(83, 189, 235);
    let painter = ui.painter();
    painter.hline(track.x_range(), y, egui::Stroke::new(3.0, weak));
    painter.hline(track.left()..=knob, y, egui::Stroke::new(3.0, accent));
    painter.circle_filled(Pos2::new(knob, y), 6.0, accent);

    let length = match playback {
        Some(p) if p.playing || !p.position.is_zero() => clock(p.position),
        Some(p) => clock(p.duration),
        None => attachment.detail.clone(),
    };
    painter.text(
        Pos2::new(track.left(), area.bottom()),
        Align2::LEFT_BOTTOM,
        if media.failed.contains(&message.id) {
            t("failed, click to retry").to_owned()
        } else {
            length
        },
        FontId::proportional(11.0),
        weak,
    );
    // Voice messages get a microphone, audio files headphones.
    let badge = Pos2::new(area.right() - 24.0, area.center().y);
    painter.circle_filled(badge, 22.0, Color32::from_rgb(255, 184, 56));
    let icon = if attachment.kind == Kind::Voice {
        "🎤"
    } else {
        "🎧"
    };
    painter.text(
        badge,
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(22.0),
        Color32::WHITE,
    );
    response
}

/// Draws the attachment area and returns its click response.
fn attachment(
    ui: &mut egui::Ui,
    message: &Message,
    area: Rect,
    media: &mut Media<'_>,
    actions: &mut Vec<UiAction>,
) -> egui::Response {
    let attachment = &message.attachment;
    let path = media::cache_path(media.dir, &message.chat, &message.id, attachment);
    let id = ui.scope_id().with(("media", &message.id));
    let response = ui.interact(area, id, Sense::click());
    let ready = path.exists();
    let pictured = matches!(attachment.kind, Kind::Image | Kind::Sticker);
    let failed = media.failed.contains(&message.id);
    let downloading = media.downloading.contains(&message.id);
    if pictured && !ready && !failed && !downloading {
        // Photos and stickers load by themselves when scrolled into view.
        actions.push(UiAction::Download(message.id.clone()));
    }
    if pictured
        && ready
        && let Some(texture) = media.textures.get(ui.ctx(), &path)
    {
        let scale = (area.width() / texture.resolution_vec2().x)
            .min(area.height() / texture.resolution_vec2().y);
        let shown = Rect::from_center_size(area.center(), texture.resolution_vec2() * scale);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(texture.id(), shown, uv, Color32::WHITE);
        if response.clicked() {
            actions.push(UiAction::View(message.id.clone()));
        }
        return response;
    }

    ui.painter()
        .rect_filled(area, 6.0, Color32::from_black_alpha(40));
    let state = if downloading {
        t("downloading…")
    } else if failed {
        t("failed, click to retry")
    } else if ready && media::can_open(attachment) {
        t("click to open")
    } else if ready {
        t("click to save")
    } else if pictured {
        t("loading…")
    } else {
        t("click to download")
    };
    let title = match attachment.kind {
        Kind::Document if !attachment.detail.is_empty() => {
            media::safe_file_name(&attachment.detail)
        }
        kind if attachment.detail.is_empty() => kind.label().to_owned(),
        kind => format!("{} ({})", kind.label(), attachment.detail),
    };
    let painter = ui
        .painter()
        .with_clip_rect(area.shrink(4.0).intersect(ui.clip_rect()));
    painter.text(
        area.center() - Vec2::new(0.0, 8.0),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(13.0),
        ui.visuals().strong_text_color(),
    );
    painter.text(
        area.center() + Vec2::new(0.0, 10.0),
        Align2::CENTER_CENTER,
        state,
        FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );
    if response.clicked() && !downloading {
        let id = message.id.clone();
        actions.push(if !ready {
            UiAction::Download(id)
        } else if media::can_open(attachment) {
            UiAction::OpenFile(id)
        } else {
            UiAction::SaveAs(id)
        });
    }
    response
}

fn menu(ui: &mut egui::Ui, message: &Message, media_dir: &Path, actions: &mut Vec<UiAction>) {
    let id = || message.id.clone();
    let age = chrono::Utc::now().timestamp() - message.timestamp;
    // Messages still being sent have no server id to act on.
    let on_server = !matches!(message.status, Status::Pending | Status::Failed);
    let mut pick = |ui: &mut egui::Ui, label: &str, action: UiAction| {
        if ui.button(label).clicked() {
            actions.push(action);
            ui.close();
        }
    };
    if !message.deleted && on_server {
        ui.horizontal(|ui| {
            for emoji in QUICK_REACTIONS {
                pick(ui, emoji, UiAction::React(id(), emoji.to_owned()));
            }
        });
        pick(
            ui,
            t("Remove my reaction"),
            UiAction::React(id(), String::new()),
        );
        ui.separator();
        pick(ui, t("Reply"), UiAction::Reply(id()));
        pick(ui, t("Forward…"), UiAction::Forward(id()));
    }
    if !message.text.is_empty() && !message.deleted && ui.button(t("Copy text")).clicked() {
        ui.ctx().copy_text(message.text.clone());
        ui.close();
    }
    let attachment = &message.attachment;
    if attachment.kind != Kind::Text
        && media::cache_path(media_dir, &message.chat, &message.id, attachment).exists()
    {
        pick(ui, t("Save as…"), UiAction::SaveAs(id()));
    }
    if message.from_me && on_server && !message.deleted {
        if attachment.kind == Kind::Text && age < EDIT_WINDOW {
            pick(ui, t("Edit"), UiAction::Edit(id()));
        }
        if age < REVOKE_WINDOW {
            pick(ui, t("Delete for everyone"), UiAction::Revoke(id()));
        }
    }
    pick(ui, t("Delete for me"), UiAction::DeleteLocal(id()));
}
