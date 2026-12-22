use std::time::Duration;

use pathfinder_geometry::rect::RectF;
use pathfinder_geometry::vector::{Vector2F, vec2f};
use warp_core::ui::appearance::Appearance;
use warp_core::ui::theme::color::internal_colors;
use warp_features::FeatureFlag;
use warpui::r#async::{SpawnedFutureHandle, Timer};
use warpui::elements::{
    Border, ChildAnchor, ConstrainedBox, Container, CornerRadius, Element, Empty,
    OffsetPositioning, PositionedElementAnchor, PositionedElementOffsetBounds, Radius, Stack, Text,
};
use warpui::{AppContext, EntityId, SingletonEntity, ViewContext};

use super::vertical_tabs::VERTICAL_TABS_LIST_POSITION_ID;
use super::{CrossWindowTabDrag, TAB_BAR_POSITION_ID, Workspace};
use crate::tab::{TabData, tab_position_id, uses_vertical_tabs};

const GROUP_DELAY: Duration = Duration::from_millis(400);

struct Hover {
    tab: EntityId,
    timer: Option<SpawnedFutureHandle>,
}

#[derive(Default)]
pub(super) struct TabGroupDrag {
    source: Option<EntityId>,
    hover: Option<Hover>,
    generation: u64,
    deferred_grab_offset: Option<Vector2F>,
}

impl TabGroupDrag {
    pub(super) fn is_active(&self) -> bool {
        self.source.is_some()
    }

    pub(super) fn involves(&self, id: EntityId) -> bool {
        self.source == Some(id) || self.hover.as_ref().is_some_and(|hover| hover.tab == id)
    }

    fn ready_target(&self) -> Option<EntityId> {
        self.hover
            .as_ref()
            .filter(|hover| hover.timer.is_none())
            .map(|hover| hover.tab)
    }

    fn clear_hover(&mut self) {
        if let Some(hover) = self.hover.take() {
            // Aborting cannot retract a completion already queued on the UI thread.
            self.generation = self.generation.wrapping_add(1);
            if let Some(timer) = hover.timer {
                timer.abort();
            }
        }
    }

    pub(super) fn cancel(&mut self) {
        self.clear_hover();
        self.source = None;
        self.deferred_grab_offset = None;
    }
}

fn plain(tab: &TabData) -> bool {
    !tab.pinned && !tab.detached && tab.group_id.is_none()
}

/// Signed distance from the slot center in units of its width (or height for vertical tabs).
fn slot_offset(rect: RectF, cursor: Vector2F, vertical: bool) -> f32 {
    let delta = cursor - rect.center();
    if vertical {
        delta.y() / rect.height()
    } else {
        delta.x() / rect.width()
    }
}

fn in_middle(rect: RectF, cursor: Vector2F, vertical: bool) -> bool {
    rect.contains_point(cursor) && slot_offset(rect, cursor, vertical).abs() <= 0.25
}

impl Workspace {
    fn can_group_here(&self, cursor: Vector2F, vertical: bool, ctx: &ViewContext<Self>) -> bool {
        let area = if vertical {
            // A filtered list has hidden rows whose old positions may still be cached.
            if !self.vertical_tabs_panel_open || !self.vertical_tabs_panel.search_query.is_empty() {
                return false;
            }
            VERTICAL_TABS_LIST_POSITION_ID
        } else {
            TAB_BAR_POSITION_ID
        };
        ctx.element_position_by_id(area)
            .is_some_and(|bar| bar.contains_point(cursor))
    }

