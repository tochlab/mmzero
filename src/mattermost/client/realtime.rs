use super::*;
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

const MAX_WEBSOCKET_MESSAGE: usize = 1024 * 1024;

impl ApiClient {
    pub async fn connect_websocket(&self) -> Result<WebSocketStream, ApiError> {
        let mut socket_url = self.api_base.clone();
        socket_url
            .set_scheme("wss")
            .map_err(|_| ApiError::InvalidUrl("unsupported websocket scheme".to_owned()))?;
        socket_url = socket_url
            .join("websocket")
            .map_err(|error| ApiError::InvalidUrl(error.to_string()))?;
        let token = self.token.as_deref().ok_or(ApiError::Unauthorized)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_WEBSOCKET_MESSAGE))
            .max_frame_size(Some(MAX_WEBSOCKET_MESSAGE));
        let connector = Connector::Rustls(Arc::new(self.tls.config.clone()));
        let connection = tokio::time::timeout(
            CONNECT_TIMEOUT,
            tokio_tungstenite::connect_async_tls_with_config(
                socket_url.as_str(),
                Some(config),
                false,
                Some(connector),
            ),
        )
        .await
        .map_err(|_| ApiError::WebSocket("timed out connecting to websocket".to_owned()))?
        .map_err(|error| ApiError::WebSocket(error.to_string()))?;
        let mut socket = connection.0;
        let challenge = Zeroizing::new(
            serde_json::json!({
                "seq": 1,
                "action": "authentication_challenge",
                "data": { "token": token }
            })
            .to_string(),
        );
        socket
            .send(WsMessage::Text(challenge.as_str().into()))
            .await
            .map_err(|error| ApiError::WebSocket(error.to_string()))?;
        drop(challenge);

        let deadline = tokio::time::Instant::now() + AUTH_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(ApiError::WebSocket(
                    "timed out waiting for websocket authentication".to_owned(),
                ));
            }
            let incoming = tokio::time::timeout(remaining, socket.next())
                .await
                .map_err(|_| {
                    ApiError::WebSocket("timed out waiting for websocket authentication".to_owned())
                })?;
            match incoming {
                Some(Ok(WsMessage::Text(text))) => {
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                        continue;
                    };
                    if value.get("seq_reply").and_then(serde_json::Value::as_i64) == Some(1) {
                        if value
                            .get("status")
                            .and_then(|status| status.as_str())
                            .is_some_and(|status| status.eq_ignore_ascii_case("OK"))
                        {
                            return Ok(socket);
                        }
                        return Err(ApiError::Unauthorized);
                    }
                }
                Some(Ok(WsMessage::Ping(payload))) => {
                    socket
                        .send(WsMessage::Pong(payload))
                        .await
                        .map_err(|error| ApiError::WebSocket(error.to_string()))?;
                }
                Some(Ok(WsMessage::Close(frame))) => {
                    return Err(ApiError::WebSocket(format!(
                        "websocket closed during authentication: {frame:?}"
                    )));
                }
                Some(Err(error)) => {
                    return Err(ApiError::WebSocket(error.to_string()));
                }
                None => {
                    return Err(ApiError::WebSocket(
                        "websocket closed during authentication".to_owned(),
                    ));
                }
                _ => {}
            }
        }
    }
}
