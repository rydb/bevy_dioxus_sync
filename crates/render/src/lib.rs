extern crate self as bevy_dioxus_render;

pub use manganis;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::ui_cursor::UiCursor;
use bevy_asset::{RenderAssetUsages, prelude::*};
use bevy_camera::visibility::RenderLayers;
use bevy_camera::{Camera, Camera3d, ClearColorConfig};
use bevy_derive::Deref;
use bevy_dioxus_interop::DioxusMessage;
use bevy_dioxus_tracing::{debug, debug_span, error, trace, warn};
use bevy_ecs::prelude::*;
use bevy_image::prelude::*;
use bevy_material::AlphaMode;
use bevy_math::prelude::*;
use bevy_mesh::{Mesh, Mesh3d, VertexAttributeValues};
use bevy_pbr::{MeshMaterial3d, StandardMaterial};
use bevy_render::{
    Extract,
    render_asset::RenderAssets,
    renderer::{RenderDevice, RenderQueue},
    texture::GpuImage,
};
use bevy_shape::Rectangle;
use bevy_time::{Time, Virtual};
use bevy_transform::components::Transform;
use bevy_utils::default;
use bevy_window::{CursorIcon, prelude::*};
use blitz_dom::local_name;
use blitz_traits::node_id::NodeId;
use blitz_traits::shell::ColorScheme;
use crossbeam_channel::{Receiver, Sender};
use dioxus::html::elements::*;
use dioxus::html::link::link;
use dioxus_bevy_signals::query::single::use_bevy_single;
use dioxus_bevy_signals::query::{
    ComponentMirrorHandle, Project, use_bevy_query, use_project_field, use_project_field_opt,
    use_project_or_default,
};
use dioxus_core::Element;
use dioxus_core_macro::{Props, component, rsx};
use dioxus_hooks::{use_context, use_context_provider, use_future, use_memo, use_signal};
use dioxus_html::extensions::LinkExtension;
use dioxus_native::DioxusDocument;
use dioxus_signals::{ReadableExt, WritableExt};
use vello::{RenderParams, Renderer as VelloRenderer, Scene, peniko::color::AlphaColor};
use wgpu::{Extent3d, TextureDimension, TextureFormat};

use crate::layout::{DioxusUi, DioxusViewportReceiver, LayoutSystem};
use crate::schedule::{EchoEnabled, EchoPending};
use crate::slots::{FiveSlots, Viewport, slots_surface};
use crate::worker::{VdomCommand, VdomResult, VdomThreadRegistry};

pub const SCALE_FACTOR: f32 = 1.0;
pub const COLOR_SCHEME: ColorScheme = ColorScheme::Light;

/// Multiplier applied to mesh dimensions to determine UI render resolution.
pub const RESOLUTION_SCALE: f32 = 500.0;

/// Longest a worker waits for a mirrored value before rendering anyway.
const ECHO_STALL_TIMEOUT: Duration = Duration::from_millis(250);

/// CSS class name used to mark DOM elements that consume input events.
pub const CATCH_EVENTS_CLASS: &str = "catch-events";

/// Decides whether a document owns a pointer at a node.
pub fn document_owns_point(dioxus_doc: &DioxusDocument, node_id: NodeId) -> bool {
    does_catch_events(dioxus_doc, node_id)
}

/// Walks up the DOM from a node checking for the catch-events class.
pub fn does_catch_events(dioxus_doc: &DioxusDocument, node_id: NodeId) -> bool {
    if let Some(node) = dioxus_doc.inner.borrow().get_node(node_id) {
        let class = node.attr(local_name!("class")).unwrap_or("");
        if class
            .split_whitespace()
            .any(|word| word == CATCH_EVENTS_CLASS)
        {
            true
        } else if let Some(parent) = node.parent {
            does_catch_events(dioxus_doc, parent)
        } else {
            false
        }
    } else {
        false
    }
}

