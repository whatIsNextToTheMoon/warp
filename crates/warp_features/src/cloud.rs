//! Warp cloud availability for the local-only distribution.

/// Cloud services cannot be enabled by settings, credentials, or runtime feature overrides.
pub fn is_enabled() -> bool {
    #[cfg(feature = "test-util")]
    {
        TEST_CLOUD_ENABLED.with(std::cell::Cell::get)
    }
    #[cfg(not(feature = "test-util"))]
    {
        false
    }
}

/// Destinations reserved for Warp services, including its Firebase authentication endpoints.
pub fn is_warp_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "warp.dev"
        || host.ends_with(".warp.dev")
        || host == "warpdotdev.com"
        || host.ends_with(".warpdotdev.com")
        || host == "identitytoolkit.googleapis.com"
        || host == "securetoken.googleapis.com"
}

// Existing cloud tests use fake clients. Production builds have no enabling mechanism.
#[cfg(feature = "test-util")]
thread_local! {
    static TEST_CLOUD_ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(feature = "test-util")]
pub struct DisabledForTest(bool, std::marker::PhantomData<std::rc::Rc<()>>);

#[cfg(feature = "test-util")]
impl Drop for DisabledForTest {
    fn drop(&mut self) {
        TEST_CLOUD_ENABLED.with(|enabled| enabled.set(self.0));
    }
}

#[cfg(feature = "test-util")]
pub fn disable_for_test() -> DisabledForTest {
    DisabledForTest(
        TEST_CLOUD_ENABLED.with(|enabled| enabled.replace(false)),
        std::marker::PhantomData,
    )
}

#[cfg(test)]
#[path = "cloud_tests.rs"]
mod tests;
