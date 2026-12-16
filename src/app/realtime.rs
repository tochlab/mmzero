use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::Semaphore;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use crate::mattermost::{ApiClient, ApiError, Post, RealtimeEvent, parse_realtime_event};
use crate::state::UiEvent;

use super::App;
use super::events::{AppEvent, EventSender, TaskKind};

const MAX_REALTIME_BACKOFF: Duration = Duration::from_secs(30);

const REALTIME_STABLE_CONNECTION: Duration = Duration::from_secs(30);

const WEBSOCKET_READ_TIMEOUT: Duration = Duration::from_secs(90);
const HYDRATION_PARALLELISM: usize = 4;
const MAX_PENDING_HYDRATIONS: usize = 64;

impl App {
    pub(super) fn start_realtime(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let _ = self.realtime_stop.send(true);
        let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);
        self.realtime_stop = stop_tx;
        let events = self.sender();
        let hydration = Arc::new(Semaphore::new(HYDRATION_PARALLELISM));
        let hydration_queue = Arc::new(Semaphore::new(MAX_PENDING_HYDRATIONS));
        self.spawn_task(TaskKind::Realtime, async move {
            let mut had_connection = false;
            let mut reconnect_delay = Duration::from_secs(1);
            loop {
                if *stop_rx.borrow() {
                    return;
                }
                let connection = tokio::select! {
                    _ = stop_rx.changed() => return,
                    result = api.connect_websocket() => result,
                };
                let mut socket = match connection {
                    Ok(socket) => socket,
                    Err(ApiError::Unauthorized) => {
                        events.send(UiEvent::WebSocketDisconnected {
                            message: "Mattermost session expired".to_owned(),
                            unauthorized: true,
                        });
                        return;
                    }
                    Err(error) => {
                        if let Some(certificate) = api.take_untrusted_certificate() {
                            events.send_app(AppEvent::UntrustedCertificate(certificate));
                            return;
                        }
                        events.send(UiEvent::WebSocketDisconnected {
                            message: error.to_string(),
                            unauthorized: false,
                        });
                        if wait_or_stop(&mut stop_rx, with_jitter(reconnect_delay)).await {
                            return;
                        }
                        reconnect_delay = (reconnect_delay * 2).min(MAX_REALTIME_BACKOFF);
                        continue;
                    }
                };
                events.send(UiEvent::WebSocketConnected {
                    reconnect: had_connection,
                });
                had_connection = true;

                let connected_at = tokio::time::Instant::now();
                let mut close_reason = None;
                loop {
                    let incoming = tokio::select! {
                        _ = stop_rx.changed() => return,
                        message = tokio::time::timeout(WEBSOCKET_READ_TIMEOUT, socket.next()) => {
                            match message {
                                Ok(message) => message,
                                Err(_) => {
                                    close_reason = Some(
                                        "WebSocket read timed out".to_owned(),
                                    );
                                    break;
                                }
                            }
                        },
                    };
                    match incoming {
                        Some(Ok(WsMessage::Text(text))) => match parse_realtime_event(&text) {
                            Some(RealtimeEvent::Posted(post)) => {
                                hydrate_post(
                                    api.clone(),
                                    events.clone(),
                                    hydration.clone(),
                                    hydration_queue.clone(),
                                    stop_rx.clone(),
                                    post,
                                    false,
                                );
                            }
                            Some(RealtimeEvent::PostEdited(post)) => {
                                hydrate_post(
                                    api.clone(),
                                    events.clone(),
                                    hydration.clone(),
                                    hydration_queue.clone(),
                                    stop_rx.clone(),
                                    post,
                                    true,
                                );
                            }
                            Some(RealtimeEvent::PostDeleted {
                                post_id,
                                channel_id,
                                root_id,
                            }) => {
                                events.send(UiEvent::PostDeleted {
                                    post_id,
                                    channel_id,
                                    root_id,
                                });
                            }
                            Some(RealtimeEvent::ChannelsChanged) => {
                                events.send(UiEvent::ChannelsChanged);
                            }
                            Some(RealtimeEvent::ReactionAdded(reaction)) => {
                                events.send(UiEvent::ReactionChanged {
                                    reaction,
                                    added: true,
                                });
                            }
                            Some(RealtimeEvent::ReactionRemoved(reaction)) => {
                                events.send(UiEvent::ReactionChanged {
                                    reaction,
                                    added: false,
                                });
                            }
                            Some(RealtimeEvent::CustomEmojiAdded(emoji)) => {
                                events.send(UiEvent::CustomEmojiAdded(emoji));
                            }
                            Some(RealtimeEvent::UserAdded { user_id }) => {
                                events.send(UiEvent::UserAdded { user_id });
                            }
                            Some(RealtimeEvent::UserRemoved { user_id }) => {
                                events.send(UiEvent::UserRemoved { user_id });
                            }
                            Some(RealtimeEvent::ThreadsChanged) => {
                                events.send(UiEvent::ThreadsChanged);
                            }
                            Some(RealtimeEvent::FavoritesChanged) => {
                                events.send(UiEvent::FavoritesChanged);
                            }
                            Some(RealtimeEvent::StatusChanged { user_id, status }) => {
                                events.send(UiEvent::UserStatusChanged { user_id, status });
                            }
                            Some(RealtimeEvent::CustomStatusUpdated {
                                user_id,
                                custom_status,
                            }) => {
                                events.send(UiEvent::UserCustomStatusChanged {
                                    user_id,
                                    custom_status,
                                });
                            }
                            None => {}
                        },
                        Some(Ok(WsMessage::Ping(payload))) => {
                            if socket.send(WsMessage::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(WsMessage::Close(_))) | None => break,
                        Some(Err(error)) => {
                            close_reason = Some(error.to_string());
                            break;
                        }
                        _ => {}
                    }
                }

                events.send(UiEvent::WebSocketDisconnected {
                    message: close_reason.unwrap_or_else(|| "connection closed".to_owned()),
                    unauthorized: false,
                });
                if connected_at.elapsed() >= REALTIME_STABLE_CONNECTION {
                    reconnect_delay = Duration::from_secs(1);
                }
                if wait_or_stop(&mut stop_rx, with_jitter(reconnect_delay)).await {
                    return;
                }
                reconnect_delay = (reconnect_delay * 2).min(MAX_REALTIME_BACKOFF);
            }
        });
    }
}

