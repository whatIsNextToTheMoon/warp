use settings::Setting as _;
use warpui::r#async::FutureId;
use warpui::elements::DraggableState;
use warpui::{App, TypedActionView, ViewHandle};

use super::super::VERTICAL_TABS_PANEL_POSITION_ID;
use super::super::tests::{initialize_app, mock_workspace};
use super::*;
use crate::workspace::WorkspaceAction;
use crate::workspace::tab_group::TabGroup;
use crate::workspace::tab_settings::TabSettings;

fn workspace_with_slots(app: &mut App, vertical: bool) -> ViewHandle<Workspace> {
    initialize_app(app);
    app.update(|ctx| {
        TabSettings::handle(ctx).update(ctx, |settings, ctx| {
            settings.use_vertical_tabs.set_value(vertical, ctx).unwrap();
        });
    });
    let workspace = mock_workspace(app);
    workspace.update(app, |workspace, ctx| {
        // Keep the three synthetic slots fixed between drag events and the timer callback.
        let window = ctx.window_id();
        ctx.on_window_invalidated(window, |_, _| {});
        workspace.add_terminal_tab(false, ctx);
        workspace.add_terminal_tab(false, ctx);
        workspace.vertical_tabs_panel_open = vertical;
        let presenter = ctx.presenter(window).unwrap();
        let mut presenter = presenter.borrow_mut();
        let cache = presenter.position_cache_mut();
        let step = if vertical {
            vec2f(0., 40.)
        } else {
            vec2f(100., 0.)
        };
        let size = vec2f(100., 40.);
        cache.start();
        let bar = RectF::new(Vector2F::zero(), size + step + step);
        if vertical {
            cache.cache_position_indefinitely(VERTICAL_TABS_PANEL_POSITION_ID.to_string(), bar);
            cache.cache_position_for_one_frame(VERTICAL_TABS_LIST_POSITION_ID.to_string(), bar);
        } else {
            cache.cache_position_indefinitely(TAB_BAR_POSITION_ID.to_string(), bar);
        }
        cache.cache_position_indefinitely(tab_position_id(0), RectF::new(Vector2F::zero(), size));
        cache.cache_position_indefinitely(tab_position_id(1), RectF::new(step, size));
        cache.cache_position_indefinitely(tab_position_id(2), RectF::new(step + step, size));
        cache.end();
    });
    workspace
}

fn pending_timer(workspace: &Workspace) -> FutureId {
    let hover = workspace
        .tab_group_drag
        .hover
        .as_ref()
        .expect("expected a hover target");
    hover
        .timer
        .as_ref()
        .expect("expected a pending timer")
        .future_id()
}

fn start(
    workspace: &mut Workspace,
    source: usize,
    cursor: Vector2F,
    ctx: &mut ViewContext<Workspace>,
) -> DraggableState {
    let state = workspace.tabs[source].draggable_state.clone();
    state.set_dragging(cursor, vec2f(-50., -20.));
    workspace.handle_action(&WorkspaceAction::StartTabDrag, ctx);
    state
}

fn drag(
    workspace: &mut Workspace,
    state: &DraggableState,
    cursor: Vector2F,
    ctx: &mut ViewContext<Workspace>,
) {
    state.set_dragging(cursor, vec2f(-50., -20.));
    let rect = RectF::new(cursor - vec2f(50., 20.), vec2f(100., 40.));
    workspace.on_tab_drag(0, rect, ctx);
}

#[test]
fn stationary_drag_groups_only_the_pair_and_starts_rename() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, false);
        let center = vec2f(150., 20.);
        let (state, timer, active) = workspace.update(&mut app, |ws, ctx| {
            ws.activate_tab(2, ctx);
            let state = start(ws, 0, vec2f(60., 20.), ctx);
            drag(ws, &state, center, ctx);
            let hover = ws.tab_group_drag.hover.as_ref().unwrap();
            assert_eq!(hover.tab, ws.tabs[1].pane_group.id());
            assert_eq!(ws.tab_group_drag.ready_target(), None);
            (state, pending_timer(ws), ws.tabs[2].pane_group.id())
        });
        app.update(|ctx| ctx.await_spawned_future(timer)).await;

        workspace.update(&mut app, |ws, ctx| {
            assert_eq!(
                ws.tab_group_drag.ready_target(),
                Some(ws.tabs[1].pane_group.id())
            );
            assert!(ws.tab_groups.is_empty());
            state.cancel_drag();
            ws.handle_action(&WorkspaceAction::DropTab(center), ctx);
        });
        workspace.read(&app, |ws, _| {
            let group = ws.tabs[0].group_id.unwrap();
            assert_eq!(ws.tabs[1].group_id, Some(group));
            assert_eq!(ws.tabs[2].group_id, None);
            assert_eq!(ws.tabs[ws.active_tab_index].pane_group.id(), active);
            assert!(ws.current_workspace_state.is_tab_group_being_renamed(group));
            assert!(!ws.tab_groups[&group].collapsed);
            assert!(!ws.tab_group_drag.is_active());
        });
    });
}

