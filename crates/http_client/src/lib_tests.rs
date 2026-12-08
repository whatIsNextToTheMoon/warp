use std::sync::atomic::{AtomicBool, Ordering};

use opentelemetry::trace::{TraceContextExt as _, TracerProvider as _};
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;
use tracing_subscriber::layer::SubscriberExt as _;

use super::*;

struct OptInProvider {
    enabled: AtomicBool,
    token: Option<&'static str>,
}

impl IapTokenProvider for OptInProvider {
    fn cached_token(&self) -> Option<String> {
        self.token.map(str::to_string)
    }

    fn routing_opt_in_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
}

#[test]
fn routing_opt_in_is_captured_at_builder_creation() {
    let provider = Arc::new(OptInProvider {
        enabled: AtomicBool::new(false),
        token: Some("test-iap-token"),
    });
    let mut client = Client::new();
    client.set_iap_token_provider(provider.clone());
    let url = "https://rtc.staging.warp.dev/api/v1/agent/events";

    let request = client.post(url).bearer_auth("app-token").build().unwrap();
    assert!(
        !request
            .wrapped
            .headers()
            .contains_key(iap::IAP_OPT_IN_HEADER)
    );
    provider.enabled.store(true, Ordering::Relaxed);
    let builder = client.post(url).bearer_auth("app-token");
    provider.enabled.store(false, Ordering::Relaxed);
    let request = builder.build().unwrap();
    assert_eq!(request.wrapped.headers()["x-warp-enable-iap"], "1");
    assert_eq!(request.wrapped.headers()[AUTHORIZATION], "Bearer app-token");

    let request = client.post(url).bearer_auth("app-token").build().unwrap();
    assert!(
        !request
            .wrapped
            .headers()
            .contains_key(iap::IAP_OPT_IN_HEADER)
    );
    assert_eq!(request.wrapped.headers()[AUTHORIZATION], "Bearer app-token");
    provider.enabled.store(true, Ordering::Relaxed);
    let request = client
        .get("https://example.com/stripe/webhook")
        .build()
        .unwrap();
    assert_eq!(request.wrapped.headers()[iap::IAP_OPT_IN_HEADER], "1");
    assert!(
        !request
            .wrapped
            .headers()
            .contains_key(iap::IAP_PROXY_AUTH_HEADER)
    );
}

#[test]
fn routing_opt_in_does_not_require_a_cached_token() {
    let mut client = Client::new();
    client.set_iap_token_provider(Arc::new(OptInProvider {
        enabled: AtomicBool::new(true),
        token: None,
    }));

    let request = client
        .get(ChannelState::server_root_url().into_owned())
        .build()
        .unwrap();

    assert_eq!(request.wrapped.headers()[iap::IAP_OPT_IN_HEADER], "1");
    assert!(
        !request
            .wrapped
            .headers()
            .contains_key(iap::IAP_PROXY_AUTH_HEADER)
    );
}

struct TestIapTokenProvider;

impl IapTokenProvider for TestIapTokenProvider {
    fn cached_token(&self) -> Option<String> {
        Some("test-iap-token".into())
    }
}

#[test]
fn external_client_omits_automatic_headers_and_preserves_signing_headers() {
    with_active_span(|| {
        let mut client = Client::new();
        client.set_iap_token_provider(Arc::new(TestIapTokenProvider));
        let url = format!(
            "{}/object?X-Amz-Signature=test%2Bsignature&x-id=PutObject",
            ChannelState::server_root_url()
        );
        let api_request = client.get(&url).build().unwrap().wrapped;
        assert!(
            api_request
                .headers()
                .contains_key(headers::WARP_OS_CATEGORY)
        );
        assert!(
            api_request
                .headers()
                .contains_key(headers::TRACE_LINK_HEADER)
        );
        assert!(
            api_request
                .headers()
                .contains_key(iap::IAP_PROXY_AUTH_HEADER)
        );

        let external_clients = [
            Client::new_external(),
            #[cfg(feature = "test-util")]
            Client::new_external_for_test(),
        ];
        for external_client in external_clients {
            let request = external_client
                .put(&url)
                .header("x-amz-checksum-crc32c", "EjRWeA==")
                .header(AUTHORIZATION, "AWS4-HMAC-SHA256 test-signature")
                .build()
                .unwrap()
                .wrapped;
            assert_eq!(request.url().as_str(), url);
            assert_eq!(request.headers().len(), 2);
            assert_eq!(request.headers()["x-amz-checksum-crc32c"], "EjRWeA==");
            assert_eq!(
                request.headers()[AUTHORIZATION],
                "AWS4-HMAC-SHA256 test-signature"
            );
        }
    });
}

/// Runs `f` with a real OpenTelemetry subscriber installed and a span entered,
/// so `Span::current()` resolves to a valid OTEL span context.
fn with_active_span<R>(f: impl FnOnce() -> R) -> R {
    let provider = SdkTracerProvider::builder().build();
    let tracer = provider.tracer("http_client-test");
    let subscriber =
        tracing_subscriber::registry().with(tracing_opentelemetry::layer().with_tracer(tracer));
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!("test-request");
        let _enter = span.enter();
        f()
    })
}

