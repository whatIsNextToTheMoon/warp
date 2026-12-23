use warpui::App;

use super::{
    AudibleBellWidget, AutoQueryGithubWidget, DesktopNotificationsWidget, FeaturesPageView,
    PageType,
};
use crate::settings_view::settings_page::{FilteredPageType, SettingsWidget, search_terms_match};

#[test]
fn local_only_github_query_setting_is_searchable_by_command() {
    let widget = AutoQueryGithubWidget::default();
    for query in ["gh repo view", "gh pr view", "自动查询 GitHub", "后台 PR"] {
        assert!(search_terms_match(widget.search_terms(), query));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn terminal_oom_search_matches_only_the_system_setting() {
    use super::{Category, TerminalOomProtectionWidget, WindowSystemWidget};

    App::test((), |mut app| async move {
        app.update(|ctx| {
            let mut page = PageType::<FeaturesPageView>::new_categorized(
                vec![Category::new(
                    "System",
                    vec![
                        Box::new(TerminalOomProtectionWidget::default()),
                        Box::new(WindowSystemWidget::default()),
                    ],
                )],
                None,
            );
            let mut matches = |query| {
                page.update_filter(query, ctx);
                let FilteredPageType::Categorized { categories, .. } = page.get_filtered() else {
                    panic!("expected categorized page");
                };
                assert_eq!(categories.len(), 1);
                assert_eq!(categories[0].title, "System");
                categories[0]
                    .widgets
                    .iter()
                    .map(|w| w.widget_id())
                    .collect::<Vec<_>>()
            };
            let oom = std::any::type_name::<TerminalOomProtectionWidget>();
            assert_eq!(matches("终端 OOM 保护"), [oom]);
            assert_eq!(matches("内存耗尽"), [oom]);
            assert_eq!(matches("systemd oompolicy"), [oom]);
            assert_eq!(
                matches(""),
                [oom, std::any::type_name::<WindowSystemWidget>()]
            );
        });
    });
}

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
