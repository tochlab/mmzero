use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use notify_rust::{Hint, Notification, NotificationHandle};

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
    handle: NotificationHandle,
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
    let mut builder = Notification::new();
    builder
        .appname("mmzero")
        .summary(&notification.title)
        .body(&notification.body);
    #[cfg(all(unix, not(target_os = "macos")))]
    if notification.sound {
        builder.sound_name("message-new-instant");
    } else {
        builder.hint(Hint::SuppressSound(true));
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    if !notification.sound {
        builder.hint(Hint::SuppressSound(true));
    }
    match builder.show() {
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

fn close_handle(handle: NotificationHandle) {
    #[cfg(all(unix, not(target_os = "macos")))]
    handle.close();
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    drop(handle);
}

fn coalesced_body(count: usize, body: &str) -> String {
    if count > 1 {
        format!("{count} new messages\n{body}")
    } else {
        body.to_owned()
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
}
