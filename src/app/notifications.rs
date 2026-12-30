use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use crate::state::PendingNotification;

const QUEUE_CAPACITY: usize = 16;
const MAX_ACTIVE: usize = 3;
const COALESCE_WINDOW: Duration = Duration::from_secs(10);

enum Message {
    Show(PendingNotification, u64),
    Clear,
    Shutdown,
}

struct Active {
    channel_id: String,
    count: usize,
    shown_at: Instant,
    handle: backend::NotificationHandle,
}

pub(super) struct NotificationWorker {
    sender: SyncSender<Message>,
    epoch: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
}

impl NotificationWorker {
    pub(super) fn new() -> Option<Self> {
        let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
        let epoch = Arc::new(AtomicU64::new(0));
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_epoch = Arc::clone(&epoch);
        let thread_shutdown = Arc::clone(&shutdown);
        std::thread::Builder::new()
            .name("mmzero-notifications".to_owned())
            .spawn(move || run(receiver, thread_epoch, thread_shutdown))
            .map_err(|error| {
                eprintln!("mmzero notification warning: failed to start the worker: {error}");
            })
            .ok()?;
        Some(Self {
            sender,
            epoch,
            shutdown,
        })
    }

    pub(super) fn send(&self, notification: PendingNotification) {
        let epoch = self.epoch.load(Ordering::Acquire);
        let _ = self.sender.try_send(Message::Show(notification, epoch));
    }

    pub(super) fn clear(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let _ = self.sender.try_send(Message::Clear);
    }
}

impl Drop for NotificationWorker {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.sender.try_send(Message::Shutdown);
    }
}

fn run(receiver: Receiver<Message>, epoch: Arc<AtomicU64>, shutdown: Arc<AtomicBool>) {
    let mut active = Vec::new();
    let mut backend = backend::Backend::new();
    let mut last_epoch = epoch.load(Ordering::Acquire);
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let Ok(message) = receiver.recv() else {
            break;
        };
        let current_epoch = epoch.load(Ordering::Acquire);
        if current_epoch != last_epoch {
            last_epoch = current_epoch;
            close_all(&mut backend, &mut active);
        }
        match message {
            Message::Shutdown => break,
            Message::Clear => {
                last_epoch = epoch.load(Ordering::Acquire);
                close_all(&mut backend, &mut active);
            }
            Message::Show(mut notification, message_epoch) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                if message_epoch != current_epoch {
                    continue;
                }
                show(&mut backend, &mut active, &mut notification);
            }
        }
    }
    close_all(&mut backend, &mut active);
}

fn show(
    backend: &mut backend::Backend,
    active: &mut Vec<Active>,
    notification: &mut PendingNotification,
) {
    let now = Instant::now();
    let count = if let Some(index) = active
        .iter()
        .position(|entry| entry.channel_id == notification.channel_id)
    {
        let previous = active.remove(index);
        backend.close(previous.handle);
        let count = if now.duration_since(previous.shown_at) < COALESCE_WINDOW {
            previous.count + 1
        } else {
            1
        };
        notification.body = coalesced_body(count, &notification.body);
        count
    } else {
        1
    };
    push(backend, active, notification, count, now);
    while active.len() > MAX_ACTIVE {
        let oldest = active.remove(0);
        backend.close(oldest.handle);
    }
}

fn push(
    backend: &mut backend::Backend,
    active: &mut Vec<Active>,
    notification: &PendingNotification,
    count: usize,
    now: Instant,
) {
    match backend.show(&notification.title, &notification.body, notification.sound) {
        Ok(handle) => active.push(Active {
            channel_id: notification.channel_id.clone(),
            count,
            shown_at: now,
            handle,
        }),
        Err(error) => {
            eprintln!("mmzero notification warning: failed to show a notification: {error}");
        }
    }
}

fn close_all(backend: &mut backend::Backend, active: &mut Vec<Active>) {
    for entry in active.drain(..) {
        backend.close(entry.handle);
    }
}

fn coalesced_body(count: usize, body: &str) -> String {
    if count > 1 {
        format!("{count} new messages\n{body}")
    } else {
        body.to_owned()
    }
}

#[cfg(target_os = "linux")]
mod backend {
    use std::collections::HashMap;

    use zbus::Variant;

    const DESTINATION: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const INTERFACE: &str = "org.freedesktop.Notifications";

