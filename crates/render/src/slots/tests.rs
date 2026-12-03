//! Conformance tests for the panel surface state.

use std::any::TypeId;

use dioxus_bevy_signals::query::{ComponentMirrorHandle, Project};
use dioxus_core::{Element, VNode};
use queued_signal::state::{QueuedSignal, WriterDriver};

use crate::layout::DioxusUi;

use super::float::FloatKey;
use super::*;

fn body() -> Element {
    Ok(VNode::placeholder())
}

/// Builds a handle for surface probes that never receive commands.
fn mirror_handle() -> ComponentMirrorHandle<DioxusUi> {
    let driver = WriterDriver::<DioxusUi>::new(DioxusUi::default());
    let state = driver.queued_state.clone();
    let op_tx = driver.op_tx.clone();
    ComponentMirrorHandle {
        value: QueuedSignal::from_parts(state, None, op_tx),
    }
}

#[test]
fn commands_reach_the_mirrored_layout() {
    use crate::layout::{DioxusUi, LayoutSystem};

    let mut driver = WriterDriver::<DioxusUi>::new(DioxusUi {
        layout: Some(LayoutSystem::FiveSlots(FiveSlots::default())),
    });
    let state = driver.queued_state.clone();
    let op_tx = driver.op_tx.clone();
    let handle = ComponentMirrorHandle {
        value: QueuedSignal::from_parts(state, None, op_tx),
    };

    let mut queue = CommandQueue::default();
    queue.push_slot(PanelKey::Slot(SlotSide::Left), MinimizeSlot);
    queue.apply_mirror(&handle);
    driver.tick(std::time::Duration::ZERO);

    let value = handle.read();
    let Some(LayoutSystem::FiveSlots(slots)) = value.layout.as_ref() else {
        panic!("layout left the mirrored value");
    };
    assert_eq!(slots.left.state, SlotState::Minimized);
}

#[derive(Name)]
struct Alpha;
#[derive(Name)]
struct Beta;

impl Tab for Alpha {
    fn element() -> TabFn {
        body
    }
}

impl Tab for Beta {
    fn element() -> TabFn {
        body
    }
}

fn group(mount: TabMount) -> TabGroup {
    TabGroup::from_entries([tab_entry::<Alpha>(), tab_entry::<Beta>()], mount)
}

fn open_slot<T: Tab>(mount: TabMount) -> Slot {
    Slot {
        title_bar: TitleBar::Enabled {
            group: group(mount),
            ops: TitleOps::empty(),
        },
        active_tab: Some(ActiveTab::new::<T>()),
        state: SlotState::Open,
    }
}

fn float_for<T: Tab>() -> FloatPanel {
    FloatPanel {
        slot: Slot {
            title_bar: TitleBar::Enabled {
                group: TabGroup::from_entries([tab_entry::<T>()], TabMount::Eager),
                ops: TitleOps::empty(),
            },
            active_tab: Some(ActiveTab::new::<T>()),
            state: SlotState::Open,
        },
        ..FloatPanel::default()
    }
}

fn viewport() -> Viewport {
    Viewport {
        width_px: 1_000,
        height_px: 500,
    }
}

fn center() -> RectPx {
    RectPx {
        x: 100,
        y: 50,
        w: 800,
        h: 400,
    }
}

const RULES: [EdgeFillRule; 6] = [
    EdgeFillRule::LeftRight,
    EdgeFillRule::TopBottom,
    EdgeFillRule::TopRight,
    EdgeFillRule::TopLeft,
    EdgeFillRule::BottomRight,
    EdgeFillRule::BottomLeft,
];

fn all_edges_open(rule: EdgeFillRule) -> FiveSlots {
    let mut slots = FiveSlots {
        edge_fill_rule: rule,
        ..FiveSlots::default()
    };
    slots.top = open_slot::<Alpha>(TabMount::Eager);
    slots.bottom = open_slot::<Alpha>(TabMount::Eager);
    slots.left = open_slot::<Beta>(TabMount::Eager);
    slots.right = open_slot::<Beta>(TabMount::Eager);
    slots.center = open_slot::<Beta>(TabMount::Eager);
    slots
}

fn open_rects(slots: &FiveSlots, viewport: Viewport) -> Vec<RectPx> {
    let rects = slot_rects(slots, viewport);
    SlotSide::ALL
        .into_iter()
        .filter_map(|side| rects.get(side))
        .collect()
}

fn overlaps(a: RectPx, b: RectPx) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn assert_slots_are_apart(slots: &FiveSlots, viewport: Viewport, rule: EdgeFillRule) {
    let rects = open_rects(slots, viewport);
    assert_eq!(rects.len(), 5, "rule {rule:?}");
    for rect in &rects {
        assert!(rect.x >= 0 && rect.y >= 0, "rule {rule:?} {rect:?}");
        assert!(
            rect.right() <= viewport.width_px as i32,
            "rule {rule:?} {rect:?}"
        );
        assert!(
            rect.bottom() <= viewport.height_px as i32,
            "rule {rule:?} {rect:?}"
        );
    }
    for (index, first) in rects.iter().enumerate() {
        for second in rects.iter().skip(index + 1) {
            assert!(
                !overlaps(*first, *second),
                "rule {rule:?} {first:?} {second:?}"
            );
        }
    }
}

#[test]
fn title_bar_macro_builds_tabs_and_ops() {
    let bar = crate::title_bar!([Alpha, Beta], [Minimize, Close]);
    let group = bar.group().unwrap();
    assert!(group.contains_type::<Alpha>());
    assert!(group.contains_type::<Beta>());
    assert_eq!(group.title(TypeId::of::<Alpha>()), Some("Alpha"));
    assert_eq!(group.title(TypeId::of::<Beta>()), Some("Beta"));
    let ops = bar.ops().unwrap();
    assert!(ops.contains::<Minimize>());
    assert!(ops.contains::<Close>());
    assert_eq!(ops.len(), 2);
}

#[test]
fn select_tab_command_updates_the_active_tab() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let mut queue = CommandQueue::default();
    queue.push_slot(
        PanelKey::Slot(SlotSide::Left),
        SelectTab(TypeId::of::<Beta>()),
    );
    queue.apply(&mut slots);
    assert_eq!(slots.left.active_id(), Some(TypeId::of::<Beta>()));
}

#[test]
fn minimising_keeps_the_active_tab_and_group() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let tabs = slots.left.tab_ids();
    let mut queue = CommandQueue::default();
    queue.push_slot(PanelKey::Slot(SlotSide::Left), MinimizeSlot);
    queue.apply(&mut slots);
    assert_eq!(slots.left.state, SlotState::Minimized);
    assert_eq!(slots.left.active_id(), Some(TypeId::of::<Alpha>()));
    assert_eq!(slots.left.tab_ids(), tabs);
}

#[test]
fn opening_restores_without_changing_the_active_tab() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Beta>(TabMount::Eager);
    slots.left.state = SlotState::Minimized;
    let mut queue = CommandQueue::default();
    queue.push_slot(PanelKey::Slot(SlotSide::Left), OpenSlot);
    queue.apply(&mut slots);
    assert_eq!(slots.left.state, SlotState::Open);
    assert_eq!(slots.left.active_id(), Some(TypeId::of::<Beta>()));
}

