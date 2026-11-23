# mmchat Development Guide

## Project goals

`mmchat` is an alternative Mattermost GUI client written in Rust. The project priorities are:

1. Reliable and predictable behavior during long-running sessions.
2. Low memory, CPU, and network usage.
3. A cross-platform architecture: Linux first, then Windows 10 and newer; Android may be considered later.
4. Compatibility with the current Mattermost API and correct handling of server and network errors.

## Repository workflow and product decisions

- `AGENTS.md` is tracked project documentation, not an immutable external file. Update it as rules, architecture, the code map, or known pitfalls change. Preserve such changes and include this file in the final diff when modified.
- Follow the existing code style and structure. Do not add dependencies without justification.
- Keep code comment-free: do not add comments or documentation comments, and remove existing comments from code and build configuration.
- Before making major architectural changes, choosing an async runtime or storage system, or adding authentication methods, present the options and get the project owner's agreement.
- Agreed decisions: GUI framework — egui/eframe; initial sign-in method — username/password; notifications in the first version — in-app only.
- Agreed MVP scope: one Mattermost server per app run; the user enters the base URL and the client adds the API path; navigation among teams, channels the user belongs to, and direct messages (group DMs are out of scope for now); message history in pages of 50 with older-message pagination; unread status shown only through in-app indicators, with no banners or sounds; async networking with Tokio, HTTP with reqwest, and WebSockets with tokio-tungstenite.
- In the first Linux MVP, do not persist the password or token. Keep the token only in process memory and require sign-in again after restart. Defer system credential storage until target Linux environments have been evaluated separately.
- Use Mattermost's server-side read state so it stays synchronized with other clients. The MVP supports text messages and basic thread viewing and replies. Channel search/joining and group DMs are out of scope.
- Mark a channel as read only after the user has scrolled to the latest messages and the app window is active (visible, not minimized, and focused). Apply the same requirement to thread read state. Messages in an open chat remain unread while the window is inactive. MVP thread replies are text-only.
- The first vertical slice is server connection, sign-in, team and channel selection, history loading, and sending a text message. The project owner has approved this implementation plan.
- Long-term local history caching has not been decided. Do not add a database or persistent message storage without separate approval.
- Keep application logic independent of any particular platform or GUI so the core can be reused on Linux, Windows, and potentially Android.
- Never commit secrets, access tokens, passwords, or real Mattermost data. Use secure credential storage once it has been designed.
- Do not assume API capabilities. Consult the [official Mattermost API documentation](https://docs.mattermost.com/api) and handle server versions, pagination, rate limits, and errors correctly.

## Implementation requirements

- Prefer simple solutions with low resource costs and predictable behavior.
- Network operations must not block the UI. Cancel unnecessary requests and prevent unbounded accumulation of events or messages in memory.
- Separate transport/API, application state, and presentation where appropriate for the chosen stack.
- Handle input, authentication, network, and API errors explicitly. Do not hide failures or panic on ordinary invalid input.
- Protect privacy: never log tokens, passwords, or message contents.
- Add tests for business logic and edge cases. Keep network integration tests isolated from real accounts and use mocks where practical.
- NEVER hardcode API keys, tokens, passwords, or other secrets in source code.

## Validation

Before finishing changes, run the appropriate checks, at minimum:

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
```

If a check cannot be run, state why and which checks were completed. When changing dependencies, verify that they support the target platforms and do not add unjustified weight.

## Proposed project milestones

The agreed first-version target is one server, team switching, channels the user belongs to, direct messages (no group DMs), history in pages of 50 with older-message pagination, text messages and thread replies, real-time updates, server-side read state, and in-app unread indicators (no banners or sounds). Channel search/joining is out of scope. The GUI stack is egui/eframe; initial sign-in is username/password; the user enters the base URL; passwords and tokens are not persisted between runs. Networking uses Tokio, reqwest, and tokio-tungstenite. Long-term local caching has not been decided.

1. Confirm the implementation plan and verify that egui/eframe builds on the target Linux environments.
2. Establish the app structure and a testable core: base URL, username/password sign-in, an in-memory-only token, models, pagination, and typed errors.
3. Implement the Linux vertical slice: connection/sign-in form, team and joined-channel lists, history, and sending text messages.
4. Add direct-message navigation and threads (viewing and text replies), with history in pages of 50 and older-message pagination.
5. Add WebSocket events, robust reconnection, and server-side read-state updates when the user reaches the latest messages; show local unread indicators.
6. Measure resource usage and improve accessibility and UX; then verify builds and behavior on Windows 10 and newer.
7. Evaluate Android as a separate milestone, including mobile UX, builds, and notifications.

## Code map

- `src/main.rs` — entry point: crate modules, settings loading, default window size, creation of the Tokio runtime (2 worker threads), and eframe startup through `app::App::new`.
- `src/mattermost.rs` — transport and API: base URL, sign-in, paginated loading, WebSocket, streaming attachment downloads, and typed errors. Keep changes here separate from the presentation layer.
- `src/state.rs` — `AppState`, `Action`, `UiEvent`, generations for canceling stale requests, server read state, muted channels, pinned-message state, and window activity state.
- `src/state/pinned.rs` — pinned-list results and jump windows: newest-first pinned ordering, replacing history with a window around a pinned post, and marking that history as not latest.
- `src/preview.rs` — `PreviewCache` and `CachedPreview`: the latest message preview shown under a conversation name (pure state, with no GUI dependency).
- `src/app.rs` — eframe shell: `App`, `App::new`, and the frame cycle (`logic`/`ui`/`on_exit`). At the start of `logic`, update `AppState` window activity before processing events. Also owns egui-file-dialog, `attachment_picker`, and the selected-attachment map. Methods are split into separate `impl App` blocks in the modules below.
- `src/app/events.rs` — receives `UiEvent`, task registry (`TaskKind`, `Tasks`), cancellation and operation tracking, `Action` dispatch, selected-file merging, and temporary image cleanup after sending.
- `src/app/session.rs` — sign-in/sign-out and all outgoing requests: teams, history, threads, pinned messages, post pinning, message jumps, read state, and message sending (upload files first, then create the post).
- `src/app/realtime.rs` — WebSocket loop, reconnection with backoff, and loading missing message authors.
- `src/app/navigation.rs` — conversation list, search field with clear control, direct-chat avatars, filters, keyboard cursor, channel mute context menu, and panel geometry.
- `src/app/chat.rs` — channel history, pinned-messages panel, thread screen, composer, message card, author profile card, context menu, attachment chips, and temporary PNGs for clipboard images.
- `src/app/profiles.rs` — bounded cache for author profile cards: hover-triggered lookups, concurrent-request limit, retry cooldown, and eviction.
- `src/app/chrome.rs` — header, sign-in form, theme, fonts, settings persistence, and window geometry.
- `src/ui.rs` — keyboard scrolling, text input, composer panel ID, and clipboard image insertion.
- `src/settings.rs` — INI reading, validation, and atomic writing.
- `src/download.rs` — downloads directory, safe non-overwriting filenames, and streaming attachment saves.
- `src/avatar.rs` — shared avatar initials/colors and the circular user-avatar widget backed by `ImageCache`.
- `src/display.rs` — channel/team labels and time formatting.
- `src/images.rs` — bounded in-memory image cache: preview/original/user-avatar keys, texture LRU, download and decode limits, and attachment size calculations.
- `src/markdown.rs` — basic message formatting.
- `src/tray.rs` — system tray: icon, show/quit menu, and unread indicator; built on Windows, stubbed on Linux.
- `src/app/images.rs` — background image loading for attachments and user avatars, visible-image queue, and full-screen viewer for originals.
- `src/app/download.rs` — starts background attachment downloads and reports results in the status line.

## Known pitfalls

1. **Panel width in a narrow window.** `Panel` lays out its frame according to `min_size`, even when the window is narrower; its `rect` can then extend beyond the clip rect, leaving a gap between panels. `min_size`, `max_size`, and `default_size` must not exceed the window width (see `navigation_panel_width`).
2. **Right-to-left layout can push text to the right.** A conversation row uses `right_to_left` to place the time and badge on the right, but the title must be laid out inside a nested `left_to_right` layout. The regression test is `conversation_title_starts_at_the_left_edge`.
3. **Long titles can expand the panel.** The panel uses `TextWrapMode::Truncate`; use `Label::truncate()` for explicit truncation.
4. **In egui 0.37, a panel ID is a salt on the root `Ui`, not a pre-hashed `Id`.** `Panel::left("navigation")` stores `PanelState` and its resize handle under `ctx.viewport_id().root_ui_id().with_salt(IdSalt::new("navigation"))` (the handle uses `.with("__resize")`). The old `egui::Id::unique("navigation")` produces a different key: `rescale_panels_on_window_resize` then removes nothing, the panel stops scaling with the window, `read_response` for resizing is always `None`, and the user-set width is not saved. The same formula is needed for the composer (`ui::composer_panel_id`); see the regression test in `navigation.rs`.
5. **Up/down arrows are already used for scrolling** (`ui::keyboard_scroll`, `ui::keyboard_scroll_in`). Handle conversation-list navigation at the start of `show_navigation` with `consume_key`, or scrolling will consume the keys first. Leave `PageUp`/`PageDown` to scrolling. Navigation is active when the pointer is over the list or the list has focus (`conversation_list_id`); `text_input_has_focus` distinguishes the list from input fields.
6. **`ui.id()` is not a widget ID.** In the widget stack, a `Ui` is registered under `unique_id()`, so `ctx.read_response(ui.id())` always returns `None`. To paint a row background, reserve a `Shape::Noop` first and call `painter().set(...)` after obtaining the response in the same frame. This makes hover visible immediately rather than one frame later.
7. **`ThreadWidthPercent` is obsolete but retained.** It remains in `settings.rs` and `README.md`, although the thread no longer uses a side panel and instead opens as a separate screen. The setting is unused; remove it carefully so old settings files remain readable.
8. **Load images only for visible cards.** `image_attachment` first reserves space from `FileInfo` metadata, then checks `ui.clip_rect().intersects(rect.expand(160.0))`. Do not remove this check: `ScrollArea` lays out every message, and without it opening a channel with hundreds of photos would trigger a flood of downloads. For off-screen cards, use `ImageCache::peek`, not `slot`; `slot` updates the LRU and off-screen textures could evict visible ones. While the full-screen viewer is open, `message_card` receives `load_images = false`: cards behind the modal must not start downloads or update the LRU. When opening the viewer, cancel the old preview queue or it may delay loading the original.
9. **`ImageCache` is not a general HTTP cache.** It has a separate semaphore allowing 3 concurrent downloads, an LRU for textures, and strict byte limits. The overlay's original image is not added to the shared cache and is deleted when the viewer closes. When canceling tasks, remove their abort handles from `loading`, or the `pending` queue can become permanently blocked. Semaphore permits are released through `ImagePermit`, which calls `ctx.request_repaint()` on drop: a task can be canceled during HTTP or `spawn_blocking`, and without a repaint the image queue may wait for more user input.
10. **The image overlay owns Esc.** In `App::ui`, intercept the key before `show_thread_screen`; otherwise a single press closes both the viewer and the thread underneath it.
11. **A modal blocks the mouse, not the keyboard.** `egui::Modal` does not prevent background panels from calling `consume_key`: arrows, Enter, and `/` can still work through the dimming layer. Check `ui::keyboard_available(ui)` before consuming keys; this also applies to `ui::keyboard_scroll`.
12. **Thread lists arrive without `metadata.files`.** `users/{id}/teams/{team}/threads` usually returns only `file_ids`, so thread roots are hydrated with a separate request. `preview::summary` treats non-empty `file_ids` as an attachment until metadata is available.
13. **An open chat is not necessarily visible to the user.** Do not infer read state only from the selected channel or scroll position. `App::logic` must update `AppState::window_active` before `drain_events()`, taking focus/minimized state and tray hiding (`window_hidden`) into account. Channel and thread read marking, local accounting of realtime messages, and unread-snapshot cleanup depend on this state. Keep these checks consistent and cover them with tests.
14. **eframe is built with `default-features = false`.** Features are listed manually in `Cargo.toml`, so it is easy to lose a required feature during an upgrade. Opening browser links (`ui.hyperlink_to` → `OutputCommand::OpenUrl`) requires the `links` feature (→ `egui-winit/links` → the `webbrowser` crate). Without it, egui-winit silently logs “Cannot open url - feature \"links\" not enabled,” and chat links stop opening (a regression during the eframe 0.31 → 0.37 upgrade). Clipboard image insertion (`Event::PasteImage`) requires `clipboard`, accessibility support (screen readers) requires `accesskit`, and system fallback fonts require `system_fonts`. Without `system_fonts`, the bundled Ubuntu-Light/Hack fonts lack arrows, `●/○`, `☼/☾`, and emoji, so buttons and badges render as tofu; eframe's system provider automatically selects an appropriate installed font (fontconfig/DirectWrite/CoreText). When upgrading eframe, compare the manual feature list with eframe's default features and document deviations deliberately.
15. **The composer panel does not shrink automatically.** The height of `Panel::bottom` is stored in `PanelState`. If the attachment-chip row disappears (for example, after removing the last file or switching teams), call `ui::reset_composer_panel_height`, or an empty strip will remain above the input until the next send.
16. **Temporary clipboard images are private and may survive a crash.** They are written to `pasted_image_dir` with a random suffix and `0700`/`0600` permissions, and opened with `create_new` to prevent symlink attacks. Only delete paths inside this directory (`delete_pasted_image`); never touch user files. Clean up after a successful send, chip removal, team switch, exit, and sign-out. Files left by a process crash remain in `/tmp`.
17. **File selection is bound to a composer key.** `attachments` is indexed by `channel:<id>` / `thread:<channel>:<root>`, while `attachment_picker` stores the key and generation. Apply picker results only if `App::current_composer_key` still matches: modals do not block the keyboard, so the conversation can change while a dialog is open. Enforce the limit (`chat::MAX_ATTACHMENTS`) both in the dialog (`max_selections`) and when merging/inserting; discard directories returned by `PickMultiple` before sending.
18. **Pinning `dtolnay/rust-toolchain` to a commit can pin the Rust version.** There are two kinds of action commits: commits from the `stable` branch support the `toolchain` input (default `stable`), while commits from version branches (`1.88`, `1.95.0`, etc.) are generated with a hardcoded `env: toolchain: <version>` and do not have a `toolchain` input. If an MSRV job uses an old `1.88` commit and sets `with: toolchain: 1.95.0`, GitHub silently ignores the unknown input and installs 1.88, causing `cargo` to fail on `rust-version`. For MSRV, use the same pinned stable-action commit as the other checks, plus `with: toolchain: 1.95.0`.
19. **The app window cannot be hidden on Wayland.** `ViewportCommand::Visible(false)` is translated by egui-winit to `window.set_visible(false)`, which is a no-op in winit/Wayland (`// Not possible on Wayland`). So are `Visible(true)`, `Focus`, and restoring from `Minimized(false)` (`// You can't unminimize the window on Wayland`). The client also cannot determine whether the window is minimized (`is_minimized()` returns `None`). Therefore, on Wayland, closing to the tray minimizes the window via `Minimized(true)` (`hide_to_tray_command` in `app.rs`); clicking the tray icon cannot restore it—the user must restore it through the taskbar, after which `App::logic` clears `window_hidden` when focus returns. Backend detection (`running_on_wayland`) mirrors winit's choice: non-empty `WAYLAND_DISPLAY`/`WAYLAND_SOCKET` means Wayland; otherwise X11. Do not use `Visible(false)` to hide the window on Wayland.
20. **Mention autocomplete belongs to the composer/UI layer.** `ui::composer_row_with_mentions` uses the editor's character cursor and replaces the entire `@token` (including text to the right of the cursor); keep its keyboard handling ahead of general key consumers and guard it behind `keyboard_available`. User profiles load asynchronously through `ApiClient::mention_users`; tag results with the login generation and mention generation, cancel stale requests on conversation changes, and bound member pages/results. For thread replies use the source channel's member list. Selecting inserts Mattermost's `@username ` syntax, not a display name.
21. **Context menus suppress secondary pointer events globally.** `SelectionCapture::input_hook` removes right-button events before egui label selection can alter the selection. Code that opens or dismisses message or conversation menus must use the captured secondary-click position instead of relying only on `InputState::pointer.any_click()`. Clear a thread menu when its owning thread closes, and only enable `Open thread` for root posts.
22. **Mute is Mattermost's server-side `mark_unread=mention`.** There is no separate mute field: `channel/{id}/members/{user_id}/notify_props` is updated, and other clients see the same state. Muted channels still show mention badges. `unread_snapshot` collects muted channels from all teams, realtime unread accounting consults `AppState::is_channel_muted`, and threads use `UserThread::is_unread_for`. Do not hide mention counts or skip read-state updates for muted channels; the unread indicator is the only thing that changes.
23. **Jumping to a pinned message can leave history non-contiguous.** `posts.latest_loaded` is false after `/channels/{id}/posts?before|after` replaces the history with a window around the target: do not insert realtime roots into that window, do not run the latest-page refresh, and do not mark the channel read just because the window's bottom is reached. The `↓ Latest messages` button must reload page 0, not merely scroll, when `latest_loaded` is false. Pinning itself is `POST /posts/{id}/pin|unpin`; `post_edited` events can change `is_pinned`, so refresh an open pinned panel from the server rather than guessing locally. Pinned metadata is fetched for every selected channel so the header button exists only when the channel has pinned posts: `PinnedState.loaded` distinguishes “fetched and empty” from “not fetched yet”, and closing/hiding the panel must keep that metadata while team/session resets clear it.
24. **User avatars reuse the attachment image cache.** `FileVariant::UserAvatar` and `ImageKey::user_avatar` put the user ID in `file_id`; `ImageKey::texture_name` keeps avatar and file textures distinct. Avatar requests must be limited to visible cards, use `avatar::text`/`avatar::color` while missing or failed, and treat a missing custom image as a normal condition rather than a session error. Mattermost answers `/users/{id}/image` with a generated default image (HTTP 200) when the user has no custom avatar: either without an `ETag` or with `ETag: 0` when the default was stored at account creation. `ApiClient::user_avatar_bytes` discards both as `None`; only a non-zero `ETag` means a real uploaded avatar. Avatar updates are deliberately ignored while the cache is alive, and the profile image is loaded only on demand, not during login or channel loading. Only one-to-one direct channels use the other participant's user ID (`direct_avatar_user_id`); group chats and team channels keep the existing channel-initials avatar.