    #[derive(Default)]
    pub(super) struct Backend {
        connection: Option<zbus::Connection>,
    }

    pub(super) struct NotificationHandle {
        id: u32,
    }

    impl Backend {
        pub(super) fn new() -> Self {
            Self::default()
        }

        pub(super) fn show(
            &mut self,
            title: &str,
            body: &str,
            sound: bool,
        ) -> Result<NotificationHandle, String> {
            let escaped_body = escape_body_markup(body);
            let result = zbus::block_on(self.show_on_bus(title, &escaped_body, sound));
            match result {
                Ok(id) => Ok(NotificationHandle { id }),
                Err(error) => {
                    self.connection = None;
                    Err(error.to_string())
                }
            }
        }

        async fn session(&mut self) -> zbus::Result<zbus::Connection> {
            if let Some(connection) = self.connection.as_ref() {
                return Ok(connection.clone());
            }
            let connection = zbus::Connection::session().await?;
            self.connection = Some(connection.clone());
            Ok(connection)
        }

        async fn show_on_bus(&mut self, title: &str, body: &str, sound: bool) -> zbus::Result<u32> {
            let connection = self.session().await?;
            match send_notify(&connection, title, body, sound).await {
                Ok(id) => Ok(id),
                Err(_) => {
                    self.connection = None;
                    let connection = self.session().await?;
                    send_notify(&connection, title, body, sound).await
                }
            }
        }

        pub(super) fn close(&mut self, handle: NotificationHandle) {
            let Some(connection) = self.connection.clone() else {
                return;
            };
            let result = zbus::block_on(async {
                connection
                    .call_method(
                        Some(DESTINATION),
                        PATH,
                        Some(INTERFACE),
                        "CloseNotification",
                        &(handle.id,),
                    )
                    .await
            });
            if result.is_err() {
                self.connection = None;
            }
        }
    }

    async fn send_notify(
        connection: &zbus::Connection,
        title: &str,
        body: &str,
        sound: bool,
    ) -> zbus::Result<u32> {
        let hints = notification_hints(sound);
        let actions: Vec<&str> = Vec::new();
        let reply = connection
            .call_method(
                Some(DESTINATION),
                PATH,
                Some(INTERFACE),
                "Notify",
                &("mmzero", 0u32, "", title, body, actions, hints, -1i32),
            )
            .await?;
        reply.body().deserialize()
    }

    pub(super) fn escape_body_markup(text: &str) -> String {
        let mut escaped = String::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                _ => escaped.push(ch),
            }
        }
        escaped
    }

    pub(super) fn notification_hints(sound: bool) -> HashMap<&'static str, Variant<'static>> {
        let mut hints = HashMap::new();
        if sound {
            hints.insert("sound-name", Variant::from("message-new-instant"));
        } else {
            hints.insert("suppress-sound", Variant::from(true));
        }
        hints
    }
}

#[cfg(not(target_os = "linux"))]
mod backend {
    #[cfg(windows)]
    use crate::windows::APP_USER_MODEL_ID;
    #[cfg(all(unix, not(target_os = "macos")))]
    use notify_rust::Hint;
    use notify_rust::Notification;

    pub(super) struct Backend;

    pub(super) struct NotificationHandle(notify_rust::NotificationHandle);

    impl Backend {
        pub(super) fn new() -> Self {
            Self
        }

        pub(super) fn show(
            &mut self,
            title: &str,
            body: &str,
            sound: bool,
        ) -> Result<NotificationHandle, String> {
            let _ = sound;
            let mut builder = Notification::new();
            builder.appname("mmzero").summary(title).body(body);
            #[cfg(windows)]
            builder.app_id(APP_USER_MODEL_ID);
            #[cfg(all(unix, not(target_os = "macos")))]
            if sound {
                builder.sound_name("message-new-instant");
            } else {
                builder.hint(Hint::SuppressSound(true));
            }
            builder
                .show()
                .map(NotificationHandle)
                .map_err(|error| error.to_string())
        }

        pub(super) fn close(&mut self, handle: NotificationHandle) {
            #[cfg(all(unix, not(target_os = "macos")))]
            handle.0.close();
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            {
                let NotificationHandle(handle) = handle;
                drop(handle);
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/app/notifications.rs"]
mod tests;
