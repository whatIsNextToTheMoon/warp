use warpui::App;

use super::{AudibleBellWidget, DesktopNotificationsWidget, FeaturesPageView, PageType};
use crate::settings_view::settings_page::FilteredPageType;

#[test]
fn desktop_notification_sound_search_distinguishes_the_terminal_bell() {
    App::test((), |mut app| async move {
        app.update(|ctx| {
            let mut page = PageType::<FeaturesPageView>::new_uncategorized(
                vec![
                    Box::new(DesktopNotificationsWidget::default()),
                    Box::new(AudibleBellWidget::default()),
                ],
                None,
            );
            let mut matches = |query| {
                page.update_filter(query, ctx);
                let FilteredPageType::Uncategorized { widgets, .. } = page.get_filtered() else {
                    panic!("expected uncategorized page");
                };
                widgets
                    .into_iter()
                    .map(|widget| widget.widget_id())
                    .collect::<Vec<_>>()
            };
            let notifications = std::any::type_name::<DesktopNotificationsWidget>();
            let bell = std::any::type_name::<AudibleBellWidget>();
            assert_eq!(matches("播放通知声音"), [notifications]);
            assert_eq!(matches("notification sounds"), [notifications]);
            assert_eq!(matches("audible bell"), [bell]);
            assert_eq!(matches(""), [notifications, bell]);
        });
    });
}