bitflags::bitflags! {
    /// Bitmask indicating which dioxus UI space is currently being interacted with.
    /// Mutually exclusive: only one space (or none) is active per frame.
    #[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
    pub struct DioxusUiPickFilter: u8 {
        /// No dioxus UI space is being interacted with.
        const NONE = 0;
        /// The window overlay DOM has caught input.
        const WINDOW_SPACE = 1 << 0;
        /// A world-space UI quad has been picked.
        const WORLD_SPACE = 1 << 1;
    }
}

/// Tracks which dioxus UI space owns pointer input this frame.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct DioxusUiPickState {
    pub active: DioxusUiPickFilter,
}

/// Last hit test outcome reported by each dioxus document.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct DioxusUiHitState {
    pub window_space_caught: bool,
    pub world_space_caught: bool,
}

/// Ordered before any system that dispatches input to a document.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct DioxusInputRouting;

/// Painted scene waiting for the next render tick.
pub struct PaintedScene {
    pub entity: Entity,
    pub scene: Scene,
    pub width: u32,
    pub height: u32,
}

/// Scenes painted by workers since the last render tick.
#[derive(Resource, Default)]
pub struct PendingScenes {
    pub scenes: Vec<PaintedScene>,
}

/// Cursor hints reported by dioxus ui workers.
#[derive(Resource, Default)]
pub struct DioxusUiCursors(pub HashMap<Entity, UiCursor>);

/// Cursor forced while a drag owns the pointer.
#[derive(Resource, Default)]
pub struct DioxusUiCursorOverride(pub Option<bevy_window::SystemCursorIcon>);

/// Sends cursor hints from a surface to bevy.
#[derive(Resource, Clone)]
pub struct SurfaceCursorHint(pub crossbeam_channel::Sender<Option<bevy_window::SystemCursorIcon>>);

/// Receives cursor hints from surfaces.
#[derive(Resource)]
pub struct CursorOverrideReceiver(
    pub crossbeam_channel::Receiver<Option<bevy_window::SystemCursorIcon>>,
);

/// Drains the latest cursor hint.
pub fn apply_cursor_override(
    receiver: Res<CursorOverrideReceiver>,
    mut forced: ResMut<DioxusUiCursorOverride>,
) {
    while let Ok(cursor) = receiver.0.try_recv() {
        forced.0 = cursor;
    }
}

/// Drains worker results every frame so hit tests do not wait for a render tick.
pub fn drain_worker_results(
    mut registry: NonSendMut<VdomThreadRegistry>,
    window_uis: Query<Entity, With<DioxusWindowUiQuad>>,
    world_space_uis: Query<Entity, (With<DioxusUiQuad>, Without<DioxusWindowUiQuad>)>,
    mut hit_state: ResMut<DioxusUiHitState>,
    mut pending: ResMut<PendingScenes>,
    echo_enabled: Res<EchoEnabled>,
    mut echo_pending: ResMut<EchoPending>,
    mut cursors: ResMut<DioxusUiCursors>,
    time: Res<Time<Virtual>>,
) {
    let now = time.elapsed();

    for (entity, worker) in &mut registry.workers {
        while let Ok(result) = worker.result_rx.try_recv() {
            match result {
                VdomResult::SceneReady {
                    scene,
                    width,
                    height,
                } => {
                    pending.scenes.push(PaintedScene {
                        entity: *entity,
                        scene,
                        width,
                        height,
                    });
                }
                VdomResult::HitTestResult { entity: e, caught } => {
                    if window_uis.contains(e) {
                        hit_state.window_space_caught = caught;
                    } else if world_space_uis.contains(e) {
                        hit_state.world_space_caught = caught;
                    }
                }
                VdomResult::Cursor { entity: e, cursor } => match cursor {
                    Some(cursor) => {
                        cursors.0.insert(e, cursor);
                    }
                    None => {
                        cursors.0.remove(&e);
                    }
                },
                VdomResult::NeedsEcho { .. } => {
                    if echo_enabled.0 {
                        echo_pending.0.push((*entity, now));
                    } else {
                        let _ = worker.cmd_tx.try_send(VdomCommand::Echoed);
                    }
                }
                VdomResult::ShutdownAck => {
                    debug!("vdom worker for {} acknowledged shutdown", entity);
                }
            }
        }
    }
}

