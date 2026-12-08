use cloud_object_client::MockObjectClient;
use warpui::App;

use super::*;

#[test]
fn local_only_listener_does_not_subscribe() {
    App::test((), |mut app| async move {
        let _cloud = warp_core::cloud::disable_for_test();
        crate::server::cloud_objects::test_utils::initialize_app(&mut app);
        app.add_singleton_model(|_| SystemStats::new());
        let listener =
            app.add_singleton_model(|ctx| Listener::new(Arc::new(MockObjectClient::new()), ctx));
        listener.update(&mut app, |listener, ctx| {
            listener.start_listener(ctx);
            assert!(!listener.should_subscribe_to_updates);
            assert!(listener.current_subscription_abort_handle.is_none());
        });
    });
}
