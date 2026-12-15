use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::state::PendingNotification;

const QUEUE_CAPACITY: usize = 16;
const MAX_ACTIVE: usize = 3;
const COALESCE_WINDOW: Duration = Duration::from_secs(10);

enum Message {
    Show(PendingNotification),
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
    sender: Option<SyncSender<Message>>,
    thread: Option<JoinHandle<()>>,
}

impl NotificationWorker {
    pub(super) fn new() -> Option<Self> {
        let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
        let thread = std::thread::Builder::new()
            .name("mmzero-notifications".to_owned())
            .spawn(move || run(receiver))
            .map_err(|error| {
                eprintln!("mmzero notification warning: failed to start the worker: {error}");
            })
            .ok()?;
        Some(Self {
            sender: Some(sender),
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, notification: PendingNotification) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        let _ = sender.try_send(Message::Show(notification));
    }

    pub(super) fn clear(&self) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        let _ = sender.try_send(Message::Clear);
    }
}

impl Drop for NotificationWorker {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.try_send(Message::Shutdown);
        }
        self.thread.take();
    }
}

fn run(receiver: Receiver<Message>) {
    let mut active = Vec::new();
    while let Ok(message) = receiver.recv() {
        match message {
            Message::Shutdown => break,
            Message::Clear => close_all(&mut active),
            Message::Show(mut notification) => show(&mut active, &mut notification),
        }
    }
    close_all(&mut active);
}

fn show(active: &mut Vec<Active>, notification: &mut PendingNotification) {
    let now = Instant::now();
    if let Some(index) = active
        .iter()
        .position(|entry| entry.channel_id == notification.channel_id)
    {
        let previous = active.remove(index);
        close_handle(previous.handle);
        let count = if now.duration_since(previous.shown_at) < COALESCE_WINDOW {
            previous.count + 1
        } else {
            1
        };
        notification.body = coalesced_body(count, &notification.body);
        push(active, notification, count, now);
    } else {
        push(active, notification, 1, now);
    }
    while active.len() > MAX_ACTIVE {
        let oldest = active.remove(0);
        close_handle(oldest.handle);
    }
}

fn push(active: &mut Vec<Active>, notification: &PendingNotification, count: usize, now: Instant) {
    match backend::show(&notification.title, &notification.body, notification.sound) {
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

fn close_all(active: &mut Vec<Active>) {
    for entry in active.drain(..) {
        close_handle(entry.handle);
    }
}

fn close_handle(handle: backend::NotificationHandle) {
    backend::close(handle);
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

    use zbus::zvariant::Value;

    const DESTINATION: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const INTERFACE: &str = "org.freedesktop.Notifications";

    pub(super) struct NotificationHandle {
        id: u32,
        connection: zbus::Connection,
    }

    pub(super) fn show(title: &str, body: &str, sound: bool) -> Result<NotificationHandle, String> {
        let (id, connection) =
            zbus::block_on(show_on_bus(title, body, sound)).map_err(|error| error.to_string())?;
        Ok(NotificationHandle { id, connection })
    }

    async fn show_on_bus(
        title: &str,
        body: &str,
        sound: bool,
    ) -> zbus::Result<(u32, zbus::Connection)> {
        let connection = zbus::Connection::session().await?;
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
        let id: u32 = reply.body().deserialize()?;
        Ok((id, connection))
    }

    pub(super) fn notification_hints(sound: bool) -> HashMap<&'static str, Value<'static>> {
        let mut hints = HashMap::new();
        if sound {
            hints.insert("sound-name", Value::from("message-new-instant"));
        } else {
            hints.insert("suppress-sound", Value::from(true));
        }
        hints
    }

    pub(super) fn close(handle: NotificationHandle) {
        let NotificationHandle { id, connection } = handle;
        let _ = zbus::block_on(async {
            connection
                .call_method(
                    Some(DESTINATION),
                    PATH,
                    Some(INTERFACE),
                    "CloseNotification",
                    &(id,),
                )
                .await
        });
    }
}

#[cfg(not(target_os = "linux"))]
mod backend {
    #[cfg(all(unix, not(target_os = "macos")))]
    use notify_rust::Hint;
    use notify_rust::Notification;

    pub(super) struct NotificationHandle(notify_rust::NotificationHandle);

    pub(super) fn show(title: &str, body: &str, sound: bool) -> Result<NotificationHandle, String> {
        let _ = sound;
        let mut builder = Notification::new();
        builder.appname("mmzero").summary(title).body(body);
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

    pub(super) fn close(handle: NotificationHandle) {
        #[cfg(all(unix, not(target_os = "macos")))]
        handle.0.close();
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            let NotificationHandle(handle) = handle;
            drop(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::coalesced_body;

    #[test]
    fn coalesced_bodies_prefix_the_message_count() {
        assert_eq!(coalesced_body(1, "Alice: hi"), "Alice: hi");
        assert_eq!(coalesced_body(3, "Alice: hi"), "3 new messages\nAlice: hi");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_notification_hints_select_sound_or_suppression() {
        let with_sound = super::backend::notification_hints(true);
        assert!(matches!(
            with_sound.get("sound-name"),
            Some(zbus::zvariant::Value::Str(name)) if name.as_str() == "message-new-instant"
        ));
        assert!(!with_sound.contains_key("suppress-sound"));
        let muted = super::backend::notification_hints(false);
        assert!(matches!(
            muted.get("suppress-sound"),
            Some(zbus::zvariant::Value::Bool(true))
        ));
        assert!(!muted.contains_key("sound-name"));
    }
}
