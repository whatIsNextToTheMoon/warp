use super::*;

#[tokio::test]
async fn local_only_websocket_rejects_warp_before_connecting() {
    let result = WebSocket::connect("wss://rtc.app.warp.dev/graphql", []).await;
    let error = result.err().expect("Warp websocket must be rejected");
    assert_eq!(
        error.to_string(),
        "Warp cloud services are disabled in this build"
    );
}

#[tokio::test]
async fn local_only_websocket_preserves_loopback_connections() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = async move {
        let (stream, _) = listener.accept().await.unwrap();
        async_tungstenite::tokio::accept_async(stream)
            .await
            .unwrap()
    };
    let (server, client) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        futures::future::join(server, WebSocket::connect(url.as_str(), [])),
    )
    .await
    .expect("loopback handshake timed out");
    assert!(client.is_ok());
    drop(server);
}