#[test]
fn closing_keeps_the_active_tab_and_group() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let tabs = slots.left.tab_ids();
    let mut queue = CommandQueue::default();
    queue.push_surface(PanelKey::Slot(SlotSide::Left), CloseSlot);
    queue.apply(&mut slots);
    assert_eq!(slots.left.state, SlotState::Closed);
    assert_eq!(slots.left.active_id(), Some(TypeId::of::<Alpha>()));
    assert_eq!(slots.left.tab_ids(), tabs);
}

#[test]
fn selecting_does_not_change_slot_state() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.left.state = SlotState::Minimized;
    let mut queue = CommandQueue::default();
    queue.push_slot(
        PanelKey::Slot(SlotSide::Left),
        SelectTab(TypeId::of::<Beta>()),
    );
    queue.apply(&mut slots);
    assert_eq!(slots.left.state, SlotState::Minimized);
    assert_eq!(slots.left.active_id(), Some(TypeId::of::<Beta>()));
}

#[test]
fn float_minimise_keeps_open_and_close_remove() {
    let mut slots = FiveSlots::default();
    slots.float_panels.insert(float_for::<Alpha>()).unwrap();
    let key = slots.float_panels.key_by_tab::<Alpha>().unwrap();
    let target = PanelKey::Float(key.raw());

    let mut queue = CommandQueue::default();
    queue.push_slot(target, MinimizeSlot);
    queue.apply(&mut slots);
    assert_eq!(
        slots.float_panels.float_by_key(key).unwrap().slot.state,
        SlotState::Minimized
    );

    let mut queue = CommandQueue::default();
    queue.push_slot(target, OpenSlot);
    queue.apply(&mut slots);
    assert_eq!(
        slots.float_panels.float_by_key(key).unwrap().slot.state,
        SlotState::Open
    );

    let mut queue = CommandQueue::default();
    queue.push_surface(target, CloseSlot);
    queue.apply(&mut slots);
    assert!(slots.float_panels.is_empty());
}

#[test]
fn layout_only_includes_open_slots_and_minimised_handles() {
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let open_layout = layout(&slots, viewport());
    assert!(open_layout.slots.left.is_some());
    assert!(open_layout.minimized_slots.is_empty());
    assert!(
        open_layout
            .slot_grips
            .iter()
            .any(|grip| grip.side == SlotSide::Left)
    );

    slots.left.state = SlotState::Minimized;
    let minimized_layout = layout(&slots, viewport());
    assert!(minimized_layout.slots.left.is_none());
    assert!(minimized_layout.minimized_handle(SlotSide::Left).is_none());
    assert!(
        minimized_layout
            .slot_grips
            .iter()
            .any(|grip| grip.side == SlotSide::Left && grip.start_px == 0)
    );

    slots.edge_resize.left = EdgeResizeRule::ResizeNoMinimize;
    let handle_layout = layout(&slots, viewport());
    assert!(handle_layout.minimized_handle(SlotSide::Left).is_some());
    assert!(
        !handle_layout
            .slot_grips
            .iter()
            .any(|grip| grip.side == SlotSide::Left)
    );

    slots.left.state = SlotState::Closed;
    let closed_layout = layout(&slots, viewport());
    assert!(closed_layout.slots.left.is_none());
    assert!(closed_layout.minimized_slots.is_empty());
}

#[test]
fn edge_resize_updates_the_left_share() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.right = open_slot::<Beta>(TabMount::Eager);
    let start = slot_rects(&slots, viewport).left.unwrap().w + EDGE_GRIP_VISUAL_PX / 2;

    slots.resize_edge(SlotSide::Left, viewport, start, 100);

    let rects = slot_rects(&slots, viewport);
    assert_eq!(rects.left.unwrap().w + EDGE_GRIP_VISUAL_PX / 2, start + 100);
    assert_eq!(
        rects.center.w,
        1_000 - rects.left.unwrap().w - rects.right.unwrap().w - 2 * EDGE_GRIP_VISUAL_PX
    );
}

#[test]
fn edge_resize_clamps_to_the_bounds() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.right = open_slot::<Beta>(TabMount::Eager);

    slots.resize_edge(SlotSide::Left, viewport, 220, -10_000);
    assert_eq!(slots.left.state, SlotState::Minimized);

    slots.resize_edge(SlotSide::Left, viewport, 0, 10_000);
    assert_eq!(slots.left.state, SlotState::Open);
    let rects = slot_rects(&slots, viewport);
    assert_eq!(rects.left.unwrap().w, 450 - EDGE_GRIP_VISUAL_PX / 2);
    assert_eq!(
        rects.center.w,
        1_000 - rects.left.unwrap().w - rects.right.unwrap().w - 2 * EDGE_GRIP_VISUAL_PX
    );
}

#[test]
fn resize_no_minimize_stops_at_the_minimum() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.edge_resize.left = EdgeResizeRule::ResizeNoMinimize;
    slots.left = open_slot::<Alpha>(TabMount::Eager);

    slots.resize_edge(SlotSide::Left, viewport, 220, -10_000);

    assert_eq!(slots.left.state, SlotState::Open);
    assert_eq!(slots.edge_sizes.left, Percent::new(8));
    assert_eq!(
        slot_rects(&slots, viewport).left.unwrap().w,
        80 - EDGE_GRIP_VISUAL_PX / 2
    );
}

#[test]
fn resize_no_minimize_does_not_restore() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.edge_resize.left = EdgeResizeRule::ResizeNoMinimize;
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.left.state = SlotState::Minimized;

    slots.resize_edge(SlotSide::Left, viewport, 0, 400);

    assert_eq!(slots.left.state, SlotState::Minimized);
}

#[test]
fn edge_restore_opens_from_the_surface_edge() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.left.state = SlotState::Minimized;

    slots.resize_edge(SlotSide::Left, viewport, 0, 100);

    assert_eq!(slots.left.state, SlotState::Open);
    assert_eq!(
        slot_rects(&slots, viewport).left.unwrap().w,
        100 - EDGE_GRIP_VISUAL_PX / 2
    );
}

#[test]
fn edge_bounds_keep_the_center_free() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.top = open_slot::<Alpha>(TabMount::Eager);
    slots.bottom = open_slot::<Beta>(TabMount::Eager);
    slots.edge_sizes.top = Percent::new(45);
    slots.edge_sizes.bottom = Percent::new(45);

    let (_, max) = edge_bounds(SlotSide::Bottom, &slots, viewport);
    assert_eq!(max, 500 - 225 - 120 - 2 * EDGE_GRIP_VISUAL_PX);

    let rects = slot_rects(&slots, viewport);
    let top = rects.top.unwrap();
    let bottom = rects.bottom.unwrap();
    assert_eq!(top.h, bottom.h);
    assert_eq!(rects.center.y, top.bottom() + EDGE_GRIP_VISUAL_PX as i32);
    assert_eq!(bottom.y, rects.center.bottom() + EDGE_GRIP_VISUAL_PX as i32);
    assert!(rects.center.h >= CENTER_MIN_PX);
}

