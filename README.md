# mmzero

mmzero is an independent, unofficial Mattermost client in Rust. The project is in an early stage of development and aims for predictable behavior over long sessions with low memory, CPU, and traffic usage. The user interface is in English.

mmzero is not affiliated with, endorsed by, or sponsored by Mattermost, Inc. "Mattermost" is a trademark of Mattermost, Inc. and is used here only to describe compatibility. mmzero is not a Mattermost product.

## Supported platforms

- Linux: Ubuntu 22.04 and newer (X11 or Wayland, with OpenGL).
- Windows: Windows 10 and newer.
- macOS: macOS 13 and newer on Apple Silicon.

Android is out of scope and is not supported.

Release packages are produced for x86_64 on Linux and Windows and for arm64 on macOS.

## Features

- Connect to a single server and sign in with username and password.
- User's teams, a unified list of channels and direct messages with "All", "Favorites", "Channels", "Direct", and "Threads" filters; group DMs are supported. A one-click Unread filter button (a three-bar funnel icon to the left of the search field) shows only unread items in the current filter: channels and direct messages with unread messages or mentions, unread favorites on the Favorites tab, and unread threads on the Threads tab. It is a view filter (it does not change read state) and is remembered between launches. The Favorites filter shows the channels and direct messages marked as favorites in Mattermost; channels and direct messages can be added to or removed from Favorites with the star next to the channel name or from the conversation context menu.
- Create public and private channels from the "Channels" tab and start one-to-one direct messages from the "Direct" tab by right-clicking the tab; right-clicking "All" offers both actions. Channel creation uses a display name and an editable URL name; the URL is generated from the name and falls back to a random slug when no Latin characters remain. The direct-message picker loads the first page of the current team and searches the whole team by full name, username, or nickname.
- The last opened team is remembered and selected on the next sign-in if the user is still a member of it.
- Channels and conversations are sorted by the time of the last non-system top-level message. System notices (join/leave, presence-like membership events, and other `system_*` posts) and thread replies do not reorder the list. System messages about members joining, leaving, or being added to or removed from channels and teams can be hidden in channel and thread history with the `Hide join/leave messages` option in Settings; the choice is stored as `[UI] HideJoinLeave`.
- Channel history in batches of 50 messages with loading of older ones. Opening a channel or a thread scrolls to the first unread message instead of the end; if more than one page is unread, the client loads a window around the oldest unread message through Mattermost's unread-posts endpoint, and "Latest messages" returns to the newest page. Channels with no unread messages, and channels whose only unread messages are thread replies, open at the bottom as before.
- Sending text messages, viewing threads and replying in them; send with Ctrl+Enter (Cmd+Enter on macOS). A message with replies has an "N replies" button that opens the thread. Right-clicking a message opens a context menu with "Open thread" (which also opens a thread with no replies), "Follow thread"/"Unfollow thread" for root posts, "Edit message" for the author's own posts, "Delete message" for the author's own posts (with an in-app confirmation), "Copy message" (copies the full message text, or the attachment text when a bot post has no message body), and "Copy image" for attached images (a submenu when there are several). Threads can also be followed or unfollowed from the thread screen and unfollowed from the "Threads" list; the subscription is stored on the Mattermost server and shared with other clients. Editing reuses the bottom composer, keeps the channel or thread draft and attachments untouched, changes only the message text, and marks the message with "(edited)" next to the timestamp.
- Bot messages that carry only Slack-style attachments are rendered as cards with pretext, author/title links, markdown text, fields, footer, timestamp, and an optional color bar; links are limited to `http`/`https`. A card with no content is not drawn, and `Copy message`/`Copy selection` also work for attachment text.
- Message reactions: emoji chips under a message with their counts, with the user's own reactions highlighted; clicking a chip toggles that reaction, and "Add reaction" in the message context menu opens a searchable, resizable emoji picker with System and Custom tabs plus a row of recently used emoji. The picker remembers its size between launches. Recently used emoji are stored in Mattermost user preferences. The bundled system emoji set is Fluent Emoji (MIT); custom server emoji are loaded from the server and their images are cached like other attachments. Reactions are sent to the server and updated in real time. Emoji with skin-tone modifiers are shown as the base variant; country flag emoji are not part of the bundled set; unresolved names fall back to their shortcode.
- Emoji in message text: Unicode emoji and Mattermost shortcodes (`:smile:`, `:+1:`) are replaced with the same bundled images, and custom server emoji shortcodes render their server image. Code spans and blocks keep the literal text; shortcodes and emoji inside links or bare URLs are left alone. Unsupported sequences (country flags, ZWJ families) are left to the system font.
- "Threads" filter: all threads the user follows in the selected team, with indicators for unread replies and mentions; right-clicking a thread unfollows it. Opening a thread shows a dedicated screen with the root message, replies, a follow/unfollow button, and a back-to-channel button; the root and replies share one scrollable history, so images and other attachments are shown at full message size, and the list loads page by page.
- Real-time updates via the Mattermost WebSocket with reconnection and recovery of missed state.
- Unread state is taken from Mattermost server state and shown inside the app. The read marker is sent after the last unread message has been visible at least partially in the chat window and the view has reached the latest messages; a jump to the latest with the last unread visible also counts. Opening a channel or thread starts at the first unread message. Team-channel badges and the Channels and Favorites counts for them only count root messages, so thread replies do not "highlight" a team channel; unread replies in followed threads are visible in the "Threads" section. Direct and group conversations also count thread replies in their rows and in the Direct, All, and Favorites badges, because the tray icon counts them too and otherwise a reply in a direct-message thread would light the tray with no marker in the list. Unread replies in followed threads keep the tray icon purple. Personal unread — a mention in any channel, a group chat, a followed thread, or a message in a one-to-one direct chat — is marked with a green indicator, while other unread keeps the current light-blue indicator. The tray icon follows the same split: green for personal unread (including mentions), blue for the rest.
- Fast local filtering of the conversation list by title and already-loaded preview; the preview is only taken from opened/updated conversations, without extra requests per channel.
- The conversation list and message cards show user avatars from the server when available, with stable colored initial-based fallbacks and a presence dot at the bottom-right corner: green for online, yellow for away, red for do-not-disturb, gray for offline, and blue for out-of-office. Presence is loaded in batches for visible avatars, updated in real time, and refreshed after a reconnect.
- Custom statuses (emoji plus text and an optional expiry) are shown in the Direct list next to the contact name, with the status text and expiry in the emoji tooltip; when a direct chat is open, the status, text, and expiry appear next to the contact name in the channel header. Custom statuses are loaded only for visible direct contacts, updated in real time, and hidden after they expire.
- Clicking an author name in a message opens a profile card with the data the server exposes: display name, username, nickname, position, email, roles, language, time zone, sign-in method, presence, last activity, account dates, and custom status. Profiles are fetched on demand and kept in a small bounded cache; close the card with Escape, its Close button, or a click outside it.
- Local date separators and unread separators, jump to latest messages.
- Scrolling of history, threads, and the channel list with the wheel and keys: ↑/↓ arrows and PageUp/PageDown act on the area under the pointer, and outside the side panels on the channel history; arrows are not captured from the input field. The conversation list can be navigated with the keyboard: ↑/↓ move the selection and scroll the list to it, Enter opens the selected conversation; this works when the pointer is over the list or the list has focus (`Tab`, clicking an empty spot in the list). Keyboard selection differs from the open conversation and does not interfere with clicking. `Ctrl+F` or `/` focus the search field, `Esc` closes the open thread.
- The `☰` application menu is in the chat list panel next to the team selector (and in the top-left corner on the sign-in screen): `Settings` (Dark/Light theme, font size, the send-message shortcut, and hiding join/leave system messages), `About`, `Sign out` when signed in, and `Quit`, which exits the app like the tray menu. Status, error, and settings messages are shown in a one-line bar at the bottom of the window.
- Markdown in messages: GFM tables, task lists, nested and numbered lists, quotes, headings, code blocks, nested bold/italic/strikethrough/code, explicit and bare `http`/`https` links, and inline images rendered as alt text (or the URL when alt is empty). External links open in the browser; other schemes are blocked. A message with several links offers `Copy link` as a submenu in the message context menu. Message text can be selected with the mouse and copied (`Ctrl+C`). Messages longer than 64 KiB are rendered as plain text. The `☰` application menu and the code-block copy (`🗐`) and copied (`✔`) icons use a small bundled MIT icon-font subset, so they are not affected by missing system symbol fonts.
- Links to messages on the same Mattermost server (`https://server/<team>/pl/<post-id>` or `https://server/_redirect/pl/<post-id>`) open inside the app: it switches to the message's team and channel, puts the message first in the history, and keeps a 2 px focus border around it until the first scroll. Earlier messages are then available through "Load earlier messages". For a reply it opens the thread, loads older reply pages until the reply is found, and highlights the reply until the first scroll. Links to other servers or ordinary server pages still open in the browser. A link to a channel the user is not a member of shows an error instead of joining it.
- Images attached to messages are shown directly in channel history and in threads: JPEG, PNG, GIF (first frame), WebP, and BMP. The thumbnail uses the server preview; clicking opens an overlay and loads the original in the background. The overlay has zoom out/zoom in buttons, a percentage relative to the fitted size, a "Fit" reset, and mouse-wheel zoom; a zoomed image stays centered in the window and is moved by dragging with the grab cursor. The message context menu copies an attached image's original to the clipboard (scaled down to at most 4096 pixels on the longer side). Non-images are shown as a line with name and size. Images live only in process memory; the cache is bounded and cleared on logout.
- Attachments can be downloaded: non-images have a "Download" button, and the image viewer allows saving the original. The file is streamed to the OS downloads folder; existing files are not overwritten, a ` (1)` suffix is added on name collision. The saved path or an error is shown in the status bar.
- Files can be attached to a message: pick up to 10 files with the attach button next to Send, drag and drop files anywhere onto the mmzero window while a channel or thread is open (supported on X11, Windows, and macOS; Wayland file drag-and-drop is not available in the current windowing backend), or paste files or an image from the clipboard (`Ctrl+V` or **Paste** in the composer context menu) while the composer is focused. Uploads are streamed to the server, so large attachments do not have to fit in memory; the server's own file-size limit still applies. Pasted images are written to a private temporary directory and deleted when sent, removed, signed out, or when the app exits.
- Dark and light themes, font size, and window geometry are saved between launches.
- The About window shows the version and the independence disclaimer, points to the MIT license and the third-party notices shipped with release packages, and states that the window and tray icons are original designs.
- The window close button hides the app to the system tray; clicking the icon restores the window. When there are unread messages, the icon turns purple. The "Quit" item in the tray context menu exits the app.
- Cancellation of stale requests when switching teams, channels, and threads; local history is bounded.
- Network, authorization, and API errors are shown explicitly; when the session expires, the client returns to the sign-in form and clears session data. A server certificate that is not issued by a system-trusted CA but has a valid name and date is shown for explicit acceptance before the password is sent; the decision is remembered per server and can be removed in Settings.
- The password and session token are stored only in process memory and are not written to files or logs. They are wiped on sign-out and on a successful sign-in (best-effort: the UI text editor's undo buffer may retain copies until overwritten).
- On explicit sign-out from Mattermost and on app exit, the client attempts to terminate the server-side Mattermost session (`POST /users/logout`); the request is given a short timeout so it does not delay shutdown. Hiding the window to the tray does not end the session.

Inline images from Markdown are not loaded (their alt text is shown instead), and OpenGraph link previews, SSO, global message search, joining channels, inviting members to a newly created private channel, creating group DMs, and creating channels from plugins or templates, as well as a long-term history cache, are not yet implemented. Emoji skin-tone variants are not offered by the picker and render as the base image in messages; the bundled system set excludes country flags and a few newer Unicode sequences (those are left to the system font); the custom emoji list is capped at 2000 names per session, and unsupported reactions fall back to their shortcode text. The search field in the side panel only filters already-loaded conversations.

## Running from source

Rust 1.95 or newer is required. Windows 10 or newer is supported with the MSVC Rust toolchain. On macOS 13 or newer with Apple Silicon, install the Xcode command line tools first (`xcode-select --install`); the OpenGL framework comes from the system SDK.

```sh
cargo run
```

A Linux build needs the system libraries used by `winit`/`glutin`: usually X11 or Wayland and OpenGL. Ubuntu 22.04 or newer is supported; on Debian/Ubuntu:

```sh
sudo apt install libxkbcommon-dev libwayland-dev libx11-dev libgl1-mesa-dev \
  libxi-dev libxcursor-dev libxrandr-dev libxinerama-dev
```

Enter the server base URL, for example `https://chat.example.org`, a username, and a password. The client adds `/api/v4` itself; if the server is installed in a subdirectory, include it in the base URL, for example `https://example.org/mattermost`.

If no scheme is given, `https://` is used. Only `https://` servers are supported; an `http://` address is rejected.

## Release builds

Pushing a tag such as `v0.1.0` builds the release packages and attaches them to the GitHub Release. The tag must match the `version` in `Cargo.toml`, otherwise the workflow fails before building.

- `mmzero-<version>-linux-x86_64.tar.gz` — the binary plus `README.md`, `LICENSE`, and `THIRD-PARTY-NOTICES.txt`;
- `mmzero-<version>-windows-x86_64.zip` — the same for Windows;
- `mmzero-<version>-macos-arm64.zip` — `mmzero.app` plus the same three files;
- `SHA256SUMS` — checksums for all three archives.

`THIRD-PARTY-NOTICES.txt` is generated by `cargo-about` from the dependency graph and contains the license text and copyright notice of every third-party component embedded in the binary, including the fonts bundled by egui's `default_fonts` feature (SIL Open Font License, Ubuntu Font Licence, Hack, and the emoji/icon fonts). It is created only by the release workflow and is not stored in the repository.

The Linux package is built on Ubuntu 22.04 and supported on Ubuntu 22.04 and newer; it requires X11 or Wayland and OpenGL libraries at runtime. The Windows executable is supported on Windows 10 and newer, is built as a GUI application, and does not open a console window.

The macOS application is intended for macOS 13 and newer on Apple Silicon. It is built on macOS 27 with a deployment target of macOS 13, and the behavior is verified manually on macOS 27. The bundle is signed ad hoc and is not notarized, so the first launch of a freshly downloaded copy is stopped by Gatekeeper: open System Settings → Privacy & Security, find the mmzero notice, and choose "Open Anyway". Opening the `.app` from Terminal or `cargo run` from a source checkout is not affected.

Running the workflow manually (`workflow_dispatch`) builds the archives as workflow artifacts without publishing a release.

## Settings

The settings file is created on first save:

- Linux: `$XDG_CONFIG_HOME/mmzero.ini` or `~/.config/mmzero.ini`;
- Windows: `%APPDATA%\mmzero\mmzero.ini`;
- macOS: `~/Library/Application Support/mmzero/mmzero.ini`.

The `MMZERO_CONFIG` variable with an absolute path overrides the file location. On Unix the file is created with `0600` permissions; writes are atomic.

```ini
[server]
url=https://chat.example.org
username=alice
team_id=abc123def456

[UI]
FontSize=12
Theme=dark
NavWidthPercent=21
ReactionPickerWidth=400
ReactionPickerHeight=520
SendShortcut=ctrl_enter
UnreadOnTop=true
HideJoinLeave=false
SpellCheck=true
ShowTrayIcon=true
CloseToTray=true
LaunchMinimized=false
TrayIconTheme=system

[Notifications]
Enabled=true
ShowPreview=true
Sound=true
Attention=true

[Window]
Width=1180
Height=760
X=120
Y=80
Maximized=false
```

The password and token are not stored in the file. Comments in the file are not preserved when the app saves. `team_id` is the ID of the last opened team; on the next sign-in it is selected automatically if the user is still a member of it, otherwise the first available team opens. `FontSize` is limited to the range `6`–`48`; `Theme` accepts `dark` or `light`. The window is saved on exit; on the next launch its size, position, and maximized state are restored.

`NavWidthPercent` sets the width of the left panel as a percentage of the window width (allowed `5`–`65`). A new percentage is written when the panel width is changed with the mouse and applied on the next launch; resizing the window itself does not change the saved setting.

`ReactionPickerWidth` and `ReactionPickerHeight` store the size in logical pixels of the "Add reaction" window (minimum `240`×`280`). The window can be resized by dragging its bottom-right corner; a new size is written when the drag ends and is restored on the next launch, clamped to the current screen.

`SendShortcut` selects the key combination that sends a message: `enter`, `ctrl_enter` (the default), or `shift_enter`. The same combination also saves an edited message. With `enter`, Shift+Enter inserts a line break; with `ctrl_enter` or `shift_enter`, plain Enter does. `ctrl_enter` means Cmd+Enter on macOS. The current shortcut is shown in the Send button tooltip.

`UnreadOnTop` (`true`/`false`, default `true`) lists unread conversations first in the navigation list, sorted by time within the unread and read groups. When off, all conversations and threads are sorted strictly by their timestamp on every tab. It affects sorting only and never changes read state.

`HideJoinLeave` (`true`/`false`, default `false`) hides system messages about members joining, leaving, or being added to or removed from channels and teams in channel and thread history. Other system messages, such as channel header, purpose, or display-name changes, remain visible. The setting only affects rendering: hidden messages stay in the loaded history, so toggling the option takes effect immediately and no messages are re-fetched.

`SpellCheck` (`true`/`false`, default `true`) enables offline spell checking in the channel composer, thread replies, and message editing. Misspelled words are underlined with a red wavy line using the Windows Spell Checking API, macOS `NSSpellChecker`, or the system Enchant/Hunspell libraries on Linux. By default the language follows the current input language: on Windows the active keyboard layout, on macOS the current input source, and on Linux the active X11 keyboard layout or the system locale. In Settings, `Spell check language` lets you choose a specific language from the spellchecker languages installed in the OS, or keep `Follow input language`; the choice is stored as `[UI] SpellCheckLanguage` (empty means follow input language). URLs, `@mentions`, `:shortcodes:`, code spans/blocks, and words containing digits or underscores are skipped. The text is checked locally on a worker thread and is never sent anywhere. If the option is enabled and no system spell checker or dictionary for the selected language is available, Settings shows a red notice next to the checkbox.

`ShowTrayIcon` (`true`/`false`, default `true`) controls the tray icon on Windows and Linux and the menu-bar icon on macOS. The change takes effect after restarting mmzero; without a tray icon the close button quits instead of hiding the window. `CloseToTray` (default `true`) keeps mmzero running in the tray (the menu bar on macOS) when the window is closed. `LaunchMinimized` (default `false`) starts mmzero hidden in the tray or menu bar on the next start. `TrayIconTheme` selects the Windows/Linux tray icon color: `system` (the default; follow the app theme), `light`, or `dark`. The macOS menu-bar icon is always a monochrome template image. `TrayNoticeShown` is an internal flag recording whether the first-hide reminder has already been shown.

The tray icon shows a bottom-right numbered badge for unread direct and group messages and mentions, a dot for other unread activity, and a gray badge when every unread conversation is muted. The tooltip reports the number of unread conversations and mentions, for example `mmzero (3 unread, 2 mentions)`. Left-clicking the icon shows or hides the window; the tray menu contains Open mmzero or Minimize to Tray, Enable or Disable notifications, Settings, and Quit mmzero. The first time the window is hidden, the status bar records a reminder that mmzero is still running in the background.

On Windows the executable embeds the application icon (so taskbar pins show the mmzero icon) and registers its own AppUserModelID (`dev.tochlab.mmzero`) with the name `mmzero` and icon under `HKCU\Software\Classes\AppUserModelId\dev.tochlab.mmzero`; notifications therefore appear as mmzero rather than Windows PowerShell.

`[Notifications] Enabled` (default `true`) turns native desktop notifications on or off; the tray menu and the Settings window toggle the same value. `ShowPreview` (default `true`) includes the sender and message text; when off, notifications only say `New message` or `New reply`. `Sound` (default `true`) requests the system notification sound where the platform exposes a sound hint; `Attention` (default `true`) flashes the taskbar icon on Windows/Linux or bounces the Dock icon on macOS when the window is not focused. Notifications are not shown for the conversation that is already open while the window is active, for your own messages, for edits, or for system messages. Each channel's Mattermost desktop notification setting (`all`, `mention`, or `none`) is honored for replies and direct/group conversations; team-channel root posts notify only when they mention the user or use `@channel`/`@all`/`@here`, regardless of the channel level. `mention` means mentions and direct messages, and an unset value follows the channel's mute state for other notifications. Notifications from the same conversation are coalesced into one banner with a `N new messages` prefix where the platform allows the previous banner to be closed. Message text never appears in logs or in the settings file.

The theme, font size, send shortcut, unread-on-top sorting, hiding of join/leave messages, tray settings, and notification settings can be changed in the Settings window, opened from the `☰` menu in the chat list panel or on the sign-in screen. Invalid INI values are replaced with defaults with a warning in the bottom status bar; unknown sections and keys are preserved. If the settings file is damaged and later replaced, the original is first copied to `<path>.ini.bak`.

## Downloads

Attachments are saved to `~/Downloads` (on Windows — `%USERPROFILE%\Downloads`) or to the directory from `XDG_DOWNLOAD_DIR`; macOS uses `~/Downloads`. The `MMZERO_DOWNLOADS` variable with an absolute path or a path from the home directory (`~/Files`) overrides the folder. Downloads run in the background and do not block the UI; the file size is limited to 1 GiB. A download is aborted after a 30-second stall or after one hour in total, and at most 4 downloads run concurrently. Files are created with `0600` permissions on Unix. If the download fails, the incomplete file is removed.

## TLS and proxy

HTTP and WebSocket use the system root certificates. This allows connecting to a self-hosted Mattermost with a corporate CA installed in the OS store. If the server presents a certificate whose issuer is not trusted by the system, mmzero shows its subject, issuer, validity, and SHA-256 fingerprint and lets the user accept or reject it before sending credentials. Certificates with a wrong hostname, an expired or not-yet-valid date, or a broken encoding are rejected without an acceptance option. Accepting stores the certificate fingerprint for that exact origin in `[TLS] TrustedCertificates` in the settings file and retries the sign-in; a later certificate change, including one noticed during a running session, asks again and shows the previous fingerprint. Rejecting a certificate leaves the sign-in form without connecting, or ends the running session locally without contacting the server, clears session data, and returns to the sign-in form. The list of accepted certificates can be reviewed and cleared with `Forget` in Settings.

HTTP requests honor the system proxy configuration and the standard `HTTPS_PROXY`, `HTTP_PROXY`, and `NO_PROXY` environment variables. The WebSocket connection does not use a proxy and is established directly, so the server must be reachable without a proxy.

## Limitations

- Only one Mattermost server and one active session are supported at a time.
- While the window is hidden to the tray, the unread indicator keeps updating: the window shell keeps running the app logic without an egui pass, and on Wayland the native window is destroyed while hidden and recreated when the tray icon is clicked.
- On macOS the window is hidden to the menu bar: the close button and Cmd+W hide it and remove the Dock icon, and the menu-bar item brings it back. The application menu holds Quit (Cmd+Q), Close Window (Cmd+W), Settings (Cmd+,), and About; the menu-bar item menu holds Open mmzero, Settings, and Quit, so the app can be controlled while the window is hidden. The menu-bar icon is a monochrome template image with a dot for unread activity. The macOS build is not notarized (see Release builds).
- Images are cached only in memory: previews are limited to roughly 48 MiB of textures and 32 images, the overlay original to a single image. After logging out the cache is cleared; images are not saved between launches.
- Local history is limited to 2000 channel messages and 1000 thread replies; older messages are not cached between launches.
- Group DMs are shown as an MVP extension and are not a separate priority.
- GIF animation is not part of the current slice. Desktop notifications are delivered through the operating system; clicking a notification does not yet open the conversation, the per-user Mattermost desktop preference is not read (only per-channel settings are), and mentions are recognized for the Mattermost username and `@channel`/`@all`/`@here` (plus replies whose root post is loaded), not for custom mention keywords, first names, or nicknames.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --all-targets --locked
cargo deny check licenses bans sources
cargo about generate --fail about.hbs
```

`cargo deny` and `cargo about` need their tools installed ([`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny), [`cargo-about`](https://github.com/EmbarkStudios/cargo-about)). `deny.toml` rejects GPL/AGPL and other strong-copyleft dependencies, unknown registries or git sources, and wildcard requirements; `about.toml`/`about.hbs` additionally verify the license files of the bundled fonts. The `cargo about generate` command above prints the notices to standard output and fails on an unaccepted license; the release workflow writes the same content to `THIRD-PARTY-NOTICES.txt` and packages it. `cargo deny check` without `--offline` also queries the RustSec advisory database.

CI also checks that the project builds on the minimum supported Rust (1.95) with `cargo check --locked --all-targets` on Linux, and runs the same formatting, clippy, and test checks on Windows and on macOS 27 (GitHub's `xcode-27` arm64 runner). macOS-specific code can only be compiled on that runner.

The client does not log tokens, passwords, or message contents. Warnings about settings file issues are printed to stderr.
