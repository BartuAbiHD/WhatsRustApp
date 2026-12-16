# WhatsRustApp

[Türkçe](README-TR.md)

An unofficial Windows desktop client for WhatsApp, written in Rust. Data from version 0.1.0 (named `whatsapp-rs-desktop`) is moved over at first start.

**Status: early (0.2.0).** All planned phases are implemented. See [plan.md](plan.md) (Turkish).

> Not affiliated with WhatsApp or Meta. Unofficial clients violate WhatsApp's Terms of Service and your account may be suspended. Use a separate test number.

## Features
- Link with a QR code or a phone pairing code
- Chat list and conversations, sending text
- Delivery and read ticks, unread counts, read receipts for the open chat
- History sync at linking time
- Photos and stickers shown in the chat; voice messages and audio play inside the chat (play, pause, seek); video and documents download on click and open in the default program
- Expired attachments can be requested from the phone again by clicking them
- A quick forward button appears beside attachments on hover; names of unsaved contacts are prefixed with `~`
- Send photos, video, audio and documents (up to 100 MB): **Attach**, drag and drop, or Ctrl+V for an image
- Reply with quote, react, edit (15 minutes), delete for everyone or for yourself, forward
- Emoji picker (emoji are drawn in one colour)
- Group info; admins can rename, add, remove and change roles; leave a group; mention members with `@`
- Typing and online / last seen
- Pin, archive, mute (right-click a chat); search chats and message text
- Notification area icon with unread dot, toast notifications (message text can be hidden from the tray menu)
- Settings: light, dark or system theme, Turkish or English, text size, hide notification text, clear downloaded media
- Named controls for screen readers (not tested with one)

Shortcuts: **Ctrl+F** search, **Ctrl+Tab** / **Ctrl+Shift+Tab** next or previous chat, **Ctrl+I** group info, **Esc** cancel or close, **Ctrl+Q** quit. Closing the window keeps the app running in the notification area.

While the window is focused you appear online to your contacts, and they see when you are typing.

Not supported: recording voice messages, sending stickers, animated stickers.

## Run

Requires Rust 1.95 or newer.

```powershell
cargo run --release
```

Sample data, no account or network:

```powershell
cargo run --release -- --demo
```

On the phone: WhatsApp > Linked devices > Link a device. **Enter** sends, **Shift+Enter** adds a line, right-click a message (or an attachment) for actions. Read receipts are sent for the chat you have open.

## Install and package

```powershell
pwsh -File packaging\build.ps1
```

This writes a portable zip and, when [Inno Setup 6](https://jrsoftware.org/isinfo.php) is installed, a per-user installer to `dist\`. The files are not code-signed, so Windows SmartScreen warns about them. Uninstalling keeps your data folder; use **Log out** first to unlink and delete it.

## Your data

The app writes one registry value, `HKCU\\Software\\Classes\\AppUserModelId\\WhatsRustApp`, so Windows can show its notifications.

Files are in `%LOCALAPPDATA%\WhatsRustApp`.

- `messages.db`: names and message text are encrypted; the key (`messages.key`) is protected by Windows DPAPI for your user. Chat ids (which contain phone numbers), times and counts are not encrypted.
- `media\\`: downloaded and sent attachments, **not encrypted**, so other programs can open them.
- `session.db`: the account keys, **not encrypted**. Anyone who can read it can act as your linked device.

`settings.txt` holds your preferences.

**Log out** unlinks the device and deletes the history and downloaded media. The same happens if you remove the device from the phone.

## More

[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md) · [Third-party notices](THIRD_PARTY_NOTICES.md) · [Developer notes](.ai/README.md) · [License](LICENSE) (MIT)