/// Applies the cursor requested by the dioxus ui under the pointer.
pub fn apply_ui_cursor(
    cursors: Res<DioxusUiCursors>,
    forced: Res<DioxusUiCursorOverride>,
    window_uis: Query<Entity, With<DioxusWindowUiQuad>>,
    world_uis: Query<Entity, (With<DioxusUiQuad>, Without<DioxusWindowUiQuad>)>,
    windows: Query<(Entity, Option<&CursorIcon>), With<Window>>,
    mut commands: Commands,
) {
    let window_cursor = window_uis
        .iter()
        .find_map(|entity| cursors.0.get(&entity).copied());
    let world_cursor = world_uis
        .iter()
        .find_map(|entity| cursors.0.get(&entity).copied())
        .filter(|cursor| *cursor != UiCursor::Default);
    let desired = forced
        .0
        .or_else(|| {
            world_cursor
                .or(window_cursor)
                .map(|cursor| cursor.system_icon())
        })
        .unwrap_or(bevy_window::SystemCursorIcon::Default);
    let icon = CursorIcon::System(desired);
    for (entity, current) in &windows {
        if current != Some(&icon) {
            commands.entity(entity).insert(icon.clone());
        }
    }
}

pub mod draft_value;
pub mod layout;
pub(crate) mod net_provider;
pub mod plugins;
pub(crate) mod schedule;
pub mod select_all_on_focus;
pub mod slots;
pub mod text_input;
pub mod ui_cursor;
pub mod worker;

/// Extraction-side mirror of texture handles, keyed by the quad entity.
#[derive(Resource, Default)]
struct ExtractedTextureImages(pub HashMap<Entity, Handle<Image>>);

/// Root ui that hosts the surface layout.
#[component]
pub fn dioxus_ui(entity: Entity) -> Element {
    let viewport_receiver = use_context::<DioxusViewportReceiver>();
    let ui_collection = use_bevy_query::<(Entity, &mut DioxusUi), (), _>(|(ui,), _| Some(ui));
    let ui = use_project_or_default(
        (entity, ui_collection),
        |ui: &DioxusUi| Some(ui),
        DioxusUi::default(),
    );
    let layout = use_project_field(ui, |ui: &DioxusUi| &ui.layout);
    let ui_handle = ui_collection.component_handle::<DioxusUi>(entity);
    use_context_provider(|| ui_handle.clone());

    let viewport_size = use_signal(|| Option::<(u32, u32)>::None);

    use_future(move || {
        let value = viewport_receiver.clone();
        async move {
            let mut viewport_size = viewport_size;
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

            std::thread::spawn(move || {
                while let Ok(size) = value.0.recv() {
                    if tx.send(size).is_err() {
                        break;
                    }
                }
            });

            loop {
                tokio::select! {
                    Some(size) = rx.recv() => {
                        viewport_size.set(Some(size));
                    }
                    else => break,
                }
            }
        }
    });
    use_context_provider(|| viewport_size);

    let layout = layout.read();
    let Some(layout) = layout.as_ref() else {
        return rsx! {};
    };
    let Some(ui_handle) = ui_handle else {
        return rsx! {};
    };
    rsx! {
        match layout {
            LayoutSystem::Raw(render) => rsx! {
                raw_layout_host { render: RawLayout(*render) }
            },
            LayoutSystem::FiveSlots(_) => rsx! {
                five_slots_layout_host { ui, ui_handle }
            },
        }
    }
}

// /// Renders the layout requested for a surface.
// fn layout_system(entity: Entity, layout: TrackedReadGuard<DioxusUi>) -> Element {
//     match layout {
//         LayoutSystem::Raw(render) => rsx! {
//             raw_layout { render: RawLayout(render) }
//         },
//         LayoutSystem::FiveSlots(slots) => rsx! {
//             five_slots_layout { entity, slots }
//         },
//     }
// }

/// Renderer for a raw layout.
#[derive(Clone, Copy, Debug)]
struct RawLayout(fn() -> Element);