fn hydrate_post(
    api: ApiClient,
    events: EventSender,
    hydration: Arc<Semaphore>,
    queue: Arc<Semaphore>,
    mut stop: tokio::sync::watch::Receiver<bool>,
    mut post: Post,
    edited: bool,
) {
    let Ok(queue_permit) = queue.try_acquire_owned() else {
        if post.username.is_empty() {
            post.username = crate::mattermost::UNKNOWN_USER.into();
        }
        events.send(UiEvent::WebSocketPost { post, edited });
        return;
    };
    tokio::spawn(async move {
        let _queue_permit = queue_permit;
        if *stop.borrow() {
            return;
        }
        let permit = tokio::select! {
            _ = stop.changed() => return,
            permit = hydration.acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => return,
            },
        };
        let _permit = permit;
        let result = tokio::select! {
            _ = stop.changed() => return,
            result = api.hydrate_post(post.clone()) => result,
        };
        match result {
            Ok(post) => events.send(UiEvent::WebSocketPost { post, edited }),
            Err(error) if error.is_unauthorized() => {
                events.send(UiEvent::WebSocketDisconnected {
                    message: error.to_string(),
                    unauthorized: true,
                });
            }
            Err(error) => {
                if post.username.is_empty() {
                    post.username = crate::mattermost::UNKNOWN_USER.into();
                }
                events.send(UiEvent::WebSocketPost { post, edited });
                events.send(UiEvent::RealtimeWarning {
                    message: format!("could not load the message author: {error}"),
                });
            }
        }
    });
}

async fn wait_or_stop(stop: &mut tokio::sync::watch::Receiver<bool>, delay: Duration) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(delay) => false,
        _ = stop.changed() => true,
    }
}

fn with_jitter(delay: Duration) -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let jitter = Duration::from_millis(u64::from(nanos % 500));
    (delay + jitter).min(MAX_REALTIME_BACKOFF + Duration::from_millis(500))
}