#[test]
fn quick_drag_across_two_tabs_reorders_without_grouping() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, false);
        workspace.update(&mut app, |ws, ctx| {
            ws.activate_tab(0, ctx);
            let source = ws.tabs[0].pane_group.id();
            let last = ws.tabs[2].pane_group.id();
            let state = start(ws, 0, vec2f(150., 20.), ctx);
            let first_timer = pending_timer(ws);
            let center = vec2f(250., 20.);
            drag(ws, &state, center, ctx);
            let hover = ws.tab_group_drag.hover.as_ref().unwrap();
            assert_eq!(hover.tab, last);
            assert_ne!(pending_timer(ws), first_timer);
            state.cancel_drag();
            ws.handle_action(&WorkspaceAction::DropTab(center), ctx);
            assert!(ws.tab_groups.is_empty());
            assert_eq!(ws.tabs[1].pane_group.id(), last);
            assert_eq!(ws.tabs[2].pane_group.id(), source);
            assert_eq!(ws.active_tab_index, 2);
        });
    });
}

#[test]
fn vertical_drag_loses_highlight_if_released_outside_the_middle() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    let _vertical = FeatureFlag::VerticalTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, true);
        let (state, timer) = workspace.update(&mut app, |ws, ctx| {
            let state = start(ws, 2, vec2f(50., 60.), ctx);
            (state, pending_timer(ws))
        });
        app.update(|ctx| ctx.await_spawned_future(timer)).await;
        workspace.update(&mut app, |ws, ctx| {
            assert_eq!(
                ws.tab_group_drag.ready_target(),
                Some(ws.tabs[1].pane_group.id())
            );
            // No intervening mouse-drag event before mouse-up.
            state.cancel_drag();
            ws.handle_action(&WorkspaceAction::DropTab(vec2f(50., 79.)), ctx);
            assert!(ws.tab_groups.is_empty());
            assert_eq!(ws.tab_group_drag.ready_target(), None);
        });
    });
}

#[test]
fn moving_to_the_edge_cancels_the_pending_hover() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, false);
        let timer = workspace.update(&mut app, |ws, ctx| {
            let state = start(ws, 0, vec2f(150., 20.), ctx);
            let timer = pending_timer(ws);
            drag(ws, &state, vec2f(110., 20.), ctx);
            timer
        });
        app.update(|ctx| ctx.await_spawned_future(timer)).await;
        workspace.read(&app, |ws, _| {
            assert!(ws.tab_group_drag.hover.is_none());
            assert!(ws.tabs[0].draggable_state.is_dragging());
        });
    });
}

#[test]
fn cross_window_drag_does_not_arm_grouping() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, false);
        workspace.update(&mut app, |ws, ctx| {
            let window = ctx.window_id();
            CrossWindowTabDrag::handle(ctx).update(ctx, |drag, _| {
                drag.begin_single_tab_drag(
                    window,
                    Vector2F::zero(),
                    vec2f(800., 600.),
                    Vector2F::zero(),
                    false,
                    vec2f(100., 40.),
                );
            });
            let state = start(ws, 0, vec2f(150., 20.), ctx);
            assert!(!ws.tab_group_drag.is_active());
            state.cancel_drag();
        });
    });
}

#[test]
fn pinned_and_grouped_tabs_are_not_drag_group_candidates() {
    let _groups = FeatureFlag::GroupedTabs.override_enabled(true);
    let _pins = FeatureFlag::PinnedTabs.override_enabled(true);
    App::test((), |mut app| async move {
        let workspace = workspace_with_slots(&mut app, false);
        workspace.update(&mut app, |ws, ctx| {
            ws.tabs[0].pinned = true;
            let group = TabGroup::new();
            ws.tabs[2].group_id = Some(group.id);
            ws.tab_groups.insert(group.id, group);
            let state = start(ws, 0, vec2f(150., 20.), ctx);
            assert!(!ws.tab_group_drag.is_active());
            state.cancel_drag();
            let state = start(ws, 1, vec2f(50., 20.), ctx);
            assert!(ws.tab_group_drag.hover.is_none());
            drag(ws, &state, vec2f(250., 20.), ctx);
            assert!(ws.tab_group_drag.hover.is_none());
            assert_eq!(ws.tab_groups.len(), 1);
        });
    });
}