#[test]
fn edge_grips_sit_on_the_center_boundary() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let layout = layout(&slots, viewport);
    let left = layout.slots.left.unwrap();
    let grip = layout
        .slot_grips
        .iter()
        .find(|grip| grip.side == SlotSide::Left)
        .unwrap();
    let center = center_rect(&slots, viewport);

    assert_eq!(grip.axis, GripAxis::Horizontal);
    assert_eq!(grip.rect.x, left.rect.right());
    assert_eq!(grip.rect.w, EDGE_GRIP_VISUAL_PX);
    assert_eq!(grip.rect.right(), center.x);
    assert_eq!(grip.start_px, left.rect.w + EDGE_GRIP_VISUAL_PX / 2);
    assert_eq!(
        hit_test(
            &layout,
            Vec2Px {
                x: left.rect.right(),
                y: (left.rect.h / 2) as i32,
            }
        ),
        Some(PanelKey::SlotResize(SlotSide::Left))
    );
}

#[test]
fn edge_grips_fill_the_reserved_gap() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.bottom = open_slot::<Beta>(TabMount::Eager);
    let layout = layout(&slots, viewport);
    let bottom = layout.slots.bottom.unwrap();
    let grip = layout
        .slot_grips
        .iter()
        .find(|grip| grip.side == SlotSide::Bottom)
        .unwrap();

    assert_eq!(grip.rect.x, bottom.rect.x);
    assert_eq!(grip.rect.w, bottom.rect.w);
    assert_eq!(grip.rect.right(), bottom.rect.right());
    assert_eq!(grip.rect.bottom(), bottom.rect.y);
    assert_eq!(grip.rect.y, bottom.rect.y - EDGE_GRIP_VISUAL_PX as i32);
}

#[test]
fn grip_grab_area_adds_the_grab_buffer() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let layout = layout(&slots, viewport);
    let grip = layout
        .slot_grips
        .iter()
        .find(|grip| grip.side == SlotSide::Left)
        .unwrap();

    assert_eq!(grip.grab.w, grip.rect.w + EDGE_GRIP_GRAB_BUFFER_PX);
    assert_eq!(
        grip.grab.x,
        grip.rect.x - (EDGE_GRIP_GRAB_BUFFER_PX / 2) as i32
    );
    assert_eq!(grip.grab.h, grip.rect.h);
    assert_eq!(
        hit_test(
            &layout,
            Vec2Px {
                x: grip.rect.x - 1,
                y: 250,
            }
        ),
        Some(PanelKey::SlotResize(SlotSide::Left))
    );
}

#[test]
fn edge_grips_stay_clear_of_perpendicular_slots() {
    let viewport = viewport();
    let mut slots = FiveSlots {
        edge_fill_rule: EdgeFillRule::TopBottom,
        ..FiveSlots::default()
    };
    slots.top = open_slot::<Alpha>(TabMount::Eager);
    slots.left = open_slot::<Beta>(TabMount::Eager);
    slots.right = open_slot::<Beta>(TabMount::Eager);
    let layout = layout(&slots, viewport);
    let top = layout.slots.top.unwrap();
    let left = layout.slots.left.unwrap();
    let grip = layout
        .slot_grips
        .iter()
        .find(|grip| grip.side == SlotSide::Top)
        .unwrap();

    assert_eq!(grip.rect.x, top.rect.x);
    assert_eq!(grip.rect.w, top.rect.w);
    assert_eq!(grip.rect.right(), top.rect.right());
    assert_eq!(grip.rect.y, top.rect.bottom());
    assert_eq!(left.rect.y, grip.rect.bottom());
}

#[test]
fn minimized_resize_edge_exposes_a_restore_grip() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.left.state = SlotState::Minimized;
    let layout = layout(&slots, viewport);
    let grip = layout
        .slot_grips
        .iter()
        .find(|grip| grip.side == SlotSide::Left)
        .unwrap();

    assert_eq!(grip.start_px, 0);
    assert_eq!(
        grip.rect,
        RectPx {
            x: 0,
            y: 0,
            w: EDGE_GRIP_VISUAL_PX,
            h: 500
        }
    );
    assert_eq!(
        hit_test(&layout, Vec2Px { x: 1, y: 250 }),
        Some(PanelKey::SlotResize(SlotSide::Left))
    );
}

#[test]
fn layout_places_minimised_floats_in_the_bar() {
    let mut slots = FiveSlots::default();
    slots.float_panels.insert(float_for::<Alpha>()).unwrap();
    let key = slots.float_panels.key_by_tab::<Alpha>().unwrap();
    let mut queue = CommandQueue::default();
    queue.push_slot(PanelKey::Float(key.raw()), MinimizeSlot);
    queue.apply(&mut slots);

    let layout = layout(&slots, viewport());
    assert!(layout.floats.is_empty());
    assert_eq!(layout.minimized_floats, vec![key.raw()]);
    let bar = layout.minimized_bar.unwrap();
    assert_eq!(
        hit_test(
            &layout,
            Vec2Px {
                x: bar.x + 10,
                y: bar.y + 10
            }
        ),
        Some(PanelKey::Float(key.raw()))
    );
}

#[test]
fn hit_test_uses_open_geometry() {
    let mut slots = FiveSlots::default();
    slots.center = open_slot::<Alpha>(TabMount::Eager);
    let layout = layout(&slots, viewport());
    assert_eq!(
        hit_test(&layout, Vec2Px { x: 500, y: 250 }),
        Some(PanelKey::Slot(SlotSide::Center))
    );
}

#[test]
fn arbitrary_slot_command_results_are_supported() {
    struct CountTabs;

    impl SlotCommand for CountTabs {
        type Out = usize;

        fn apply(&self, context: &mut SlotContext<'_>) -> usize {
            context.slot_mut().tab_ids().len()
        }
    }

    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    let mut context = SlotContext::new(&mut slots.left);
    assert_eq!(CountTabs.apply(&mut context), 2);
}

#[test]
fn title_ops_choose_a_command_scope() {
    let minimize = Minimize.command();
    assert!(matches!(minimize, TitleOpCommand::Slot(_)));
    let close = Close.command();
    assert!(matches!(close, TitleOpCommand::Surface(_)));
}

#[test]
fn float_keys_follow_insertion_and_raise() {
    let mut floats = FloatPanels::default();
    floats.insert(float_for::<Alpha>()).unwrap();
    floats.insert(float_for::<Beta>()).unwrap();
    let first = floats.key_by_tab::<Alpha>().unwrap();
    let second = floats.key_by_tab::<Beta>().unwrap();
    let order: Vec<FloatKey> = floats.iter().map(|(key, _)| key).collect();
    assert_eq!(order, vec![first, second]);
    assert!(floats.raise(first));
    let order: Vec<FloatKey> = floats.iter().map(|(key, _)| key).collect();
    assert_eq!(order, vec![second, first]);
}

#[test]
fn float_rejects_a_second_slot_for_the_same_tab() {
    let mut floats = FloatPanels::default();
    floats.insert(float_for::<Alpha>()).unwrap();
    assert_eq!(
        floats.insert(float_for::<Alpha>()),
        Err(FloatError::DuplicateTab(TypeId::of::<Alpha>()))
    );
}