    pub(super) fn begin_tab_group_drag(&mut self, ctx: &mut ViewContext<Self>) {
        self.tab_group_drag.cancel();
        if !FeatureFlag::GroupedTabs.is_enabled() || CrossWindowTabDrag::as_ref(ctx).is_active() {
            return;
        }
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.draggable_state.is_dragging())
        else {
            return;
        };
        if !plain(&self.tabs[index]) {
            return;
        }
        self.tab_group_drag.source = Some(self.tabs[index].pane_group.id());
        // The event that crosses the drag threshold may already be over another tab.
        self.handle_plain_tab_drag(index, index, uses_vertical_tabs(ctx), ctx);
    }

    /// Hold the neighboring slot still until the cursor passes its far quarter. Using the
    /// dragged rectangle's midpoint here would swap the target out from under an off-center grip.
    fn plain_drag_slots(
        &self,
        source: usize,
        cursor: Vector2F,
        vertical: bool,
        ctx: &ViewContext<Self>,
    ) -> Option<(usize, Option<usize>)> {
        let rect = ctx.element_position_by_id(tab_position_id(source))?;
        let forward = slot_offset(rect, cursor, vertical) >= 0.;
        let mut slot = source;
        loop {
            let next = if forward {
                Some(slot + 1)
            } else {
                slot.checked_sub(1)
            };
            let Some(index) = next.filter(|&i| self.tabs.get(i).is_some_and(plain)) else {
                return (slot != source).then_some((slot, None));
            };
            let target = ctx.element_position_by_id(tab_position_id(index))?;
            let offset = slot_offset(target, cursor, vertical);
            if (forward && offset > 0.25) || (!forward && offset < -0.25) {
                slot = index;
                continue;
            }
            return Some((slot, in_middle(target, cursor, vertical).then_some(index)));
        }
    }

    pub(super) fn handle_plain_tab_drag(
        &mut self,
        current: usize,
        reorder: usize,
        vertical: bool,
        ctx: &mut ViewContext<Self>,
    ) -> bool {
        let source = &self.tabs[current];
        if !plain(source) || self.tab_group_drag.source != Some(source.pane_group.id()) {
            self.tab_group_drag.cancel();
            return false;
        }
        let state = &source.draggable_state;
        self.tab_group_drag.deferred_grab_offset = None;
        let Some(cursor) = state.dragging_mouse_position() else {
            self.tab_group_drag.cancel();
            return false;
        };
        if !plain(&self.tabs[reorder]) || !self.can_group_here(cursor, vertical, ctx) {
            self.tab_group_drag.clear_hover();
            return false;
        }
        let Some((slot, target)) = self.plain_drag_slots(current, cursor, vertical, ctx) else {
            self.tab_group_drag.clear_hover();
            return false;
        };
        self.tab_group_drag.deferred_grab_offset = state.cursor_offset_within_element();
        self.hop_tab_to_index(current, slot, ctx);
        let target = target.map(|i| self.tabs[i].pane_group.id());
        if self.tab_group_drag.hover.as_ref().map(|hover| hover.tab) == target {
            return true;
        }
        self.tab_group_drag.clear_hover();
        if let Some(tab) = target {
            let generation = self.tab_group_drag.generation;
            let timer = ctx.spawn_abortable(
                Timer::after(GROUP_DELAY),
                move |workspace, _, ctx| {
                    if workspace.tab_group_drag.generation != generation {
                        return;
                    }
                    if workspace.hovered_pair(None, ctx).is_some() {
                        if let Some(hover) = &mut workspace.tab_group_drag.hover {
                            hover.timer = None;
                        }
                        ctx.notify();
                    } else {
                        workspace.tab_group_drag.clear_hover();
                    }
                },
                |_, _| {},
            );
            self.tab_group_drag.hover = Some(Hover {
                tab,
                timer: Some(timer),
            });
        }
        true
    }

    fn plain_tab_index(&self, id: EntityId) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.pane_group.id() == id && plain(tab))
    }

    fn hovered_pair(
        &self,
        release: Option<Vector2F>,
        ctx: &ViewContext<Self>,
    ) -> Option<[usize; 2]> {
        let source = self.plain_tab_index(self.tab_group_drag.source?)?;
        let target = self.plain_tab_index(self.tab_group_drag.hover.as_ref()?.tab)?;
        let cursor =
            release.or_else(|| self.tabs[source].draggable_state.dragging_mouse_position())?;
        let vertical = uses_vertical_tabs(ctx);
        let rect = ctx.element_position_by_id(tab_position_id(target))?;
        (source.abs_diff(target) == 1
            && self.can_group_here(cursor, vertical, ctx)
            && in_middle(rect, cursor, vertical)
            && FeatureFlag::GroupedTabs.is_enabled()
            && !CrossWindowTabDrag::as_ref(ctx).is_active())
        .then_some([source.min(target), source.max(target)])
    }

    pub(super) fn finish_tab_group_drag(&mut self, cursor: Vector2F, ctx: &mut ViewContext<Self>) {
        let Some(id) = self.tab_group_drag.source else {
            return;
        };
        let pair = self
            .tab_group_drag
            .ready_target()
            .and_then(|_| self.hovered_pair(Some(cursor), ctx));
        let grab = self.tab_group_drag.deferred_grab_offset;
        self.tab_group_drag.cancel();
        ctx.notify();
        if let Some(indices) = pair {
            self.new_tab_group_from_indices(&indices, ctx);
            return;
        }
        // On a quick drop, apply the original layout's swap threshold at the real release point.
        let vertical = uses_vertical_tabs(ctx);
        if let Some(grab) = grab
            && let Some(source) = self.plain_tab_index(id)
            && self.can_group_here(cursor, vertical, ctx)
            && let Some(rect) = ctx.element_position_by_id(tab_position_id(source))
        {
            let position = RectF::new(cursor - grab, rect.size());
            let reorder = if vertical {
                self.calculate_updated_tab_index_vertical(source, position, ctx)
            } else {
                self.calculate_updated_tab_index(source, position, ctx)
            };
            if plain(&self.tabs[reorder]) {
                self.hop_tab_to_index(source, reorder, ctx);
            }
        }
    }

    pub(super) fn render_tab_group_drag_hint(
        &self,
        stack: &mut Stack,
        appearance: &Appearance,
        app: &AppContext,
    ) {
        let Some(index) = self
            .tab_group_drag
            .ready_target()
            .and_then(|id| self.plain_tab_index(id))
        else {
            return;
        };
        let id = tab_position_id(index);
        let Some(rect) = app.element_position_by_id_at_last_frame(self.window_id, &id) else {
            return;
        };
        let theme = appearance.theme();
        let highlight = ConstrainedBox::new(
            Container::new(Empty::new().finish())
                .with_background(internal_colors::accent_overlay_2(theme))
                .with_foreground_border(Border::all(2.).with_border_fill(theme.accent()))
                .finish(),
        )
        .with_width(rect.width())
        .with_height(rect.height())
        .finish();
        stack.add_positioned_overlay_child(
            highlight,
            OffsetPositioning::offset_from_save_position_element(
                &id,
                Vector2F::zero(),
                PositionedElementOffsetBounds::WindowByPosition,
                PositionedElementAnchor::Center,
                ChildAnchor::Center,
            ),
        );
        let hint = Container::new(
            Text::new_inline(
                crate::i18n::ui_str("Release to create a tab group"),
                appearance.ui_font_family(),
                12.,
            )
            .with_color(theme.font_color(theme.accent()).into())
            .finish(),
        )
        .with_background(theme.accent())
        .with_horizontal_padding(8.)
        .with_vertical_padding(4.)
        .with_corner_radius(CornerRadius::with_all(Radius::Pixels(4.)))
        .finish();
        stack.add_positioned_overlay_child(
            hint,
            OffsetPositioning::offset_from_save_position_element(
                id,
                vec2f(0., 4.),
                PositionedElementOffsetBounds::WindowByPosition,
                PositionedElementAnchor::BottomMiddle,
                ChildAnchor::TopMiddle,
            ),
        );
    }
}

#[cfg(test)]
#[path = "tab_group_drag_tests.rs"]
mod tests;
