//! Runs the protocol client on its own thread and translates between it and the store.

mod actions;
mod content;
mod ingest;
mod social;

pub use actions::{MAX_FILE, Target};
pub use social::GroupAction;

use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::sync::mpsc;
use whatsapp_rust::{pair_code::PairCodeOptions, prelude::*};

use crate::{
    i18n::t,
    model::{Attachment, GroupInfo},
    paths::Paths,
    store::Store,
};

pub type SharedStore = Arc<Mutex<Store>>;
type Notify = Arc<dyn Fn(Update) + Send + Sync>;

pub enum Command {
    SendText {
        chat: String,
        text: String,
        local_id: String,
        /// The quoted message and its text.
        reply: Option<(Target, String)>,
        /// `(name as typed, member id)`.
        mentions: Vec<(String, String)>,
    },
    Pin {
        chat: String,
        on: bool,
    },
    Archive {
        chat: String,
        on: bool,
    },
    Mute {
        chat: String,
        until: i64,
    },
    GroupInfo(String),
    Group {
        chat: String,
        action: GroupAction,
    },
    Typing {
        chat: String,
        active: bool,
    },
    Available(bool),
    /// Ask for a contact's online state.
    Watch(String),
    SendFile {
        chat: String,
        name: String,
        data: Vec<u8>,
        caption: String,
    },
    Download {
        target: Target,
        attachment: Attachment,
        /// The user clicked; an expired file may be requested from the phone.
        ask_phone: bool,
    },
    React {
        target: Target,
        emoji: String,
    },
    Edit {
        chat: String,
        id: String,
        text: String,
    },
    Revoke {
        chat: String,
        id: String,
        attachment: Attachment,
    },
    Forward {
        chat: String,
        id: String,
        text: String,
        attachment: Attachment,
        to: String,
    },
    MarkRead {
        chat: String,
        unread: u32,
    },
    PairWithPhone(String),
    Logout,
    Quit,
}

pub enum Update {
    Qr(String),
    PairCode(String),
    Connected,
    Disconnected,
    LoggedOut,
    /// The store changed; re-read it.
    Changed,
    /// A download finished, successfully or not.
    Downloaded {
        id: String,
        ok: bool,
    },
    Error(String),
    /// A message arrived while connected.
    Incoming {
        chat: String,
        text: String,
    },
    Group(GroupInfo),
    Typing {
        chat: String,
        who: String,
        active: bool,
    },
    Presence {
        chat: String,
        online: bool,
        last_seen: Option<i64>,
    },
}

pub fn lock(store: &SharedStore) -> MutexGuard<'_, Store> {
    // A panic while holding the lock leaves SQLite consistent, so keep going.
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Handle {
    commands: mpsc::UnboundedSender<Command>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub fn send(&self, command: Command) {
        // Fails only when the worker is gone, which it has already reported.
        let _ = self.commands.send(command);
    }

    /// Asks the worker to disconnect cleanly and waits for it.
    pub fn quit(&mut self) {
        self.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn start(
    paths: Paths,
    store: SharedStore,
    notify: impl Fn(Update) + Send + Sync + 'static,
) -> Handle {
    let (commands, receiver) = mpsc::unbounded_channel();
    let notify: Notify = Arc::new(notify);
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build();
        let result = match runtime {
            Ok(runtime) => runtime.block_on(run(&paths, store, notify.clone(), receiver)),
            Err(error) => Err(error.into()),
        };
        if let Err(error) = result {
            notify(Update::Error(format!("{error:#}")));
        }
    });
    Handle {
        commands,
        thread: Some(thread),
    }
}

enum Exit {
    Quit,
    /// The device was unlinked; start over with a fresh session.
    Relink,
}

async fn run(
    paths: &Paths,
    store: SharedStore,
    notify: Notify,
    mut commands: mpsc::UnboundedReceiver<Command>,
) -> Result<()> {
    loop {
        match session(paths, &store, &notify, &mut commands).await? {
            Exit::Quit => return Ok(()),
            Exit::Relink => {
                lock(&store).wipe()?;
                if paths.media.exists() {
                    std::fs::remove_dir_all(&paths.media).context("removing downloaded media")?;
                }
                remove_session(paths).await?;
                notify(Update::LoggedOut);
                notify(Update::Changed);
            }
        }
    }
}

async fn remove_session(paths: &Paths) -> Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut file = paths.session_db.clone().into_os_string();
        file.push(suffix);
        // The library may release its SQLite handles slightly after shutdown.
        for attempt in 0.. {
            match std::fs::remove_file(&file) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) if attempt == 20 => {
                    return Err(error).context("removing the old session");
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }
    Ok(())
}