#[test]
fn center_position_is_percent_based() {
    let panel = FloatPanel {
        size: PercentSize::new(30, 30),
        position: FreePanelPosition::Center,
        ..FloatPanel::default()
    };
    let rect = panel.rect(center(), viewport());
    assert_eq!(
        rect,
        RectPx {
            x: 380,
            y: 190,
            w: 240,
            h: 120
        }
    );
}

#[test]
fn drag_drops_the_axis_that_overflows() {
    let mut panel = FloatPanel {
        position: FreePanelPosition::TopLeft,
        collides_with_edge_slots: true,
        slot: open_slot::<Alpha>(TabMount::Eager),
        ..FloatPanel::default()
    };
    let start = panel.rect(center(), viewport());
    panel.drag(center(), viewport(), start, Vec2Px { x: -60, y: 40 });
    let rect = panel.rect(center(), viewport());
    assert_eq!(rect.x, 100);
    assert!(rect.y > 50);
}

#[test]
fn resize_respects_the_minimum_size() {
    let mut panel = FloatPanel {
        position: FreePanelPosition::TopLeft,
        slot: open_slot::<Alpha>(TabMount::Eager),
        ..FloatPanel::default()
    };
    let start = panel.rect(center(), viewport());
    panel.resize(
        center(),
        viewport(),
        start,
        ResizeEdge::BottomRight,
        Vec2Px { x: -400, y: -400 },
    );
    assert_eq!(panel.size, PercentSize::new(12, 8));
}

#[test]
fn drag_tracks_the_pointer_from_the_gesture_origin() {
    let mut panel = FloatPanel {
        position: FreePanelPosition::Offset(Percent::new(35), Percent::new(4)),
        slot: open_slot::<Alpha>(TabMount::Eager),
        ..FloatPanel::default()
    };
    let viewport = viewport();
    let bounds = float_anchor(viewport);
    let start = panel.rect(bounds, viewport);
    panel.drag(bounds, viewport, start, Vec2Px { x: 40, y: 10 });
    let first = panel.rect(bounds, viewport);
    assert_eq!((first.x, first.y), (start.x + 40, start.y + 10));
    panel.drag(bounds, viewport, start, Vec2Px { x: 80, y: 20 });
    let second = panel.rect(bounds, viewport);
    assert_eq!((second.x, second.y), (start.x + 80, start.y + 20));
}

#[test]
fn drag_keeps_the_float_inside_the_surface() {
    let viewport = viewport();
    let bounds = float_anchor(viewport);
    let mut panel = FloatPanel {
        position: FreePanelPosition::Offset(Percent::new(20), Percent::new(20)),
        slot: open_slot::<Alpha>(TabMount::Eager),
        ..FloatPanel::default()
    };
    let start = panel.rect(bounds, viewport);

    panel.drag(
        bounds,
        viewport,
        start,
        Vec2Px {
            x: 100_000,
            y: 100_000,
        },
    );
    let rect = panel.rect(bounds, viewport);
    assert_eq!(rect.right(), bounds.right());
    assert_eq!(rect.bottom(), bounds.bottom());

    panel.drag(
        bounds,
        viewport,
        rect,
        Vec2Px {
            x: -100_000,
            y: -100_000,
        },
    );
    let rect = panel.rect(bounds, viewport);
    assert_eq!((rect.x, rect.y), (bounds.x, bounds.y));
}

#[test]
fn edge_fill_defaults_to_left_right() {
    assert_eq!(FiveSlots::default().edge_fill_rule, EdgeFillRule::LeftRight);
}

#[test]
fn surfaces_can_use_different_themes() {
    let dark = FiveSlots::default();
    let light = FiveSlots {
        theme: LIGHT,
        ..FiveSlots::default()
    };
    assert_eq!(dark.theme, DARK);
    assert_eq!(light.theme, LIGHT);
    assert_ne!(dark.theme, light.theme);
}

#[test]
fn solver_places_edge_slots_and_center() {
    let mut slots = FiveSlots::default();
    slots.top = open_slot::<Alpha>(TabMount::Eager);
    slots.left = open_slot::<Beta>(TabMount::Eager);
    let rects = slot_rects(&slots, viewport());
    assert_eq!(
        rects.top,
        Some(reserved(rect(220, 0, 780, 110), viewport()))
    );
    assert_eq!(rects.left, Some(reserved(rect(0, 0, 220, 500), viewport())));
    assert_eq!(rects.center, reserved(rect(220, 110, 780, 390), viewport()));
}

#[test]
fn top_bottom_rule_matches_the_column_layout() {
    let mut slots = FiveSlots {
        edge_fill_rule: EdgeFillRule::TopBottom,
        ..FiveSlots::default()
    };
    slots.top = open_slot::<Alpha>(TabMount::Eager);
    slots.left = open_slot::<Beta>(TabMount::Eager);
    let rects = slot_rects(&slots, viewport());
    assert_eq!(
        rects.top,
        Some(reserved(rect(0, 0, 1_000, 110), viewport()))
    );
    assert_eq!(
        rects.left,
        Some(reserved(rect(0, 110, 220, 390), viewport()))
    );
    assert_eq!(rects.center, reserved(rect(220, 110, 780, 390), viewport()));
}

#[test]
fn edge_fill_rules_keep_slots_apart() {
    let viewport = viewport();
    for rule in RULES {
        let slots = all_edges_open(rule);
        assert_slots_are_apart(&slots, viewport, rule);
    }
}

fn rect(x: i32, y: i32, w: u32, h: u32) -> RectPx {
    RectPx { x, y, w, h }
}

/// Reserves half a grip on every interior side, mirroring the solver rule.
fn reserved(rect: RectPx, viewport: Viewport) -> RectPx {
    let half = EDGE_GRIP_VISUAL_PX / 2;
    let left = if rect.x > 0 { half } else { 0 };
    let top = if rect.y > 0 { half } else { 0 };
    let right = if rect.right() < viewport.width_px as i32 {
        half
    } else {
        0
    };
    let bottom = if rect.bottom() < viewport.height_px as i32 {
        half
    } else {
        0
    };
    RectPx {
        x: rect.x.saturating_add(left as i32),
        y: rect.y.saturating_add(top as i32),
        w: rect.w.saturating_sub(left).saturating_sub(right),
        h: rect.h.saturating_sub(top).saturating_sub(bottom),
    }
}