impl PartialEq for RawLayout {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// Hosts a raw layout so its hooks keep their own scope.
#[component]
fn raw_layout_host(render: RawLayout) -> Element {
    (render.0)()
}

/// Derives the five slots project and mounts the surface.
#[component]
fn five_slots_layout_host(
    ui: Project<DioxusUi>,
    ui_handle: ComponentMirrorHandle<DioxusUi>,
) -> Element {
    let slots = use_project_field_opt(ui, |ui: &DioxusUi| match &ui.layout {
        Some(LayoutSystem::FiveSlots(slots)) => Some(slots),
        _ => None,
    });
    let Some(slots) = slots else {
        return rsx! {};
    };
    rsx! {
        five_slots_layout { slots, ui_handle }
    }
}

/// Hosts the five slot surface and its window viewport.
#[component]
fn five_slots_layout(
    slots: Project<FiveSlots>,
    ui_handle: ComponentMirrorHandle<DioxusUi>,
) -> Element {
    let theme = use_project_field(slots, |slots: &FiveSlots| &slots.theme);
    let (_window, resolution) =
        use_bevy_single::<(Entity, &mut DioxusUiResolution), With<DioxusWindowUiQuad>>();
    let viewport = use_memo(move || match resolution.read() {
        Ok(resolution) if resolution.0 > 0 && resolution.1 > 0 => Some(Viewport {
            width_px: resolution.0,
            height_px: resolution.1,
        }),
        _ => None,
    });

    rsx! {
        link {
            key: "{theme.read().id}",
            rel: "stylesheet",
            href: "{theme.read().asset}",
        }
        if let Some(viewport) = viewport.read().as_ref() {
            slots_surface { slots, ui_handle, viewport: *viewport }
        }
    }
}

/// Marks camera as dioxus window ui camera
///
/// TODO: Add multi-window support
#[derive(Component)]
pub struct DioxusWindowUiCamera;

/// Marks an entity as a DOM-backed render surface.
#[derive(Component)]
#[require(Mesh3d)]
pub struct DioxusUiQuad {
    pub handle: Option<Handle<Image>>,
    /// computed width and height of render surface based on attached bevy mesh
    pub computed_wh: Option<Vec2>,
    /// Half-extents of the quad in local mesh space.
    /// Used to convert world-space raycast hits into UV coordinates for picking.
    pub local_half_extents: Option<Vec2>,
}

impl Default for DioxusUiQuad {
    fn default() -> Self {
        Self {
            handle: None,
            computed_wh: None,
            local_half_extents: None,
        }
    }
}

/// Recompute dioxus ui quad surface whenever the associated mesh for it edited
fn recompute_dioxus_ui_quad_surface(
    mut surfaces: Query<(
        Entity,
        &Mesh3d,
        &mut DioxusUiQuad,
        Option<&DioxusUiResolution>,
    )>,
    meshes: Res<Assets<Mesh>>,
) {
    for (_e, surface, mut ui, resolution) in &mut surfaces {
        let id = surface.id();
        let Some(surface) = meshes.get(id) else {
            warn!("surface id not valid for? {}", id);
            continue;
        };

        let Some(VertexAttributeValues::Float32x3(positions)) =
            surface.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            warn!("surface doesn't have Float32x3 positions? {}", id);
            continue;
        };

        let Some(points) = positions.get(0..4) else {
            warn!(
                "shape does not have 4 points. Point total for {}: {}",
                id,
                positions.len()
            );
            continue;
        };

        if points.len() > 4 {
            warn!(
                "quads are computed from rectangles, not other shapes. Exiting early for performance. Expected 4 points for: {}, got: {}",
                id,
                positions.len()
            );
            continue;
        }

        let first = points[0];

        let mut x_max = first[0];
        let mut x_min = first[0];
        let mut y_max = first[1];
        let mut y_min = first[1];

        for point in points.iter().skip(1) {
            let x = point[0];
            let y = point[1];
            if x > x_max {
                x_max = x;
            }
            if x < x_min {
                x_min = x;
            }
            if y > y_max {
                y_max = y;
            }
            if y < y_min {
                y_min = y;
            }
        }

        let half_extents = Some(Vec2 {
            x: (x_max - x_min) / 2.0,
            y: (y_max - y_min) / 2.0,
        });

        let (width, height) = if let Some(res) = resolution {
            (res.0 as f32, res.1 as f32)
        } else {
            (
                (x_max - x_min) * RESOLUTION_SCALE,
                (y_max - y_min) * RESOLUTION_SCALE,
            )
        };
        let new_wh = Some(Vec2 {
            x: width,
            y: height,
        });

        // Only change the quad if the underlying value actually changed
        if ui.computed_wh == new_wh && ui.local_half_extents == half_extents {
            continue;
        }

        ui.computed_wh = new_wh;
        ui.local_half_extents = half_extents;

        debug!("re-computed wh for {}: {:?}", _e, ui.computed_wh);
    }
}