async fn session(
    paths: &Paths,
    store: &SharedStore,
    notify: &Notify,
    commands: &mut mpsc::UnboundedReceiver<Command>,
) -> Result<Exit> {
    let db = paths
        .session_db
        .to_str()
        .context("data directory is not valid UTF-8")?;
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let bot = Bot::builder()
        .with_backend(SqliteStore::open(db).await?)
        .on_event(move |event, _client| {
            let _ = events_tx.send(event);
            async {}
        })
        .build()
        .await?;
    let client = bot.client();
    let mut running = bot.spawn();

    // Events are applied one at a time, in arrival order.
    let exit = loop {
        tokio::select! {
            Some(event) = events.recv() => {
                if matches!(*event, Event::LoggedOut(_)) {
                    break Exit::Relink;
                }
                if let Err(error) = ingest::apply(&event, &client, store, notify).await {
                    log::error!("could not apply an event: {error:#}");
                }
            }
            command = commands.recv() => match command {
                None | Some(Command::Quit) => break Exit::Quit,
                Some(Command::Logout) => {
                    let _ = client.logout().await;
                    break Exit::Relink;
                }
                Some(command) => execute(command, &client, store, notify, &paths.media),
            },
            _ = &mut running => anyhow::bail!("{}", t("the connection stopped; restart the application")),
        }
    };
    let report = running.shutdown().await;
    log::info!("shutdown: {report:?}");
    Ok(exit)
}

/// Network commands run concurrently so a slow send never stalls incoming events.
fn execute(
    command: Command,
    client: &Arc<Client>,
    store: &SharedStore,
    notify: &Notify,
    media_dir: &Path,
) {
    let (client, store, notify) = (client.clone(), store.clone(), notify.clone());
    let media_dir = media_dir.to_path_buf();
    tokio::spawn(async move {
        let result = match command {
            Command::SendText {
                chat,
                text,
                local_id,
                reply,
                mentions,
            } => {
                let draft = actions::Draft {
                    text,
                    reply,
                    mentions,
                };
                actions::send_text(&client, &store, &chat, draft, &local_id).await
            }
            Command::Pin { chat, on } => social::pin(&client, &store, &chat, on).await,
            Command::Archive { chat, on } => social::archive(&client, &store, &chat, on).await,
            Command::Mute { chat, until } => social::mute(&client, &store, &chat, until).await,
            Command::GroupInfo(chat) => social::group_info(&client, &store, &chat)
                .await
                .map(|info| notify(Update::Group(info))),
            Command::Group { chat, action } => {
                let leaving = matches!(action, GroupAction::Leave);
                let result = social::group_action(&client, &chat, action).await;
                if result.is_ok() && !leaving {
                    match social::group_info(&client, &store, &chat).await {
                        Ok(info) => notify(Update::Group(info)),
                        Err(error) => log::warn!("could not refresh a group: {error:#}"),
                    }
                }
                result
            }
            // Presence is best effort: failures are not worth interrupting the user for.
            Command::Typing { chat, active } => {
                if let Err(error) = social::typing(&client, &chat, active).await {
                    log::debug!("typing state not sent: {error:#}");
                }
                return;
            }
            Command::Available(online) => {
                if let Err(error) = social::available(&client, online).await {
                    log::debug!("presence not sent: {error:#}");
                }
                return;
            }
            Command::Watch(chat) => {
                if let Err(error) = social::watch(&client, &chat).await {
                    log::debug!("presence subscription failed: {error:#}");
                }
                return;
            }
            Command::SendFile {
                chat,
                name,
                data,
                caption,
            } => actions::send_file(&client, &store, &media_dir, &chat, &name, data, caption)
                .await
                .context(t("file not sent")),
            Command::Download {
                target,
                attachment,
                ask_phone,
            } => {
                let result =
                    actions::download(&client, &store, &media_dir, &target, &attachment, ask_phone)
                        .await;
                notify(Update::Downloaded {
                    id: target.id,
                    ok: result.is_ok(),
                });
                match result {
                    // Automatic downloads only mark the bubble; a click explains more.
                    Err(error) if !ask_phone => {
                        log::debug!("automatic download failed: {error:#}");
                        Ok(())
                    }
                    result => result.context(t("download failed")),
                }
            }
            Command::React { target, emoji } => {
                actions::react(&client, &store, &target, &emoji).await
            }
            Command::Edit { chat, id, text } => {
                actions::edit(&client, &store, &chat, &id, text).await
            }
            Command::Revoke {
                chat,
                id,
                attachment,
            } => actions::revoke(&client, &store, &media_dir, &chat, &id, &attachment).await,
            Command::Forward {
                chat,
                id,
                text,
                attachment,
                to,
            } => {
                let source = (chat.as_str(), id.as_str());
                actions::forward(&client, &store, &media_dir, source, &text, &attachment, &to).await
            }
            Command::MarkRead { chat, unread } => {
                actions::mark_read(&client, &store, &chat, unread).await
            }
            Command::PairWithPhone(phone_number) => client
                .pair_with_code(PairCodeOptions {
                    phone_number,
                    ..Default::default()
                })
                .await
                .map(|_| ())
                .map_err(Into::into),
            Command::Logout | Command::Quit => Ok(()),
        };
        if let Err(error) = result {
            notify(Update::Error(format!("{error:#}")));
        }
        notify(Update::Changed);
    });
}