#[test]
fn edge_fill_rule_span_table() {
    let viewport = viewport();
    let expected = [
        (
            EdgeFillRule::LeftRight,
            [
                rect(220, 0, 560, 110),
                rect(0, 0, 220, 500),
                rect(780, 0, 220, 500),
                rect(220, 390, 560, 110),
                rect(220, 110, 560, 280),
            ],
        ),
        (
            EdgeFillRule::TopBottom,
            [
                rect(0, 0, 1_000, 110),
                rect(0, 110, 220, 280),
                rect(780, 110, 220, 280),
                rect(0, 390, 1_000, 110),
                rect(220, 110, 560, 280),
            ],
        ),
        (
            EdgeFillRule::TopRight,
            [
                rect(0, 0, 1_000, 110),
                rect(0, 110, 220, 280),
                rect(780, 110, 220, 390),
                rect(220, 390, 560, 110),
                rect(220, 110, 560, 280),
            ],
        ),
        (
            EdgeFillRule::TopLeft,
            [
                rect(0, 0, 1_000, 110),
                rect(0, 110, 220, 390),
                rect(780, 110, 220, 280),
                rect(220, 390, 560, 110),
                rect(220, 110, 560, 280),
            ],
        ),
        (
            EdgeFillRule::BottomRight,
            [
                rect(220, 0, 560, 110),
                rect(0, 110, 220, 280),
                rect(780, 0, 220, 390),
                rect(0, 390, 1_000, 110),
                rect(220, 110, 560, 280),
            ],
        ),
        (
            EdgeFillRule::BottomLeft,
            [
                rect(220, 0, 560, 110),
                rect(0, 0, 220, 390),
                rect(780, 110, 220, 280),
                rect(0, 390, 1_000, 110),
                rect(220, 110, 560, 280),
            ],
        ),
    ];

    for (rule, base) in expected {
        let slots = all_edges_open(rule);
        let expected = base.map(|rect| reserved(rect, viewport));
        assert_eq!(open_rects(&slots, viewport), expected, "rule {rule:?}");
    }
}

#[test]
fn edge_fill_respects_only_occupied_neighbours() {
    let viewport = viewport();
    let mut slots = FiveSlots::default();
    slots.left = open_slot::<Alpha>(TabMount::Eager);
    slots.bottom = open_slot::<Beta>(TabMount::Eager);
    let rects = slot_rects(&slots, viewport);
    let left = rects.left.unwrap();
    let bottom = rects.bottom.unwrap();
    assert_eq!(left.y, 0);
    assert_eq!(left.bottom(), viewport.height_px as i32);
    assert_eq!(bottom.x, left.right() + EDGE_GRIP_VISUAL_PX as i32);
    assert_eq!(bottom.right(), viewport.width_px as i32);
    assert!(!overlaps(left, bottom));
}

#[test]
fn tiny_viewport_keeps_every_edge_inside_the_surface() {
    let viewport = Viewport {
        width_px: 40,
        height_px: 30,
    };
    for rule in RULES {
        let slots = all_edges_open(rule);
        assert_slots_are_apart(&slots, viewport, rule);
    }
}

#[test]
fn split_title_removes_the_title_bar_height() {
    let (title, content) = split_title(RectPx {
        x: 10,
        y: 20,
        w: 300,
        h: 200,
    });
    assert_eq!(title.h, TITLE_BAR_PX);
    assert_eq!(content.y, 20 + TITLE_BAR_PX as i32);
    assert_eq!(content.h, 200 - TITLE_BAR_PX);
}

#[test]
fn title_space_reserves_the_ops_offset() {
    assert_eq!(
        tab_title_space(220, 2, 1),
        220 - 2 * TITLE_MIN_SPACE_OFFSET_PX
    );
    assert_eq!(tab_title_space(220, 0, 1), 220);
    assert_eq!(tab_title_space(40, 2, 1), 0);
}

#[test]
fn title_space_shrinks_with_the_slot_and_tab_count() {
    let room = 220 - 2 * TITLE_MIN_SPACE_OFFSET_PX;
    assert_eq!(tab_title_space(220, 2, 2), room / 2);
    assert_eq!(tab_title_space(220, 2, 3), room / 3);
    assert!(tab_title_space(120, 2, 2) < tab_title_space(220, 2, 2));
}

fn probe_plain() -> Element {
    probe(None, None)
}

fn probe_z() -> Element {
    probe(Some(1), Some(5))
}

fn probe(panel_z: Option<i32>, grab_z: Option<i32>) -> Element {
    use dioxus::prelude::*;

    let panel_z = panel_z
        .map(|z| z.to_string())
        .unwrap_or_else(|| "auto".into());
    let grab_z = grab_z
        .map(|z| z.to_string())
        .unwrap_or_else(|| "auto".into());
    rsx! {
        div {
            position: "absolute",
            left: "0",
            top: "0",
            width: "400px",
            height: "400px",
            div {
                class: "panel",
                position: "absolute",
                left: "100px",
                top: "0",
                width: "100px",
                height: "400px",
                background: "#123456",
                z_index: "{panel_z}",
            }
            div {
                class: "grab",
                position: "absolute",
                left: "50px",
                top: "0",
                width: "200px",
                height: "400px",
                background: "transparent",
                z_index: "{grab_z}",
            }
        }
    }
}

