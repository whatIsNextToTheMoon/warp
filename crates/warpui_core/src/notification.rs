/// At the UI framework level, we have structs for interacting with
/// platform-level notification data (mostly in the form of strings).
/// Similar structs are available at the app level, which are more
/// specific to the data we make use of.
use chrono::NaiveDateTime;
use serde::Serialize;

/// Content to be sent as a notification to the user. Includes `data` that is sent back to
/// application when the notification is clicked--see `NotificationResponse` for more details.  
#[derive(Clone, Debug)]
pub struct UserNotification {
    title: String,
    body: String,
    // Arbitrary data associated with the notification.
    data: Option<String>,
    // Label for the notification's default click action, when supported.
    default_action_label: Option<String>,
    // Whether to play sound with the notification.
    play_sound: bool,
    sound_name: &'static str,
    sound_file: Option<String>,
}

impl UserNotification {
    /// These limits were discovered experimentally, by testing with example
    /// commands/outputs and ensuring the text was not truncated in most cases.
    /// The official MacOS docs do not mention specific byte/char constraints.
    /// In reality, the strings are limited by the sum of width of the chars,
    /// which is dependent on the string itself (e.g. 'W' is much wider than ' ').
    pub const MAX_TITLE_LENGTH: usize = 40;
    pub const MAX_BODY_LENGTH: usize = 120;
    pub const DEFAULT_SOUND_NAME: &'static str = "message-new-instant";

    pub fn new(title: String, body: String, data: Option<String>) -> Self {
        Self::new_with_sound(title, body, data, true)
    }

    pub fn new_with_sound(
        title: String,
        body: String,
        data: Option<String>,
        play_sound: bool,
    ) -> Self {
        Self {
            title,
            body,
            data,
            default_action_label: None,
            play_sound,
            sound_name: Self::DEFAULT_SOUND_NAME,
            sound_file: None,
        }
    }

    /// Desktop theme event to use when no custom sound file is available.
    pub fn with_sound_name(mut self, name: &'static str) -> Self {
        self.sound_name = name;
        self
    }

    /// Override the desktop theme sound on platforms that support sound files.
    pub fn with_sound_file(mut self, path: &str) -> Self {
        self.sound_file = (!path.is_empty()).then(|| path.to_owned());
        self
    }

    pub fn with_data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());
        self
    }

    pub fn with_default_action_label(mut self, label: impl Into<String>) -> Self {
        self.default_action_label = Some(label.into());
        self
    }

    pub fn title(&self) -> &str {
        self.title.as_str()
    }

    pub fn body(&self) -> &str {
        self.body.as_str()
    }

    pub fn data(&self) -> Option<&str> {
        self.data.as_deref()
    }

    pub fn default_action_label(&self) -> Option<&str> {
        self.default_action_label.as_deref()
    }

    pub fn play_sound(&self) -> bool {
        self.play_sound
    }

    pub fn sound_name(&self) -> &'static str {
        self.sound_name
    }

    pub fn sound_file(&self) -> Option<&str> {
        self.sound_file.as_deref()
    }
}

/// A response sent when a notification sent by the app was clicked.
#[derive(Debug)]
pub struct NotificationResponse {
    // Time the notification was sent.
    sent_date: NaiveDateTime,

    /// The data associated with the notification, if any. This matches the data included in the
    /// `NotificationContent` when the notification was sent.  
    data: Option<String>,
}

impl NotificationResponse {
    pub fn new(sent_date: NaiveDateTime, data: Option<String>) -> Self {
        NotificationResponse { sent_date, data }
    }

    pub fn sent_date(&self) -> NaiveDateTime {
        self.sent_date
    }

    pub fn data(&self) -> Option<&str> {
        self.data.as_deref()
    }
}

#[derive(Clone, Debug, Serialize)]
pub enum NotificationSendError {
    /// App does not have permissions to send notifications.
    PermissionsDenied,

    /// On web, there's a difference between permissions being default and being denied. While they are still default,
    /// we should prompt the user to accept or block notifications, since they haven't chosen yet.
    PermissionsNotYetGranted,

    /// Some unknown error occurred when sending the a notification.
    Other { error_message: String },
}

impl NotificationSendError {
    pub fn notifications_error_banner_title(&self) -> &str {
        match self {
            NotificationSendError::PermissionsDenied
            | NotificationSendError::PermissionsNotYetGranted => {
                "Warp tried to send you a notification for the last block but does not have permission."
            }
            NotificationSendError::Other { .. } => {
                "Warp tried to send you a notification for the last block, but something went wrong."
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub enum RequestPermissionsOutcome {
    /// User accepted the request for permissions.
    Accepted,
    /// User explicitly denied permissions.
    PermissionsDenied,
    /// Some unknown error occurred when requesting permissions.
    OtherError { error_message: String },
}
