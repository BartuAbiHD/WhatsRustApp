# Security

## Reporting
No public reporting channel exists yet. Contact the repository owner privately; do not put keys, session files or message content in a report.

## Known limitations
- `session.db` (account keys) is stored unencrypted under `%LOCALAPPDATA%\WhatsRustApp`.
- In `messages.db` only names and message text are encrypted; chat ids, times and counts are not.
- Attachments under `media\` are stored unencrypted.
- Toast notifications show message text on screen and in the Windows notification centre unless hidden from the tray menu.
- Only image, audio, video and a short list of document types can be opened from a chat; everything else can only be saved. Opened files are still handled by other programs, so treat files from strangers with care.
- Malware running as the same Windows user can unwrap the DPAPI key.
- The protocol implementation is a third-party, unofficial library that this project has not audited.