fn hit_classes(panel_z: Option<i32>, grab_z: Option<i32>) -> String {
    use blitz_dom::{DocumentConfig, local_name};
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    let vdom = match (panel_z, grab_z) {
        (Some(_), Some(_)) => VirtualDom::new(probe_z),
        _ => VirtualDom::new(probe_plain),
    };
    let mut doc = DioxusDocument::new(
        vdom,
        DocumentConfig {
            viewport: Some(BlitzViewport::new(800, 600, 1.0, ColorScheme::Light)),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);
    let hit = doc.inner.borrow().element_from_point(60.0, 200.0).unwrap();
    let inner = doc.inner.borrow();
    inner
        .get_node(hit)
        .and_then(|node| node.attr(local_name!("class")))
        .unwrap_or("")
        .to_string()
}

#[test]
fn dom_hit_prefers_the_grab_overlay() {
    assert_eq!(hit_classes(None, None), "grab");
    assert_eq!(hit_classes(Some(1), Some(5)), "grab");
}

#[test]
fn dom_hit_finds_the_surface_grip_buffer() {
    use blitz_dom::{Document as _, DocumentConfig, local_name};
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    const SIZE_PX: u32 = 400;

    fn surface_probe() -> Element {
        use dioxus::prelude::*;
        let (_pointer_tx, pointer_rx) = crossbeam_channel::unbounded();
        let (hint_tx, _hint_rx) = crossbeam_channel::unbounded();
        use_context_provider(|| crate::layout::DioxusPointerReceiver(pointer_rx));
        use_context_provider(|| crate::SurfaceCursorHint(hint_tx));
        let slots = Project::from_value({
            let mut slots = FiveSlots::default();
            slots.left = open_slot::<Alpha>(TabMount::Eager);
            slots
        });
        let ui_handle = use_hook(mirror_handle);
        let viewport = Viewport {
            width_px: SIZE_PX,
            height_px: SIZE_PX,
        };
        rsx! { crate::slots::slots_surface { slots, ui_handle, viewport } }
    }

    assert!(EDGE_GRIP_GRAB_BUFFER_PX > 0);
    let mut model = FiveSlots::default();
    model.left = open_slot::<Alpha>(TabMount::Eager);
    let grip = layout(
        &model,
        Viewport {
            width_px: SIZE_PX,
            height_px: SIZE_PX,
        },
    )
    .slot_grips
    .into_iter()
    .find(|grip| grip.side == SlotSide::Left)
    .unwrap();
    let bar = Vec2Px {
        x: grip.rect.x + (grip.rect.w / 2) as i32,
        y: grip.rect.y + (grip.rect.h / 2) as i32,
    };
    let buffer = Vec2Px {
        x: grip.grab.right() - 1,
        y: grip.grab.y + (grip.grab.h / 2) as i32,
    };
    assert!(grip.grab.contains(buffer), "{buffer:?}");
    assert!(!grip.rect.contains(buffer), "{buffer:?}");

    let vdom = VirtualDom::new(surface_probe);
    let mut doc = DioxusDocument::new(
        vdom,
        DocumentConfig {
            viewport: Some(BlitzViewport::new(
                SIZE_PX,
                SIZE_PX,
                1.0,
                ColorScheme::Light,
            )),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);
    let hit = doc
        .inner
        .borrow()
        .element_from_point(buffer.x as f32, buffer.y as f32)
        .unwrap();
    let classes = {
        let inner = doc.inner.borrow();
        inner
            .get_node(hit)
            .and_then(|node| node.attr(local_name!("class")))
            .unwrap_or("")
            .to_string()
    };
    assert!(classes.contains("slot-grip-grab"), "{classes}");
    assert!(crate::does_catch_events(&doc, hit));

    use blitz_traits::events::{
        BlitzPointerEvent, BlitzPointerId, MouseEventButton, MouseEventButtons, Point,
        PointerCoords, PointerDetails, UiEvent,
    };
    let event = BlitzPointerEvent {
        id: BlitzPointerId::Mouse,
        is_primary: true,
        coords: PointerCoords {
            page_x: buffer.x as f32,
            page_y: buffer.y as f32,
            screen_x: buffer.x as f32,
            screen_y: buffer.y as f32,
            client_x: buffer.x as f32,
            client_y: buffer.y as f32,
        },
        button: MouseEventButton::Main,
        buttons: MouseEventButtons::Primary,
        mods: dioxus_html::Modifiers::default(),
        details: PointerDetails::default(),
        element: Point { x: 0.0, y: 0.0 },
        active_pointers: Default::default(),
    };
    doc.handle_ui_event(UiEvent::PointerDown(event));
    let waker = std::task::Waker::noop();
    let context = std::task::Context::from_waker(waker);
    let _ = doc.poll(Some(context));
    doc.inner.borrow_mut().resolve(0.0);
    let active = doc
        .inner
        .borrow()
        .element_from_point(bar.x as f32, bar.y as f32)
        .unwrap();
    let classes = {
        let inner = doc.inner.borrow();
        inner
            .get_node(active)
            .and_then(|node| node.attr(local_name!("class")))
            .unwrap_or("")
            .to_string()
    };
    assert!(classes.contains("slot-grip-active"), "{classes}");
}

#[test]
fn dom_hit_finds_the_buffer_of_every_open_edge() {
    use blitz_dom::{DocumentConfig, local_name};
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    const WIDTH_PX: u32 = 1_000;
    const HEIGHT_PX: u32 = 800;

    fn surface_probe() -> Element {
        use dioxus::prelude::*;
        let (_pointer_tx, pointer_rx) = crossbeam_channel::unbounded();
        let (hint_tx, _hint_rx) = crossbeam_channel::unbounded();
        use_context_provider(|| crate::layout::DioxusPointerReceiver(pointer_rx));
        use_context_provider(|| crate::SurfaceCursorHint(hint_tx));
        let slots = Project::from_value({
            let mut slots = FiveSlots::default();
            slots.left = open_slot::<Alpha>(TabMount::Eager);
            slots.right = open_slot::<Alpha>(TabMount::Eager);
            slots.bottom = open_slot::<Alpha>(TabMount::Eager);
            slots
        });
        let ui_handle = use_hook(mirror_handle);
        let viewport = Viewport {
            width_px: WIDTH_PX,
            height_px: HEIGHT_PX,
        };
        rsx! { crate::slots::slots_surface { slots, ui_handle, viewport } }
    }

    let mut model = FiveSlots::default();
    model.left = open_slot::<Alpha>(TabMount::Eager);
    model.right = open_slot::<Alpha>(TabMount::Eager);
    model.bottom = open_slot::<Alpha>(TabMount::Eager);
    let surface = layout(
        &model,
        Viewport {
            width_px: WIDTH_PX,
            height_px: HEIGHT_PX,
        },
    );

    let vdom = VirtualDom::new(surface_probe);
    let mut doc = DioxusDocument::new(
        vdom,
        DocumentConfig {
            viewport: Some(BlitzViewport::new(
                WIDTH_PX,
                HEIGHT_PX,
                1.0,
                ColorScheme::Light,
            )),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);

    assert!(GRIP_Z_INDEX < FLOAT_Z_BASE);
    assert!(FLOAT_Z_BASE < MINIMIZED_Z_INDEX);
    for grip in surface.slot_grips {
        let (center, slot) = match grip.side {
            SlotSide::Left => (
                Vec2Px {
                    x: grip.grab.right() - 1,
                    y: grip.grab.y + (grip.grab.h / 2) as i32,
                },
                Vec2Px {
                    x: grip.rect.x - 1,
                    y: grip.rect.y + (grip.rect.h / 2) as i32,
                },
            ),
            SlotSide::Right => (
                Vec2Px {
                    x: grip.grab.x + 1,
                    y: grip.grab.y + (grip.grab.h / 2) as i32,
                },
                Vec2Px {
                    x: grip.rect.right() + 1,
                    y: grip.rect.y + (grip.rect.h / 2) as i32,
                },
            ),
            SlotSide::Top => (
                Vec2Px {
                    x: grip.grab.x + (grip.grab.w / 2) as i32,
                    y: grip.grab.bottom() - 1,
                },
                Vec2Px {
                    x: grip.rect.x + (grip.rect.w / 2) as i32,
                    y: grip.rect.y - 1,
                },
            ),
            SlotSide::Bottom => (
                Vec2Px {
                    x: grip.grab.x + (grip.grab.w / 2) as i32,
                    y: grip.grab.y + 1,
                },
                Vec2Px {
                    x: grip.rect.x + (grip.rect.w / 2) as i32,
                    y: grip.rect.bottom() + 1,
                },
            ),
            SlotSide::Center => continue,
        };
        for point in [center, slot] {
            if !grip.grab.contains(point) {
                continue;
            }
            assert!(!grip.rect.contains(point), "{:?} {point:?}", grip.side);
            let hit = doc
                .inner
                .borrow()
                .element_from_point(point.x as f32, point.y as f32)
                .unwrap();
            let classes = {
                let inner = doc.inner.borrow();
                inner
                    .get_node(hit)
                    .and_then(|node| node.attr(local_name!("class")))
                    .unwrap_or("")
                    .to_string()
            };
            assert!(
                classes.contains("slot-grip-grab"),
                "{:?} {point:?}: {classes}",
                grip.side
            );
            assert!(
                crate::does_catch_events(&doc, hit),
                "{:?} {point:?}",
                grip.side
            );
            let z_index = doc
                .inner
                .borrow()
                .get_node(hit)
                .map(|node| node.z_index())
                .unwrap_or(0);
            assert_eq!(z_index, GRIP_Z_INDEX, "{:?} {point:?}", grip.side);
        }
    }
}

#[test]
fn floats_stay_above_the_grip_buffer() {
    use blitz_dom::{DocumentConfig, local_name};
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    const WIDTH_PX: u32 = 1_000;
    const HEIGHT_PX: u32 = 800;

    fn surface_probe() -> Element {
        use dioxus::prelude::*;
        let (_pointer_tx, pointer_rx) = crossbeam_channel::unbounded();
        let (hint_tx, _hint_rx) = crossbeam_channel::unbounded();
        use_context_provider(|| crate::layout::DioxusPointerReceiver(pointer_rx));
        use_context_provider(|| crate::SurfaceCursorHint(hint_tx));
        let slots = Project::from_value({
            let mut slots = FiveSlots::default();
            slots.left = open_slot::<Alpha>(TabMount::Eager);
            let mut float = float_for::<Alpha>();
            float.size = PercentSize::new(60, 60);
            let _ = slots.float_panels.insert(float);
            slots
        });
        let ui_handle = use_hook(mirror_handle);
        let viewport = Viewport {
            width_px: WIDTH_PX,
            height_px: HEIGHT_PX,
        };
        rsx! { crate::slots::slots_surface { slots, ui_handle, viewport } }
    }

    let mut model = FiveSlots::default();
    model.left = open_slot::<Alpha>(TabMount::Eager);
    let mut float = float_for::<Alpha>();
    float.size = PercentSize::new(60, 60);
    let _ = model.float_panels.insert(float);
    let surface = layout(
        &model,
        Viewport {
            width_px: WIDTH_PX,
            height_px: HEIGHT_PX,
        },
    );
    let grip = surface
        .slot_grips
        .iter()
        .copied()
        .find(|grip| grip.side == SlotSide::Left)
        .unwrap();
    let float = surface.floats[0];

    let left = grip.grab.x.max(float.rect.x);
    let right = grip.grab.right().min(float.rect.right());
    let top = grip.grab.y.max(float.rect.y);
    let bottom = grip.grab.bottom().min(float.rect.bottom());
    assert!(left < right && top < bottom);

    let vdom = VirtualDom::new(surface_probe);
    let mut doc = DioxusDocument::new(
        vdom,
        DocumentConfig {
            viewport: Some(BlitzViewport::new(
                WIDTH_PX,
                HEIGHT_PX,
                1.0,
                ColorScheme::Light,
            )),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);

    let overlap = Vec2Px {
        x: (left + right) / 2,
        y: (top + bottom) / 2,
    };
    {
        let inner = doc.inner.borrow();
        let chain = inner.elements_from_point(overlap.x as f32, overlap.y as f32);
        let hit_float = chain.iter().any(|id| {
            inner
                .get_node(*id)
                .and_then(|node| node.attr(local_name!("class")))
                .is_some_and(|class| class.split_whitespace().any(|word| word == "slot-float"))
        });
        assert!(hit_float, "{overlap:?}");
    }

    let grip_point = Vec2Px {
        x: grip.grab.x + 1,
        y: 1,
    };
    assert!(grip.grab.contains(grip_point), "{grip_point:?}");
    let hit = doc
        .inner
        .borrow()
        .element_from_point(grip_point.x as f32, grip_point.y as f32)
        .unwrap();
    let classes = {
        let inner = doc.inner.borrow();
        inner
            .get_node(hit)
            .and_then(|node| node.attr(local_name!("class")))
            .unwrap_or("")
            .to_string()
    };
    assert!(classes.contains("slot-grip-grab"), "{classes}");
}

#[test]
fn captured_positions_move_a_float_through_the_surface_edge() {
    let viewport = viewport();
    let bounds = float_anchor(viewport);
    let mut slots = FiveSlots::default();
    slots.float_panels.insert(float_for::<Alpha>()).unwrap();
    let keyboard = layout(&slots, viewport).floats[0].raw;
    let target = PanelKey::Float(keyboard);
    let start = layout(&slots, viewport).floats[0].rect;
    let origin = Vec2Px { x: 500, y: 250 };

    let drag_to = |slots: &mut FiveSlots, pointer: Vec2Px| {
        let mut queue = CommandQueue::default();
        queue.push_surface(
            target,
            MoveFloat {
                bounds,
                viewport,
                start,
                delta: Vec2Px {
                    x: pointer.x - origin.x,
                    y: pointer.y - origin.y,
                },
            },
        );
        queue.apply(slots);
    };

    drag_to(&mut slots, Vec2Px { x: 600, y: 300 });
    let panel = slots
        .float_panels
        .float_by_key(FloatKey::from_raw(keyboard))
        .unwrap();
    assert_eq!(
        panel.position,
        FreePanelPosition::Offset(Percent::new(45), Percent::new(45))
    );

    // The pointer leaves the surface, so the panel stops at the edge.
    drag_to(&mut slots, Vec2Px { x: 1_200, y: 700 });
    let panel = slots
        .float_panels
        .float_by_key(FloatKey::from_raw(keyboard))
        .unwrap();
    assert_eq!(
        panel.position,
        FreePanelPosition::Offset(Percent::new(70), Percent::new(70))
    );

    // Returning to the surface resumes from the press origin without a jump.
    drag_to(&mut slots, Vec2Px { x: 600, y: 300 });
    let panel = slots
        .float_panels
        .float_by_key(FloatKey::from_raw(keyboard))
        .unwrap();
    assert_eq!(
        panel.position,
        FreePanelPosition::Offset(Percent::new(45), Percent::new(45))
    );
}

#[test]
fn hovering_the_selected_tab_keeps_its_shape_and_brightens_its_color() {
    use blitz_dom::DocumentConfig;
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    const STRUCTURE: &str = include_str!("style.css");
    const THEME: &str = include_str!("../../dx_assets/themes/dark.css");

    let module_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("slots")
        .join("style.css");
    let scoped =
        manganis_core::transform_css(STRUCTURE, &manganis_core::create_module_hash(&module_path))
            .unwrap();
    let css = format!("{STRUCTURE}\n{scoped}\n{THEME}");

    #[derive(Props, Clone, PartialEq)]
    struct ProbeProps {
        css: String,
    }

    fn probe(props: ProbeProps) -> Element {
        use super::style::SlotsStyle;

        rsx! {
            style { "{props.css}" }
            button {
                id: "target",
                class: "slot-tab-active {SlotsStyle::slot_tab_active}",
                span { id: "label", "Alpha" }
            }
        }
    }

    let mut doc = DioxusDocument::new(
        VirtualDom::new_with_props(probe, ProbeProps { css }),
        DocumentConfig {
            viewport: Some(BlitzViewport::new(400, 200, 1.0, ColorScheme::Dark)),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);

    let (target, label_before, target_before, background_before) = {
        let inner = doc.inner.borrow();
        let target = inner.get_element_by_id("target").expect("target");
        let label = inner.get_element_by_id("label").expect("label");
        (
            target,
            inner.get_client_bounding_rect(label).expect("label rect"),
            inner.get_client_bounding_rect(target).expect("target rect"),
            inner.resolved_style_value(target, "background-color"),
        )
    };

    let hovered = doc.inner.borrow_mut().set_hover_to(
        (target_before.x + target_before.width / 2.0) as f32,
        (target_before.y + target_before.height / 2.0) as f32,
    );
    assert!(hovered);
    doc.inner.borrow_mut().resolve(0.0);

    let (label_after, target_after, background_after) = {
        let inner = doc.inner.borrow();
        let label = inner.get_element_by_id("label").expect("label");
        (
            inner.get_client_bounding_rect(label).expect("label rect"),
            inner.get_client_bounding_rect(target).expect("target rect"),
            inner.resolved_style_value(target, "background-color"),
        )
    };

    assert_eq!(label_after, label_before);
    assert_eq!(target_after, target_before);
    assert_ne!(background_after, background_before);
    assert!(
        !background_after.contains("70, 70, 70"),
        "selected tab took the plain button hover color: {background_after}"
    );
}

#[test]
fn hovering_a_button_keeps_its_text_position() {
    use blitz_dom::DocumentConfig;
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;

    const STRUCTURE: &str = include_str!("style.css");
    const THEME: &str = include_str!("../../dx_assets/themes/dark.css");

    let module_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("slots")
        .join("style.css");
    let scoped =
        manganis_core::transform_css(STRUCTURE, &manganis_core::create_module_hash(&module_path))
            .unwrap();
    let css = format!("{STRUCTURE}\n{scoped}\n{THEME}");

    #[derive(Props, Clone, PartialEq)]
    struct ProbeProps {
        css: String,
    }

    fn probe(props: ProbeProps) -> Element {
        use super::style::SlotsStyle;

        rsx! {
            style { "{props.css}" }
            button {
                id: "target",
                class: "{SlotsStyle::slot_tab}",
                span { id: "label", "Button" }
            }
        }
    }

    let mut doc = DioxusDocument::new(
        VirtualDom::new_with_props(probe, ProbeProps { css }),
        DocumentConfig {
            viewport: Some(BlitzViewport::new(400, 200, 1.0, ColorScheme::Dark)),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);

    let (target, label_before, target_before, background_before) = {
        let inner = doc.inner.borrow();
        let target = inner.get_element_by_id("target").expect("target");
        let label = inner.get_element_by_id("label").expect("label");
        (
            target,
            inner.get_client_bounding_rect(label).expect("label rect"),
            inner.get_client_bounding_rect(target).expect("target rect"),
            inner.resolved_style_value(target, "background-color"),
        )
    };

    let hovered = doc.inner.borrow_mut().set_hover_to(
        (target_before.x + target_before.width / 2.0) as f32,
        (target_before.y + target_before.height / 2.0) as f32,
    );
    assert!(hovered);
    doc.inner.borrow_mut().resolve(0.0);

    let (label_after, target_after, background_after) = {
        let inner = doc.inner.borrow();
        let label = inner.get_element_by_id("label").expect("label");
        (
            inner.get_client_bounding_rect(label).expect("label rect"),
            inner.get_client_bounding_rect(target).expect("target rect"),
            inner.resolved_style_value(target, "background-color"),
        )
    };

    assert_eq!(label_after, label_before);
    assert_eq!(target_after, target_before);
    assert_ne!(background_after, background_before);
}

fn class_boxes(doc: &dioxus_native::DioxusDocument, class: &str) -> Vec<blitz_dom::BoundingRect> {
    use blitz_dom::LocalName;

    let inner = doc.inner.borrow();
    let mut boxes = Vec::new();
    let mut pending = vec![inner.root_element().id];

    while let Some(node_id) = pending.pop() {
        let Some(node) = inner.get_node(node_id) else {
            continue;
        };
        if let Some(element) = node.element_data()
            && element
                .attr(LocalName::from("class"))
                .is_some_and(|attrs| attrs.split_ascii_whitespace().any(|part| part == class))
            && let Some(rect) = inner.get_client_bounding_rect(node_id)
        {
            boxes.push(rect);
        }
        pending.extend(node.children.iter().copied());
    }

    boxes
}

#[test]
fn narrow_title_bar_keeps_ops_clear_of_tabs() {
    use blitz_dom::DocumentConfig;
    use blitz_traits::shell::{ColorScheme, Viewport as BlitzViewport};
    use dioxus::prelude::*;
    use dioxus_core::VirtualDom;
    use dioxus_native::DioxusDocument;
    use manganis_core::{create_module_hash, transform_css};
    use std::path::Path;

    const STRUCTURE: &str = include_str!("style.css");
    const THEME: &str = include_str!("../../dx_assets/themes/dark.css");

    #[derive(Props, Clone, PartialEq)]
    struct ProbeProps {
        css: String,
    }

    fn probe(props: ProbeProps) -> Element {
        let (_pointer_tx, pointer_rx) = crossbeam_channel::unbounded();
        let (hint_tx, _hint_rx) = crossbeam_channel::unbounded();
        use_context_provider(|| crate::layout::DioxusPointerReceiver(pointer_rx));
        use_context_provider(|| crate::SurfaceCursorHint(hint_tx));
        let slots = Project::from_value({
            let mut slots = FiveSlots::default();
            slots.left = Slot {
                title_bar: TitleBar::Enabled {
                    group: group(TabMount::Eager),
                    ops: TitleOps::default(),
                },
                active_tab: Some(ActiveTab::new::<Alpha>()),
                state: SlotState::Open,
            };
            slots
        });
        let ui_handle = use_hook(mirror_handle);
        let viewport = Viewport {
            width_px: 240,
            height_px: 240,
        };
        rsx! {
            style { "{props.css}" }
            crate::slots::slots_surface { slots, ui_handle, viewport }
        }
    }

    let module_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("slots")
        .join("style.css");
    let scoped = transform_css(STRUCTURE, &create_module_hash(&module_path)).unwrap();
    let css = format!("{STRUCTURE}\n{scoped}\n{THEME}");

    let mut doc = DioxusDocument::new(
        VirtualDom::new_with_props(probe, ProbeProps { css }),
        DocumentConfig {
            viewport: Some(BlitzViewport::new(240, 240, 1.0, ColorScheme::Dark)),
            ..Default::default()
        },
    );
    doc.initial_build();
    doc.inner.borrow_mut().resolve(0.0);

    let tabs = class_boxes(&doc, "slot-tab")
        .into_iter()
        .chain(class_boxes(&doc, "slot-tab-active"))
        .collect::<Vec<_>>();
    let ops = class_boxes(&doc, "slot-op");

    assert_eq!(tabs.len(), 2, "{tabs:?}");
    assert_eq!(ops.len(), 2, "{ops:?}");

    let tabs_right = tabs
        .iter()
        .map(|rect| rect.x + rect.width)
        .fold(f64::MIN, f64::max);
    let ops_left = ops.iter().map(|rect| rect.x).fold(f64::MAX, f64::min);
    assert!(
        tabs_right <= ops_left + 0.5,
        "tabs overlap ops: tabs {tabs:?} ops {ops:?}"
    );

    let title = class_boxes(&doc, "slot-title")
        .into_iter()
        .find(|rect| {
            tabs.iter()
                .any(|tab| tab.x >= rect.x - 0.5 && tab.x < rect.x + rect.width)
        })
        .expect("title bar");
    for tab in &tabs {
        assert!(tab.width <= 4.5, "tab did not shrink: {tab:?}");
        assert!(
            tab.x >= title.x - 0.5 && tab.x + tab.width <= title.x + title.width + 0.5,
            "tab clipped: {tab:?} title {title:?}"
        );
    }
    for op in &ops {
        assert!(
            op.x >= title.x - 0.5 && op.x + op.width <= title.x + title.width + 0.5,
            "op clipped: {op:?} title {title:?}"
        );
    }
}
