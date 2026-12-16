//! Window, state and the glue between the UI and the protocol worker.

use crate::i18n::t;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, TryLockError, mpsc},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use eframe::egui;

use crate::{
    audio::AudioPlayer,
    crypto::Cipher,
    demo,
    desktop::{self, Request, Requests, Tray},
    media,
    model::{Chat, GroupInfo, Hit, Kind, ME, Message, Quote, Status, is_group},
    paths::Paths,
    settings::{Settings, Theme},
    store::Store,
    ui::{
        self, chat_list,
        composer::{self, Composer, Mode},
        conversation::{ConversationView, Media},
        group_panel, login, settings_window,
        textures::Textures,
    },
    wa::{self, Command, GroupAction, SharedStore, Target, Update},
};

#[derive(PartialEq)]
pub enum Link {
    Connecting,
    Pairing,
    Online,
    Offline,
}

pub enum UiAction {
    Open(String),
    /// Send or save the composer's text.
    Send,
    PairWithPhone(String),
    CancelCompose,
    PickFile,
    PasteImage,
    // The remaining actions refer to a message of the open chat by id.
    Download(String),
    View(String),
    OpenFile(String),
    SaveAs(String),
    React(String, String),
    Reply(String),
    Edit(String),
    Forward(String),
    Revoke(String),
    DeleteLocal(String),
    Search,
    OpenHit(String, String),
    Pin(String, bool),
    Archive(String, bool),
    Mute(String, i64),
    ToggleGroupPanel,
    Group(GroupAction),
    /// A group change that is asked about first.
    ConfirmGroup(GroupAction),
    Settings,
    PlayAudio(String),
    /// Message id and position as a fraction of the length.
    SeekAudio(String, f32),
}

/// A file waiting for the user to confirm sending.
struct Attach {
    name: String,
    data: Vec<u8>,
    caption: String,
}

/// Modal windows; at most one is open.
enum Dialog {
    Logout,
    Attach(Attach),
    View(String),
    Forward(String),
    Revoke(String),
    DeleteLocal(String),
    Group(String, GroupAction),
    /// Holds the size of the media cache.
    Settings(u64),
    ClearMedia,
}

/// How long a "typing" notice stays without being renewed.
const TYPING_EXPIRY: Duration = Duration::from_secs(12);
/// How often we renew our own.
const TYPING_REPEAT: Duration = Duration::from_secs(8);

/// State that only matters while connected to a real account.
#[derive(Default)]
struct Desktop {
    tray: Option<Tray>,
    requests: Option<mpsc::Receiver<Request>>,
    sender: Option<Requests>,
    hidden: bool,
    quitting: bool,
}