#[test]
fn injects_trace_link_header_when_span_active() {
    let (header, span_context) = with_active_span(|| {
        let header = current_trace_link_header();
        let span_context = tracing::Span::current()
            .context()
            .span()
            .span_context()
            .clone();
        (header, span_context)
    });

    assert!(span_context.is_valid());
    let header = header.expect("header should be present when a valid span is active");

    // W3C traceparent wire format: 00-<32 hex trace-id>-<16 hex span-id>-<2 hex flags>.
    let parts: Vec<&str> = header.split('-').collect();
    assert_eq!(parts.len(), 4, "unexpected header shape: {header}");
    assert_eq!(parts[0], "00");
    assert_eq!(parts[1], span_context.trace_id().to_string());
    assert_eq!(parts[2], span_context.span_id().to_string());
    assert_eq!(parts[1].len(), 32);
    assert_eq!(parts[2].len(), 16);
    assert_eq!(parts[3].len(), 2);
}

#[test]
fn omits_trace_link_header_when_no_span() {
    // No OTEL subscriber installed on this thread => no valid span context.
    let header = tracing::subscriber::with_default(
        tracing::subscriber::NoSubscriber::new(),
        current_trace_link_header,
    );
    assert!(header.is_none());
}

#[test]
fn request_carries_trace_link_header_on_warp_header_path() {
    // The header rides the same `include_warp_http_headers` gate as every other
    // X-Warp-* header (added only inside `add_warp_http_headers`), so building a
    // request through the client while a span is active carries it.
    let value = with_active_span(|| {
        let client = Client::new();
        let request = client
            .get("http://example.com/")
            .build()
            .expect("request should build");
        request
            .wrapped
            .headers()
            .get(headers::TRACE_LINK_HEADER)
            .map(|value| value.to_str().unwrap().to_string())
    });

    let value = value.expect("trace-link header should be added on the warp-header path");
    assert!(value.starts_with("00-"), "unexpected header value: {value}");
}

#[test]
fn local_only_http_rejects_cloud_before_request_hooks() {
    let mut client = Client::new();
    client.set_before_request_fn(Box::new(|_, _| panic!("cloud request reached send hook")));

    let error = futures::executor::block_on(client.get("https://app.warp.dev/graphql/v2").send())
        .err()
        .expect("cloud request must be rejected locally");

    assert!(error.is_builder(), "{error}");
}

#[test]
fn local_only_sse_rejects_cloud_without_reconnecting() {
    futures::executor::block_on(async {
        let client = Client::new();
        let mut events = client
            .get("https://rtc.app.warp.dev/api/v1/agent/events")
            .eventsource();
        assert!(matches!(events.next().await,
            Some(Err(reqwest_eventsource::Error::Transport(error))) if error.is_builder()));
        assert!(events.next().await.is_none());
    });
}

#[test]
fn local_only_http_keeps_loopback_requests_working() {
    let mut server = mockito::Server::new();
    let request = server
        .mock("GET", "/health")
        .with_body("ready")
        .expect(1)
        .create();
    let client = Client::from_client_builder(reqwest::Client::builder().no_proxy()).unwrap();

    let response =
        futures::executor::block_on(client.get(format!("{}/health", server.url())).send()).unwrap();
    assert_eq!(response.status(), http::StatusCode::OK);
    request.assert();
}

#[test]
fn local_only_redirect_cannot_reach_warp() {
    let mut server = mockito::Server::new();
    let request = server
        .mock("GET", "/redirect")
        .with_status(302)
        .with_header("location", "https://app.warp.dev/")
        .expect(1)
        .create();
    let client = Client::from_client_builder(reqwest::Client::builder().no_proxy()).unwrap();

    let error =
        futures::executor::block_on(client.get(format!("{}/redirect", server.url())).send())
            .err()
            .expect("redirect to Warp must be rejected");
    assert!(error.is_redirect(), "{error}");
    request.assert();
}

#[test]
fn local_only_redirect_keeps_unrelated_requests_working() {
    let mut server = mockito::Server::new();
    let redirect = server
        .mock("GET", "/redirect")
        .with_status(302)
        .with_header("location", "/health")
        .expect(1)
        .create();
    let destination = server
        .mock("GET", "/health")
        .with_body("ready")
        .expect(1)
        .create();
    let client = Client::from_client_builder(reqwest::Client::builder().no_proxy()).unwrap();

    let response =
        futures::executor::block_on(client.get(format!("{}/redirect", server.url())).send())
            .unwrap();
    assert_eq!(response.status(), http::StatusCode::OK);
    redirect.assert();
    destination.assert();
}

#[test]
fn local_only_url_filter_preserves_third_party_storage() {
    assert!(
        validate_request_url(
            &reqwest::Url::parse("https://storage.googleapis.com/warp-asset-bucket/file").unwrap()
        )
        .is_err()
    );
    assert!(
        validate_request_url(
            &reqwest::Url::parse("https://storage.googleapis.com/unrelated-bucket/file").unwrap()
        )
        .is_ok()
    );
    assert!(
        validate_request_url(&reqwest::Url::parse("https://api.openai.com/v1/responses").unwrap())
            .is_ok()
    );
}