/// Sends resize commands to VDOM workers when the ui quad dimensions change.
fn recompute_blitz_render_surfaces(
    quads: Query<(Entity, &DioxusUiQuad), Changed<DioxusUiQuad>>,
    registry: NonSend<VdomThreadRegistry>,
) {
    for (e, quad) in quads {
        let Some(wh) = quad.computed_wh else {
            continue;
        };
        let Some(worker) = registry.workers.get(&e) else {
            continue;
        };
        let _ = worker
            .cmd_tx
            .try_send(VdomCommand::Resize(wh.x as u32, wh.y as u32));
        trace!(
            "sent resize command for {}: {}x{}",
            e, wh.x as u32, wh.y as u32
        );
    }
}

#[derive(Debug)]
struct RenderTexture {
    pub texture_view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

pub fn create_ui_texture(width: u32, height: u32) -> Image {
    let mut image = Image::new_fill(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0u8; 4],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage = wgpu::TextureUsages::COPY_DST
        | wgpu::TextureUsages::STORAGE_BINDING
        | wgpu::TextureUsages::TEXTURE_BINDING;
    // Vello stores sRGB bytes, so sampling uses an sRGB view restricted to texture binding.
    image.texture_descriptor.view_formats = &[TextureFormat::Rgba8UnormSrgb];
    image.texture_view_descriptor = Some(wgpu::TextureViewDescriptor {
        format: Some(TextureFormat::Rgba8UnormSrgb),
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        ..wgpu::TextureViewDescriptor::default()
    });
    image
}

fn extract_texture_images(
    mut commands: Commands,
    quad_query: Extract<Query<(Entity, &DioxusUiQuad)>>,
    mut last_handles: Local<HashMap<Entity, Handle<Image>>>,
    extracted_images: Option<Res<ExtractedTextureImages>>,
) {
    let mut to_extract = HashMap::new();

    for (entity, quad) in &quad_query {
        let Some(handle) = &quad.handle else {
            continue;
        };
        let prev_still_pending = extracted_images
            .as_ref()
            .map_or(false, |e| e.0.contains_key(&entity));
        let handle_changed = last_handles.get(&entity) != Some(handle);

        if prev_still_pending && !handle_changed {
            continue;
        }

        to_extract.insert(entity, handle.clone());
        last_handles.insert(entity, handle.clone());
    }

    if !to_extract.is_empty() {
        commands.insert_resource(ExtractedTextureImages(to_extract));
    }
}

#[derive(Resource, Deref, Debug)]
struct MainWorldReceiver(Receiver<(Entity, RenderTexture)>);

#[derive(Resource, Deref, Debug)]
struct RenderWorldSender(Sender<(Entity, RenderTexture)>);

fn texture_getter_system(
    sender: Res<RenderWorldSender>,
    mut extracted_images: ResMut<ExtractedTextureImages>,
    gpu_images: Res<RenderAssets<GpuImage>>,
) {
    let mut processed: Vec<Entity> = Vec::new();

    for (entity, image_handle) in &extracted_images.0 {
        if let Some(gpu_image) = gpu_images.get(image_handle) {
            let write_view =
                (&*gpu_image.texture).create_view(&wgpu::TextureViewDescriptor::default());
            let _ = sender.send((
                *entity,
                RenderTexture {
                    texture_view: write_view,
                    width: gpu_image.texture_descriptor.size.width,
                    height: gpu_image.texture_descriptor.size.height,
                },
            ));
            processed.push(*entity);
        }
    }

    for entity in processed {
        extracted_images.0.remove(&entity);
    }
}

#[derive(Resource)]
struct AnimationTime(Instant);

/// Sends a Poll command to every VDOM worker at the start of each frame.
fn dispatch_vdom_polls(
    mut registry: NonSendMut<VdomThreadRegistry>,
    animation_epoch: Res<AnimationTime>,
    time: Res<Time<Virtual>>,
    mut echo_pending: ResMut<EchoPending>,
) {
    let animation_time = animation_epoch.0.elapsed().as_secs_f64();
    let now = time.elapsed();

    // Never leave a worker waiting when the sync stops answering echoes.
    echo_pending.0.retain(|(entity, since)| {
        if now.saturating_sub(*since) > ECHO_STALL_TIMEOUT {
            if let Some(worker) = registry.workers.get(entity) {
                let _ = worker.cmd_tx.try_send(VdomCommand::Echoed);
            }
            false
        } else {
            true
        }
    });

    for (_entity, worker) in &mut registry.workers {
        let _ = worker.cmd_tx.try_send(VdomCommand::Poll { animation_time });
    }
}

/// Renders scenes painted since the last render tick to GPU textures.
fn collect_and_render_vdom_scenes(
    mut vello_renderer: NonSendMut<VelloRenderer>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    receiver: Res<MainWorldReceiver>,
    images: Res<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut quad_query: Query<(Entity, &mut MeshMaterial3d<StandardMaterial>, &DioxusUiQuad)>,
    mut cached_textures: Local<HashMap<Entity, RenderTexture>>,
    mut pending: ResMut<PendingScenes>,
) {
    let _ = debug_span!("total vdom(s) render time").entered();

    // Handle incoming GPU textures from the render world.
    cached_textures.retain(|entity, _| quad_query.contains(*entity));

    while let Ok((entity, texture)) = receiver.try_recv() {
        for (quad_entity, mut mat, quad) in quad_query.iter_mut() {
            if quad_entity != entity {
                continue;
            }
            let Some(handle) = &quad.handle else {
                continue;
            };
            if let Some(img) = images.get(handle) {
                let sz = img.texture_descriptor.size;
                if texture.width == sz.width && texture.height == sz.height {
                    let Some(mut material) = materials.get_mut(&mut mat.0) else {
                        warn!("material missing for ui quad {}", quad_entity);
                        continue;
                    };
                    material.base_color_texture = Some(handle.clone());
                }
            }
        }
        cached_textures.insert(entity, texture);
    }

    for scene in pending.scenes.drain(..) {
        let Some(texture) = cached_textures.get(&scene.entity) else {
            continue;
        };
        let span = debug_span!("paint_scene collection", entity = %scene.entity).entered();
        if let Err(_err) = vello_renderer.render_to_texture(
            render_device.wgpu_device(),
            &render_queue,
            &scene.scene,
            &texture.texture_view,
            &RenderParams {
                base_color: AlphaColor::TRANSPARENT,
                width: scene.width,
                height: scene.height,
                antialiasing_method: vello::AaConfig::Area,
            },
        ) {
            error!(
                "failed to render ui for {} to texture: {}",
                scene.entity, _err
            );
        }
        span.exit();
    }
}

/// Cleans up worker threads when their associated entities are despawned.
fn cleanup_vdom_workers(
    mut removed: RemovedComponents<DioxusUiQuad>,
    mut registry: NonSendMut<VdomThreadRegistry>,
) {
    for entity in removed.read() {
        if let Some(mut worker) = registry.workers.remove(&entity) {
            let _ = worker.cmd_tx.send(VdomCommand::Shutdown);
            if let Some(handle) = worker.thread.take() {
                let _ = handle.join();
            }
            debug!("cleaned up vdom worker for {}", entity);
        }
    }
}

const WINDOW_UI_RENDER_LAYER: RenderLayers = RenderLayers::layer(1);

/// Marks an entity with ui quad as a window for window specific systems.
#[derive(Component)]
pub struct DioxusWindowUiQuad;

/// Sets the logical CSS viewport resolution for a dioxus UI quad.
///
/// TODO: decide best practice on how to correlate this with dioxus ui quad surface
#[derive(Component, Clone, Copy)]
pub struct DioxusUiResolution(pub u32, pub u32);

/// initialize textures for quads
fn initialize_textures_for_quads(
    quads: Query<(Entity, &mut DioxusUiQuad), Without<MeshMaterial3d<StandardMaterial>>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (e, mut quad) in quads {
        // initialize texture after computed_wh is created
        let Some(wh) = quad.computed_wh else { continue };

        let image = create_ui_texture(wh.x as u32, wh.y as u32);

        let handle = images.add(image);
        commands
            .entity(e)
            .insert(MeshMaterial3d(materials.add(StandardMaterial {
                base_color_texture: Some(handle.clone()),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            })));
        quad.handle = Some(handle);
        debug!("Initialized texture for: {}", e);
    }
}

/// Set up window surface + camera for window.
fn setup_window_surface(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    windows: Query<(Entity, &Window)>,
) {
    let Some((_e, window)) = windows.iter().next() else {
        warn!("no window found, skipping dioxus ui initialization");
        return;
    };
    if windows.iter().len() > 1 {
        warn!(
            "window setup only implemented for one window. TODO: decide how to resolve multiple windows, for now. Skipping"
        );
        return;
    }

    let wh = window.physical_size();
    let aspect = wh.x as f32 / wh.y as f32;

    // Derive frustum height so that viewport resolution matches the window:
    let fov = std::f32::consts::PI / 4.0;
    let visible_height = wh.y as f32 / RESOLUTION_SCALE;
    let visible_width = visible_height * aspect;
    let distance = visible_height / (2.0 * (fov / 2.0).tan());

    let _ui_entity = commands
        .spawn((
            Mesh3d(meshes.add(Rectangle::new(visible_width, visible_height))),
            Transform::from_xyz(0.0, 0.0, 0.0),
            DioxusUi::default(),
            DioxusUiResolution(wh.x, wh.y),
            DioxusWindowUiQuad,
            WINDOW_UI_RENDER_LAYER,
        ))
        .id();

    let _camera = commands.spawn((
        Camera3d::default(),
        Camera {
            order: isize::MAX,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, distance),
        WINDOW_UI_RENDER_LAYER,
        DioxusWindowUiCamera,
    ));
}

/// Updates the window UI quad and camera when the window is resized.
fn handle_window_resize(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut window_quad: Query<
        (Entity, &mut DioxusUiResolution, &mut DioxusUiQuad, &Mesh3d),
        With<DioxusWindowUiQuad>,
    >,
    mut camera: Query<&mut Transform, With<DioxusWindowUiCamera>>,
    window: Single<&Window>,
    mut last_size: Local<UVec2>,
) {
    let wh = window.physical_size();
    if *last_size == UVec2::ZERO {
        *last_size = wh;
        return;
    }
    if wh != *last_size {
        let fov = std::f32::consts::PI / 4.0;
        let aspect = wh.x as f32 / wh.y as f32;
        let visible_height = wh.y as f32 / RESOLUTION_SCALE;
        let visible_width = visible_height * aspect;
        let distance = visible_height / (2.0 * (fov / 2.0).tan());

        *last_size = wh;

        for (entity, mut resolution, mut quad, mesh) in &mut window_quad {
            *resolution = DioxusUiResolution(wh.x, wh.y);
            // cleanup old images
            if let Some(old_handle) = quad.handle.take() {
                images.remove(&old_handle);
            }
            meshes.remove(mesh.id());
            let new_image = create_ui_texture(wh.x, wh.y);
            quad.handle = Some(images.add(new_image));
            commands.entity(entity).insert(Mesh3d(
                meshes.add(Rectangle::new(visible_width, visible_height)),
            ));
        }

        for mut transform in &mut camera {
            transform.translation.z = distance;
        }
    }
}