fn apply_settings(ctx: &egui::Context, settings: &Settings) {
    crate::i18n::set_turkish(settings.turkish);
    ctx.set_theme(match settings.theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
    ctx.set_zoom_factor(settings.scale);
}

/// Total size of the files directly inside `dir`.
fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// One line describing a message, for reply banners and quotes.
fn preview(message: &Message) -> String {
    match message.text.lines().next() {
        Some(line) => line.chars().take(200).collect(),
        None => message.attachment.kind.label().to_owned(),
    }
}

/// Cancel and confirm buttons. Returns `true` when confirmed; both close the dialog.
fn confirm(ui: &mut egui::Ui, label: &str, keep: &mut bool) -> bool {
    ui.horizontal(|ui| {
        if ui.button(t("Cancel")).clicked() {
            *keep = false;
        }
        let confirmed = ui.button(label).clicked();
        if confirmed {
            *keep = false;
        }
        confirmed
    })
    .inner
}

struct App {
    context: egui::Context,
    store: SharedStore,
    worker: Option<wa::Handle>,
    updates: mpsc::Receiver<Update>,
    link: Link,
    login: login::State,
    chats: Vec<Chat>,
    open: Option<String>,
    messages: Vec<Message>,
    conversation: ConversationView,
    composer: Composer,
    error: Option<String>,
    dialog: Option<Dialog>,
    media_dir: PathBuf,
    textures: Textures,
    downloading: HashSet<String>,
    failed: HashSet<String>,
    stale: bool,
    next_local_id: u64,
    screenshot: Option<PathBuf>,
    frames: u32,
    desktop: Desktop,
    list: chat_list::State,
    search: Option<mpsc::Receiver<(String, Vec<Hit>)>>,
    group: Option<GroupInfo>,
    group_panel: group_panel::State,
    group_open: bool,
    /// Chat id to `(who, since)`.
    typing: HashMap<String, (String, Instant)>,
    /// Chat id to `(online, last seen)`.
    presence: HashMap<String, (bool, Option<i64>)>,
    typing_sent: Option<(String, Instant)>,
    available: bool,
    settings: Settings,
    audio: AudioPlayer,
    /// A recording to play as soon as its download finishes.
    play_next: Option<String>,
    /// Downloaded and waiting to start on this frame.
    pending_play: Option<String>,
    /// `None` in the demo, which changes nothing on disk.
    settings_file: Option<PathBuf>,
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut demo_mode = false;
    let mut screenshot = None;
    let (mut english, mut light) = (false, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo_mode = true,
            "--english" => english = true,
            "--light" => light = true,
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            other => bail!("unknown argument: {other}"),
        }
    }
    if screenshot.is_some() && !demo_mode {
        bail!("--screenshot is only available with --demo");
    }
    // Two clients sharing one session would keep disconnecting each other.
    if !demo_mode && !desktop::claim_single_instance() {
        // The running window has been asked to come forward.
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "WhatsRustApp",
        options,
        Box::new(move |cc| {
            ui::setup(&cc.egui_ctx);
            let mut app = App::new(cc.egui_ctx.clone(), demo_mode, screenshot)?;
            if demo_mode && (english || light) {
                let mut settings = app.settings.clone();
                settings.turkish &= !english;
                if light {
                    settings.theme = Theme::Light;
                }
                app.change_settings(&cc.egui_ctx, settings);
            }
            if !demo_mode {
                app.start_desktop(cc.egui_ctx.clone())?;
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

impl App {
    fn new(ctx: egui::Context, demo_mode: bool, screenshot: Option<PathBuf>) -> Result<Self> {
        let (sender, updates) = mpsc::channel();
        let (settings, settings_file) = if demo_mode {
            (Settings::default(), None)
        } else {
            let file = Paths::new()?.settings;
            (Settings::load(&file), Some(file))
        };
        // Before the store is read: it produces translated names.
        crate::i18n::set_turkish(settings.turkish);
        let (store, worker, link, media_dir) = if demo_mode {
            let media_dir = std::env::temp_dir().join("WhatsRustApp-demo");
            let store = Arc::new(Mutex::new(demo::store(&media_dir)?));
            (store, None, Link::Online, media_dir)
        } else {
            let paths = Paths::new()?;
            let store = Store::open(&paths.messages_db, Cipher::open(&paths.key)?)?;
            store.fail_pending()?;
            let store = Arc::new(Mutex::new(store));
            let media_dir = paths.media.clone();
            let wake = ctx.clone();
            let worker = wa::start(paths, store.clone(), move |update| {
                let _ = sender.send(update);
                wake.request_repaint();
            });
            (store, Some(worker), Link::Connecting, media_dir)
        };
        let mut app = Self {
            context: ctx.clone(),
            store,
            worker,
            updates,
            link,
            login: login::State::default(),
            chats: Vec::new(),
            open: None,
            messages: Vec::new(),
            conversation: ConversationView::default(),
            composer: Composer::default(),
            error: None,
            dialog: None,
            media_dir,
            textures: Textures::default(),
            downloading: HashSet::new(),
            failed: HashSet::new(),
            stale: true,
            next_local_id: chrono::Utc::now().timestamp_millis() as u64,
            screenshot,
            frames: 0,
            desktop: Desktop::default(),
            list: chat_list::State::default(),
            search: None,
            group: None,
            group_panel: group_panel::State::default(),
            group_open: false,
            typing: HashMap::new(),
            presence: HashMap::new(),
            typing_sent: None,
            available: false,
            settings,
            audio: AudioPlayer::new(),
            play_next: None,
            pending_play: None,
            settings_file,
        };
        apply_settings(&ctx, &app.settings);
        if demo_mode {
            app.reload();
            app.open = app
                .chats
                .iter()
                .find(|c| is_group(&c.id))
                .map(|c| c.id.clone());
            app.group = app.open.as_deref().map(demo::group);
            app.group_open = true;
            app.stale = true;
        }
        Ok(app)
    }

    fn start_desktop(&mut self, ctx: egui::Context) -> Result<()> {
        let (requests, receiver) = Requests::new(ctx);
        desktop::watch_for_launches(requests.clone());
        desktop::register_notifications();
        match Tray::new(requests.clone(), self.settings.hide_previews) {
            Ok(tray) => self.desktop.tray = Some(tray),
            // Without an icon the close button simply quits.
            Err(error) => log::error!("no tray icon: {error:#}"),
        }
        self.desktop.requests = Some(receiver);
        self.desktop.sender = Some(requests);
        Ok(())
    }

    fn receive(&mut self) {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Qr(code) => {
                    self.link = Link::Pairing;
                    self.login.qr = Some(code);
                }
                Update::PairCode(code) => self.login.pair_code = Some(code),
                Update::Connected => {
                    self.link = Link::Online;
                    self.available = false;
                    self.watch_open_chat();
                    self.login = login::State::default();
                }
                Update::Disconnected if self.link != Link::Pairing => self.link = Link::Offline,
                Update::Disconnected => {}
                Update::LoggedOut => {
                    self.audio.stop();
                    self.link = Link::Connecting;
                    self.open = None;
                    self.composer = Composer::default();
                    self.dialog = None;
                    self.group = None;
                    self.group_open = false;
                    self.list = chat_list::State::default();
                    self.typing.clear();
                    self.presence.clear();
                    self.stale = true;
                }
                Update::Incoming { chat, text } => self.announce(&chat, &text),
                Update::Group(info) => {
                    if self.open.as_ref() == Some(&info.chat) {
                        self.group = Some(info);
                    }
                }
                Update::Typing { chat, who, active } => {
                    if active {
                        self.typing.insert(chat, (who, Instant::now()));
                    } else {
                        self.typing.remove(&chat);
                    }
                }
                Update::Presence {
                    chat,
                    online,
                    last_seen,
                } => {
                    self.presence.insert(chat, (online, last_seen));
                }
                Update::Downloaded { id, ok, .. } => {
                    self.downloading.remove(&id);
                    if self.play_next.as_ref() == Some(&id) {
                        self.play_next = None;
                        if ok {
                            self.pending_play = Some(id.clone());
                        }
                    }
                    if !ok {
                        self.failed.insert(id);
                    }
                }
                Update::Changed => self.stale = true,
                Update::Error(message) => self.error = Some(message),
            }
        }
    }

    /// Re-reads the store without ever blocking the UI thread.
    fn reload(&mut self) {
        let store = match self.store.try_lock() {
            Ok(store) => store,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let loaded = store.chats().and_then(|chats| {
            let messages = match &self.open {
                Some(chat) => store.messages(chat)?,
                None => Vec::new(),
            };
            Ok((chats, messages))
        });
        match loaded {
            Ok((chats, messages)) => {
                self.chats = chats;
                self.messages = messages;
            }
            Err(error) => self.error = Some(format!("{}: {error:#}", t("Could not read history"))),
        }
        self.stale = false;
    }

    /// Sends read receipts for the open chat while the window has focus.
    fn mark_open_chat_read(&mut self, focused: bool) {
        if !focused || self.link != Link::Online {
            return;
        }
        let Some(chat) = self
            .chats
            .iter_mut()
            .find(|chat| Some(&chat.id) == self.open.as_ref() && chat.unread > 0)
        else {
            return;
        };
        if let Some(worker) = &self.worker {
            worker.send(Command::MarkRead {
                chat: chat.id.clone(),
                unread: chat.unread,
            });
        }
        chat.unread = 0;
    }

    fn command(&self, command: Command) {
        if let Some(worker) = &self.worker {
            worker.send(command);
        }
    }

    fn message(&self, id: &str) -> Option<&Message> {
        self.messages.iter().find(|message| message.id == id)
    }

    fn target(message: &Message) -> Target {
        Target {
            chat: message.chat.clone(),
            id: message.id.clone(),
            sender: message.sender.clone(),
            from_me: message.from_me,
        }
    }

    fn cached(&self, message: &Message) -> PathBuf {
        media::cache_path(
            &self.media_dir,
            &message.chat,
            &message.id,
            &message.attachment,
        )
    }

    fn apply(&mut self, action: UiAction) {
        match action {
            UiAction::Open(chat) => {
                if self.open.as_ref() != Some(&chat) {
                    self.open = Some(chat);
                    self.composer = Composer::default();
                    self.messages.clear();
                    self.failed.clear();
                    self.group = None;
                    self.group_open = false;
                    self.stale = true;
                    self.watch_open_chat();
                }
            }
            UiAction::Settings => {
                self.dialog = Some(Dialog::Settings(folder_size(&self.media_dir)));
            }
            UiAction::Search => self.start_search(),
            UiAction::PlayAudio(id) => {
                let Some(message) = self.message(&id) else {
                    return;
                };
                let path = self.cached(message);
                if path.exists() {
                    self.audio.toggle(&id, path, self.context.clone());
                } else {
                    self.play_next = Some(id.clone());
                    self.download(id);
                }
            }
            UiAction::SeekAudio(id, fraction) => self.audio.seek(&id, fraction),
            UiAction::OpenHit(chat, id) => {
                self.apply(UiAction::Open(chat));
                self.conversation.jump_to = Some(id);
            }
            UiAction::Pin(chat, on) => self.command(Command::Pin { chat, on }),
            UiAction::Archive(chat, on) => self.command(Command::Archive { chat, on }),
            UiAction::Mute(chat, until) => self.command(Command::Mute { chat, until }),
            UiAction::ToggleGroupPanel => {
                self.group_open = !self.group_open;
                if let Some(chat) = self.open.clone().filter(|_| self.group_open) {
                    self.command(Command::GroupInfo(chat));
                }
            }
            UiAction::Group(action) => {
                if let Some(chat) = self.open.clone() {
                    self.command(Command::Group { chat, action });
                }
            }
            UiAction::ConfirmGroup(action) => {
                if let Some(chat) = self.open.clone() {
                    self.dialog = Some(Dialog::Group(chat, action));
                }
            }
            UiAction::Send => self.send(),
            UiAction::PairWithPhone(phone) => self.command(Command::PairWithPhone(phone)),
            UiAction::CancelCompose => {
                if matches!(self.composer.mode, Mode::Edit { .. }) {
                    self.composer.draft.clear();
                }
                self.composer.mode = Mode::New;
            }
            UiAction::PickFile => {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    self.attach_path(&path);
                }
            }
            UiAction::PasteImage => self.paste_image(),
            UiAction::Download(id) => self.download(id),
            UiAction::View(id) => self.dialog = Some(Dialog::View(id)),
            UiAction::OpenFile(id) => self.open_file(&id),
            UiAction::SaveAs(id) => self.save_as(&id),
            UiAction::React(id, emoji) => {
                if let Some(message) = self.message(&id) {
                    let target = Self::target(message);
                    self.command(Command::React { target, emoji });
                }
            }
            UiAction::Reply(id) => {
                if let Some(message) = self.message(&id) {
                    let preview = preview(message);
                    self.composer.mode = Mode::Reply { id, preview };
                }
            }
            UiAction::Edit(id) => {
                if let Some(message) = self.message(&id) {
                    self.composer.draft = message.text.clone();
                    self.composer.mode = Mode::Edit { id };
                }
            }
            UiAction::Forward(id) => self.dialog = Some(Dialog::Forward(id)),
            UiAction::Revoke(id) => self.dialog = Some(Dialog::Revoke(id)),
            UiAction::DeleteLocal(id) => self.dialog = Some(Dialog::DeleteLocal(id)),
        }
    }

    fn download(&mut self, id: String) {
        let Some(message) = self.message(&id) else {
            return;
        };
        // Pictures load by themselves; anything else, or a retry, is the user's click.
        let pictured = matches!(message.attachment.kind, Kind::Image | Kind::Sticker);
        let command = Command::Download {
            target: Self::target(message),
            attachment: message.attachment.clone(),
            ask_phone: !pictured || self.failed.contains(&id),
        };
        self.failed.remove(&id);
        // The demo has no network to download from.
        if self.worker.is_none() {
            self.failed.insert(id);
        } else if self.downloading.insert(id) {
            self.command(command);
        }
    }

    fn open_file(&mut self, id: &str) {
        if let Some(message) = self.message(id)
            && media::can_open(&message.attachment)
        {
            // Explorer hands the file to its default program.
            let opened = std::process::Command::new("explorer")
                .arg(self.cached(message))
                .spawn();
            if let Err(error) = opened {
                self.error = Some(format!("{}: {error}", t("Could not open the file")));
            }
        }
    }

    fn send(&mut self) {
        let Some(chat) = self.open.clone() else {
            return;
        };
        let text = self.composer.draft.trim().to_owned();
        if text.is_empty() {
            return;
        }
        if let Mode::Edit { id } = &self.composer.mode {
            self.command(Command::Edit {
                chat,
                id: id.clone(),
                text,
            });
            self.composer = Composer::default();
            return;
        }
        let mentions = std::mem::take(&mut self.composer.mentions);
        let mut reply = None;
        let mut quote = None;
        if let Mode::Reply { id, .. } = &self.composer.mode
            && let Some(original) = self.message(id)
        {
            let quoted = preview(original);
            let sender = if original.from_me {
                ME.to_owned()
            } else {
                original.sender.clone()
            };
            quote = Some(Quote {
                sender,
                author: String::new(),
                text: quoted.clone(),
            });
            reply = Some((Self::target(original), quoted));
        }
        self.next_local_id += 1;
        let local_id = format!("local-{}", self.next_local_id);
        let message = Message {
            id: local_id.clone(),
            chat: chat.clone(),
            sender: chat.clone(),
            from_me: true,
            timestamp: chrono::Utc::now().timestamp(),
            text: text.clone(),
            status: Status::Pending,
            quote,
            ..Message::default()
        };
        let inserted = wa::lock(&self.store).insert(&message);
        match inserted {
            Ok(_) => {
                self.command(Command::SendText {
                    chat,
                    text,
                    local_id,
                    reply,
                    mentions,
                });
                self.typing_sent = None;
                self.composer = Composer::default();
                self.stale = true;
            }
            Err(error) => {
                self.error = Some(format!("{}: {error:#}", t("Could not save the message")))
            }
        }
    }

    /// Reads a picked or dropped file and asks before sending it.
    fn attach_path(&mut self, path: &Path) {
        let loaded = std::fs::metadata(path).and_then(|info| {
            if info.len() > wa::MAX_FILE {
                Err(std::io::Error::other(t("the file is larger than 100 MB")))
            } else {
                std::fs::read(path)
            }
        });
        match loaded {
            Ok(data) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".to_owned());
                self.dialog = Some(Dialog::Attach(Attach {
                    name,
                    data,
                    caption: String::new(),
                }));
            }
            Err(error) => self.error = Some(format!("{}: {error}", t("Could not read the file"))),
        }
    }

    fn paste_image(&mut self) {
        let png = || -> Result<Vec<u8>> {
            let picture = arboard::Clipboard::new()?.get_image()?;
            let rgba = image::RgbaImage::from_raw(
                picture.width as u32,
                picture.height as u32,
                picture.bytes.into_owned(),
            )
            .ok_or_else(|| anyhow::anyhow!("unreadable clipboard image"))?;
            let mut data = std::io::Cursor::new(Vec::new());
            rgba.write_to(&mut data, image::ImageFormat::Png)?;
            Ok(data.into_inner())
        };
        match png() {
            Ok(data) => {
                self.dialog = Some(Dialog::Attach(Attach {
                    name: "pasted.png".to_owned(),
                    data,
                    caption: String::new(),
                }));
            }
            Err(error) => self.error = Some(format!("{}: {error}", t("No image to paste"))),
        }
    }

    fn save_as(&mut self, id: &str) {
        let Some(message) = self.message(id) else {
            return;
        };
        let source = self.cached(message);
        let attachment = &message.attachment;
        let name = if attachment.kind == Kind::Document && !attachment.detail.is_empty() {
            media::safe_file_name(&attachment.detail)
        } else {
            let ext = media::safe_ext(&attachment.ext);
            format!("{}.{ext}", attachment.kind.label())
        };
        if let Some(target) = rfd::FileDialog::new().set_file_name(name).save_file()
            && let Err(error) = std::fs::copy(source, target)
        {
            self.error = Some(format!("{}: {error}", t("Could not save the file")));
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut next = None;
        let modal =
            egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| match &mut dialog {
                Dialog::Logout => {
                    ui.heading(t("Log out?"));
                    ui.label(
                        t("This unlinks the device and deletes the history and downloaded media."),
                    );
                    if confirm(ui, t("Log out and delete"), &mut keep) {
                        self.command(Command::Logout);
                    }
                }
                Dialog::Attach(attach) => {
                    ui.heading(t("Send file?"));
                    let name = media::safe_file_name(&attach.name);
                    ui.label(format!("{name} ({} KB)", attach.data.len().div_ceil(1024)));
                    ui.add(egui::TextEdit::singleline(&mut attach.caption).hint_text(t("Caption")));
                    if confirm(ui, t("Send"), &mut keep)
                        && let Some(chat) = self.open.clone()
                    {
                        self.command(Command::SendFile {
                            chat,
                            name: std::mem::take(&mut attach.name),
                            data: std::mem::take(&mut attach.data),
                            caption: attach.caption.trim().to_owned(),
                        });
                    }
                }
                Dialog::View(id) => {
                    let path = self.message(id).map(|message| self.cached(message));
                    if let Some(texture) = path.and_then(|path| self.textures.get(ui.ctx(), &path))
                    {
                        let room = ui.ctx().content_rect().size() * 0.8;
                        ui.add(egui::Image::new(&texture).max_size(room));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(t("Close")).clicked() {
                            keep = false;
                        }
                        if ui.button(t("Save as…")).clicked() {
                            self.save_as(id);
                        }
                    });
                }
                Dialog::Forward(id) => {
                    ui.heading(t("Forward to"));
                    let mut target = None;
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for chat in &self.chats {
                                if ui.button(&chat.name).clicked() {
                                    target = Some(chat.id.clone());
                                }
                            }
                        });
                    if ui.button(t("Cancel")).clicked() {
                        keep = false;
                    }
                    if let Some(to) = target {
                        if let Some(message) = self.message(id) {
                            self.command(Command::Forward {
                                chat: message.chat.clone(),
                                id: message.id.clone(),
                                text: message.text.clone(),
                                attachment: message.attachment.clone(),
                                to,
                            });
                        }
                        keep = false;
                    }
                }
                Dialog::Revoke(id) => {
                    ui.heading(t("Delete for everyone?"));
                    if confirm(ui, t("Delete"), &mut keep)
                        && let Some(message) = self.message(id)
                    {
                        self.command(Command::Revoke {
                            chat: message.chat.clone(),
                            id: message.id.clone(),
                            attachment: message.attachment.clone(),
                        });
                    }
                }
                Dialog::Group(chat, action) => {
                    let question = match action {
                        GroupAction::Leave => t("Leave this group?"),
                        GroupAction::Remove(_) => t("Remove this member?"),
                        _ => t("Change this member's role?"),
                    };
                    ui.heading(question);
                    if confirm(ui, t("Confirm"), &mut keep) {
                        let action = std::mem::replace(action, GroupAction::Leave);
                        self.command(Command::Group {
                            chat: chat.clone(),
                            action,
                        });
                    }
                }
                Dialog::Settings(size) => {
                    let mut settings = self.settings.clone();
                    let outcome = settings_window::show(ui, &mut settings, *size);
                    if settings != self.settings {
                        self.change_settings(ui.ctx(), settings);
                    }
                    match outcome {
                        settings_window::Outcome::Open => {}
                        settings_window::Outcome::Close => keep = false,
                        settings_window::Outcome::ClearMedia => next = Some(Dialog::ClearMedia),
                        settings_window::Outcome::Logout => next = Some(Dialog::Logout),
                    }
                }
                Dialog::ClearMedia => {
                    ui.heading(t("Clear downloaded media?"));
                    ui.label(t(
                        "Files you have not saved elsewhere are removed. Most can be downloaded again.",
                    ));
                    if confirm(ui, t("Delete"), &mut keep) {
                        self.clear_media();
                    }
                }
                Dialog::DeleteLocal(id) => {
                    ui.heading(t("Delete for me?"));
                    ui.label(t("Removes the message from this computer only."));
                    if confirm(ui, t("Delete"), &mut keep) {
                        self.delete_local(id);
                    }
                }
            });
        if next.is_some() {
            self.dialog = next;
        } else if keep && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    fn delete_local(&mut self, id: &str) {
        self.audio.stop();
        let Some(message) = self.message(id) else {
            return;
        };
        let (chat, path) = (message.chat.clone(), self.cached(message));
        let has_file = message.attachment.kind != Kind::Text;
        let deleted = wa::lock(&self.store).delete_local(&chat, id);
        if let Err(error) = deleted {
            self.error = Some(format!("{}: {error:#}", t("Could not delete")));
        } else if has_file
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.error = Some(format!(
                "{}: {error}",
                t("Could not delete the downloaded file")
            ));
        }
        self.stale = true;
    }

    /// Loads what is needed about the chat that just opened.
    fn watch_open_chat(&mut self) {
        let Some(chat) = self.open.clone() else {
            return;
        };
        if is_group(&chat) {
            // Members are needed for mention suggestions.
            self.command(Command::GroupInfo(chat));
        } else {
            self.command(Command::Watch(chat));
        }
    }

    /// Searches on a separate thread: every message has to be decrypted.
    fn start_search(&mut self) {
        let query = self.list.query.clone();
        self.list.hits.clear();
        if query.trim().is_empty() {
            self.search = None;
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.search = Some(receiver);
        let store = self.store.clone();
        std::thread::spawn(move || match wa::lock(&store).search(&query, 50) {
            // Fails when a newer search has replaced this one.
            Ok(hits) => drop(sender.send((query, hits))),
            Err(error) => log::error!("search failed: {error:#}"),
        });
    }

    fn poll_search(&mut self, ctx: &egui::Context) {
        let Some(receiver) = &self.search else { return };
        match receiver.try_recv() {
            Ok((query, hits)) => {
                if query == self.list.query {
                    self.list.hits = hits;
                }
                self.search = None;
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
            Err(mpsc::TryRecvError::Disconnected) => self.search = None,
        }
    }

    /// Shows a notification unless the user is already looking at the chat or muted it.
    fn announce(&mut self, chat: &str, text: &str) {
        let Some(requests) = &self.desktop.sender else {
            return;
        };
        if !self.desktop.hidden && self.available && self.open.as_deref() == Some(chat) {
            return;
        }
        let (name, muted) = match wa::lock(&self.store).chat_summary(chat) {
            Ok(summary) => summary,
            Err(error) => {
                log::error!("could not read a chat: {error:#}");
                return;
            }
        };
        if muted {
            return;
        }
        let hide = self.settings.hide_previews;
        let body = if hide { t("New message") } else { text };
        desktop::notify(requests, chat, &name, body);
    }

    /// Tray clicks, notification clicks and the close button.
    fn handle_desktop(&mut self, ctx: &egui::Context) {
        let requests: Vec<Request> = self
            .desktop
            .requests
            .iter()
            .flat_map(|receiver| receiver.try_iter())
            .collect();
        for request in requests {
            match request {
                Request::Show => self.show_window(ctx),
                Request::Open(chat) => {
                    self.show_window(ctx);
                    self.apply(UiAction::Open(chat));
                }
                Request::Quit => self.quit(ctx),
                Request::TogglePreviews => {
                    let mut settings = self.settings.clone();
                    settings.hide_previews = !settings.hide_previews;
                    self.change_settings(ctx, settings);
                }
            }
        }
        // Closing the window keeps us running in the notification area.
        let closing = ctx.input(|input| input.viewport().close_requested());
        if closing && !self.desktop.quitting && self.desktop.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.desktop.hidden = true;
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.desktop.hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.desktop.quitting = true;
        // A hidden window might not act on the close command.
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let pressed = |modifiers: Modifiers, key: Key| {
            ctx.input_mut(|input| input.consume_key(modifiers, key))
        };
        if pressed(Modifiers::CTRL, Key::Q) {
            self.quit(ctx);
        }
        if pressed(Modifiers::CTRL, Key::F) {
            self.list.focus_search = true;
        }
        if pressed(Modifiers::CTRL, Key::I) && self.open.as_deref().is_some_and(is_group) {
            self.apply(UiAction::ToggleGroupPanel);
        }
        // Shift first: a plain Ctrl+Tab pattern also matches it.
        let step = if pressed(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            Some(-1)
        } else if pressed(Modifiers::CTRL, Key::Tab) {
            Some(1)
        } else {
            None
        };
        if let Some(step) = step {
            let shown: Vec<&Chat> = self
                .chats
                .iter()
                .filter(|c| c.archived == self.list.archived)
                .collect();
            if !shown.is_empty() {
                let current = shown.iter().position(|c| Some(&c.id) == self.open.as_ref());
                let next = match current {
                    Some(index) => (index as isize + step).rem_euclid(shown.len() as isize),
                    None => 0,
                };
                let chat = shown[next as usize].id.clone();
                self.apply(UiAction::Open(chat));
            }
        }
        if self.dialog.is_none() && pressed(Modifiers::NONE, Key::Escape) {
            if !self.list.query.is_empty() {
                self.list.query.clear();
                self.start_search();
            } else if !matches!(self.composer.mode, Mode::New) {
                self.apply(UiAction::CancelCompose);
            } else {
                self.group_open = false;
            }
        }
    }

    /// Tells the server whether we are online, and the other side whether we are typing.
    fn report_presence(&mut self, focused: bool) {
        if self.link != Link::Online {
            return;
        }
        let available = focused && !self.desktop.hidden;
        if available != self.available {
            self.available = available;
            self.command(Command::Available(available));
        }
        let writing = self.open.clone().filter(|_| {
            available && !self.composer.draft.is_empty() && matches!(self.composer.mode, Mode::New)
        });
        let previous = self.typing_sent.as_ref().map(|(chat, _)| chat.clone());
        match writing {
            Some(chat) => {
                let due = self
                    .typing_sent
                    .as_ref()
                    .is_none_or(|(last, at)| *last != chat || at.elapsed() >= TYPING_REPEAT);
                if due {
                    self.typing_sent = Some((chat.clone(), Instant::now()));
                    self.command(Command::Typing { chat, active: true });
                }
            }
            None => {
                if let Some(chat) = previous {
                    self.typing_sent = None;
                    self.command(Command::Typing {
                        chat,
                        active: false,
                    });
                }
            }
        }
    }

    /// The line under a chat's name.
    fn subtitle(&self, chat: &str) -> Option<String> {
        if let Some((who, _)) = self.typing.get(chat) {
            return Some(if is_group(chat) {
                t("{name} is typing…").replace("{name}", who)
            } else {
                t("typing…").to_owned()
            });
        }
        match self.presence.get(chat)? {
            (true, _) => Some(t("online").to_owned()),
            (false, Some(seen)) => {
                Some(t("last seen {time}").replace("{time}", &ui::short_time(*seen)))
            }
            (false, None) => None,
        }
    }

    fn change_settings(&mut self, ctx: &egui::Context, settings: Settings) {
        self.settings = settings;
        apply_settings(ctx, &self.settings);
        if let Some(tray) = &self.desktop.tray {
            tray.set_hide_previews(self.settings.hide_previews);
        }
        if let Some(file) = &self.settings_file
            && let Err(error) = self.settings.save(file)
        {
            self.error = Some(format!("{}: {error:#}", t("Could not save the setting")));
        }
        // Names and previews are translated while reading.
        self.stale = true;
    }

    fn clear_media(&mut self) {
        self.audio.stop();
        match std::fs::remove_dir_all(&self.media_dir) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                self.error = Some(format!("{}: {error}", t("Could not delete")));
            }
            _ => {}
        }
        self.textures = Textures::default();
        self.failed.clear();
    }

    /// Demo only: saves the window content as PNG and closes.
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        if self.frames >= 10 && !self.textures.busy() {
            let context = ctx.clone();
            self.screenshot = None;
            let callback = egui::ScreenshotCallback::new(move |image| {
                let [width, height] = image.resolution();
                let saved = image::save_buffer(
                    &path,
                    image.as_raw(),
                    width as u32,
                    height as u32,
                    image::ExtendedColorType::Rgba8,
                );
                if let Err(error) = saved {
                    log::error!("could not save the screenshot: {error}");
                }
                context.send_viewport_cmd(egui::ViewportCommand::Close);
                context.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
        }
        ctx.request_repaint();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        if let Some(id) = self.pending_play.take() {
            self.apply(UiAction::PlayAudio(id));
        }
        if let Err(error) = self.audio.poll() {
            self.error = Some(format!("{}: {error:#}", t("Could not play the recording")));
        }
        if self.audio.state().is_some_and(|p| p.playing) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.handle_desktop(ctx);
        self.textures.poll(ctx);
        self.poll_search(ctx);
        self.typing
            .retain(|_, (_, since)| since.elapsed() < TYPING_EXPIRY);
        if !self.typing.is_empty() {
            ctx.request_repaint_after(TYPING_EXPIRY);
        }
        if self.stale {
            self.reload();
            if self.stale {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        if self.open.is_some() && self.dialog.is_none() && self.link == Link::Online {
            if let Some(path) = composer::dropped_files(ctx).first() {
                self.attach_path(path);
            }
            if composer::pasted_image_shortcut(ctx)
                && arboard::Clipboard::new().is_ok_and(|mut c| c.get_image().is_ok())
            {
                self.paste_image();
            }
        }
        let focused = ctx.input(|input| input.focused) && !self.desktop.hidden;
        self.report_presence(focused);
        self.mark_open_chat_read(focused);
        if let Some(tray) = &mut self.desktop.tray {
            let unread = self
                .chats
                .iter()
                .filter(|c| !c.muted)
                .map(|c| c.unread)
                .sum();
            tray.set_unread(unread);
        }
        self.take_screenshot(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut actions = Vec::new();
        self.shortcuts(&ui.ctx().clone());
        if let Some(error) = self.error.clone() {
            egui::Panel::bottom("error").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(t("Dismiss")).clicked() {
                        self.error = None;
                    }
                    ui.colored_label(ui.visuals().error_fg_color, error);
                });
            });
        }
        if self.link == Link::Pairing || (self.link == Link::Connecting && self.chats.is_empty()) {
            egui::CentralPanel::default()
                .show(ui, |ui| login::show(ui, &mut self.login, &mut actions));
        } else {
            egui::Panel::left("chats")
                .default_size(320.0)
                .resizable(true)
                .show(ui, |ui| {
                    chat_list::show(
                        ui,
                        &mut self.list,
                        &self.chats,
                        self.open.as_deref(),
                        &self.link,
                        &mut actions,
                    );
                });
            let group = self
                .group
                .as_ref()
                .filter(|g| Some(&g.chat) == self.open.as_ref());
            if let Some(info) = group.filter(|_| self.group_open) {
                let online = self.link == Link::Online;
                egui::Panel::right("group")
                    .default_size(280.0)
                    .show(ui, |ui| {
                        group_panel::show(ui, &mut self.group_panel, info, online, &mut actions);
                    });
            }
            let subtitle = self.open.as_deref().and_then(|chat| self.subtitle(chat));
            egui::CentralPanel::default().show(ui, |ui| {
                let members = self
                    .group
                    .as_ref()
                    .filter(|g| Some(&g.chat) == self.open.as_ref())
                    .map_or(&[][..], |g| &g.members);
                let open = self
                    .chats
                    .iter()
                    .find(|c| Some(&c.id) == self.open.as_ref());
                match open {
                    Some(chat) => {
                        ui.horizontal(|ui| {
                            ui.heading(&chat.name);
                            if let Some(subtitle) = &subtitle {
                                ui.weak(subtitle);
                            }
                            if is_group(&chat.id) && ui.button(t("Info")).clicked() {
                                actions.push(UiAction::ToggleGroupPanel);
                            }
                        });
                        ui.separator();
                        let online = self.link == Link::Online;
                        egui::Panel::bottom("composer").show(ui, |ui| {
                            composer::show(ui, &mut self.composer, members, online, &mut actions);
                        });
                        let mut media = Media {
                            dir: &self.media_dir,
                            textures: &mut self.textures,
                            downloading: &self.downloading,
                            failed: &self.failed,
                            playback: self.audio.state(),
                        };
                        let view = &mut self.conversation;
                        egui::CentralPanel::default().show(ui, |ui| {
                            view.show(ui, chat, &self.messages, &mut media, &mut actions);
                        });
                    }
                    None => {
                        ui.centered_and_justified(|ui| ui.weak(t("Select a chat")));
                    }
                }
            });
        }
        self.show_dialog(ui.ctx());
        for action in actions {
            self.apply(action);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(worker) = &mut self.worker {
            worker.quit();
        }
    }
}
