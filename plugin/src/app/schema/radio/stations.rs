use std::sync::Arc;

use darkfi_serial::deserialize;
use parking_lot::Mutex;

use super::{
    back_shortcut, label, position_console_node, radio_layer, row_button, row_label, set_visible,
    short_endpoint, short_metadata, RADIO_BORDER, RADIO_CYAN, RADIO_MINT, SCALE,
};

use crate::{
    app::{node::create_menu, App},
    expr,
    plugin::radio::stations::{SavedStation, StationDirectory},
    prop::{PropertyAtomicGuard, PropertyFloat32, Role},
    scene::{SceneNodePtr, Slot},
    ui::Menu,
    util::i18n::I18nBabelFish,
};

pub(super) type SharedDirectory = Arc<Mutex<StationDirectory>>;

#[derive(Clone)]
pub(super) struct StationEditor {
    pub(super) layer: SceneNodePtr,
    pub(super) endpoint: SceneNodePtr,
    pub(super) name: SceneNodePtr,
    pub(super) feedback: SceneNodePtr,
    pub(super) target: Arc<Mutex<Option<String>>>,
}

impl StationEditor {
    fn open(&self, list: &SceneNodePtr, station: Option<&SavedStation>) {
        *self.target.lock() = station.map(|station| station.endpoint.clone());

        super::replace_endpoint_text(
            &self.endpoint,
            station.map(|station| station.endpoint.as_str()).unwrap_or_default(),
        );

        super::replace_endpoint_text(
            &self.name,
            station.map(|station| station.name.as_str()).unwrap_or_default(),
        );

        let atom = &mut PropertyAtomicGuard::none();

        self.feedback
            .set_property_str(
                atom,
                Role::App,
                "text",
                if station.is_some() { "EDIT SAVED STATION" } else { "ENTER OR PASTE AN ENDPOINT" },
            )
            .unwrap();

        set_visible(atom, list, false);
        set_visible(atom, &self.layer, true);
    }
}

fn station_items(directory: &StationDirectory) -> Vec<String> {
    directory
        .stations()
        .iter()
        .enumerate()
        .map(|(index, station)| {
            let name = if station.name.is_empty() {
                short_endpoint(&station.endpoint)
            } else {
                short_metadata(&station.name, 24)
            };

            format!("{:03}  {name}", index + 1)
        })
        .collect()
}

fn item_index(item: &str) -> Option<usize> {
    item.split_whitespace().next()?.parse::<usize>().ok()?.checked_sub(1)
}

fn refresh(menu: &SceneNodePtr, directory: &StationDirectory) {
    let atom = &mut PropertyAtomicGuard::none();

    let items = station_items(directory);

    let selected = items.get(directory.selected_index()).cloned().into_iter().collect();

    menu.get_property("items").unwrap().set_str_vec(atom, Role::App, items).unwrap();

    menu.get_property("role1_group").unwrap().set_str_vec(atom, Role::App, selected).unwrap();
}

pub(super) async fn make(
    app: &App,
    parent: &SceneNodePtr,
    console: SceneNodePtr,
    editor: StationEditor,
    selected: Arc<Mutex<String>>,
    directory: SharedDirectory,
    i18n_fish: &I18nBabelFish,
) -> SceneNodePtr {
    let atom = &mut PropertyAtomicGuard::none();

    let layer = radio_layer(app, parent, "stations", false).await;

    super::station_surfaces(
        app,
        &layer,
        &[
            (0.125, 0, 1, super::StationSurface::Feedback),
            (0.790, 0, 3, super::StationSurface::Primary),
            (0.790, 1, 3, super::StationSurface::Edit),
            (0.790, 2, 3, super::StationSurface::Standard),
            (0.890, 0, 3, super::StationSurface::Standard),
            (0.890, 1, 3, super::StationSurface::Primary),
            (0.890, 2, 3, super::StationSurface::Secondary),
        ],
    )
    .await;

    label(app, &layer, i18n_fish, "title", "SAVED STATIONS", 0., 22.).await;

    position_console_node(&layer, "title", 0.065);

    let feedback =
        label(app, &layer, i18n_fish, "feedback", "TAP TO SELECT / HOLD TO EDIT", 0., 11.).await;

    position_console_node(&layer, "feedback", 0.125);

    let node = create_menu("station_list");
    let rect = node.get_property("rect").unwrap();
    let cc = expr::Compiler::new();

    rect.set_default_expr(0, cc.compile("w * 0.06").unwrap()).unwrap();
    rect.set_default_expr(1, cc.compile("h * 0.18").unwrap()).unwrap();
    rect.set_default_expr(2, cc.compile("w * 0.88").unwrap()).unwrap();
    rect.set_default_expr(3, cc.compile("h * 0.54").unwrap()).unwrap();

    node.set_property_u32(atom, Role::App, "z_index", 1).unwrap();
    node.set_property_u32(atom, Role::App, "priority", 1).unwrap();

    node.get_property("font_size").unwrap().set_default_f32(0, 15. * SCALE).unwrap();

    node.get_property("padding")
        .unwrap()
        .set_default_f32_multi(&[14. * SCALE, 12. * SCALE])
        .unwrap();

    node.get_property("handle_padding").unwrap().set_default_f32(0, 35. * SCALE).unwrap();

    node.get_property("text_color").unwrap().set_default_f32_multi(&RADIO_MINT).unwrap();

    node.get_property("role1_color").unwrap().set_default_f32_multi(&RADIO_CYAN).unwrap();

    node.get_property("sep_color").unwrap().set_default_f32_multi(&RADIO_BORDER).unwrap();

    node.get_property("bg_color")
        .unwrap()
        .set_default_f32_multi(&[0.025, 0.065, 0.075, 0.85])
        .unwrap();

    node.set_property_f32(atom, Role::App, "fade_zone", 0.).unwrap();
    node.set_property_f32(atom, Role::App, "overscroll", 0.).unwrap();

    let (slot, selection) = Slot::new("radio_station_selected");
    node.register("select", slot).unwrap();

    let (slot, edit_active) = Slot::new("radio_station_edit_active");
    node.register("edit_active", slot).unwrap();

    let (slot, edit_done) = Slot::new("radio_station_edit_done");
    node.register("edit_done", slot).unwrap();

    let window_scale = PropertyFloat32::wrap(
        &app.sg_root.lookup_node("/setting").unwrap(),
        Role::Internal,
        "win.scale",
        0,
    )
    .unwrap();

    let menu = node
        .setup(|me| {
            Menu::new(
                me,
                window_scale,
                app.renderer.clone(),
                app.redraw_trigger.clone(),
                app.ex.clone(),
            )
        })
        .await;

    layer.link(menu.clone());

    refresh(&menu, &directory.lock());

    row_label(app, &layer, i18n_fish, "add_label", "ADD", 0., 13., 0, 3).await;
    row_label(app, &layer, i18n_fish, "edit_label", "EDIT", 0., 13., 1, 3).await;
    row_label(app, &layer, i18n_fish, "copy_label", "COPY", 0., 13., 2, 3).await;

    row_label(app, &layer, i18n_fish, "default_label", "DRK RADIO", 0., 13., 0, 3).await;
    row_label(app, &layer, i18n_fish, "done_label", "DONE", 0., 13., 1, 3).await;
    row_label(app, &layer, i18n_fish, "back_label", "BACK", 0., 13., 2, 3).await;

    let add = row_button(app, &layer, "add_btn", 0., 0, 3).await;
    let edit = row_button(app, &layer, "edit_btn", 0., 1, 3).await;
    let copy = row_button(app, &layer, "copy_btn", 0., 2, 3).await;

    let default = row_button(app, &layer, "default_btn", 0., 0, 3).await;
    let done = row_button(app, &layer, "done_btn", 0., 1, 3).await;
    let back = row_button(app, &layer, "back_btn", 0., 2, 3).await;

    for name in ["add_label", "edit_label", "copy_label", "add_btn", "edit_btn", "copy_btn"] {
        position_console_node(&layer, name, 0.79);
    }

    for name in ["default_label", "done_label", "back_label", "default_btn", "done_btn", "back_btn"]
    {
        position_console_node(&layer, name, 0.89);
    }

    back_shortcut(app, &layer, "/back_btn").await;

    let editing = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let selected_address = selected.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while copy.recv().await.is_ok() {
            let endpoint = selected_address.lock().clone();

            let atom = &mut PropertyAtomicGuard::none();

            if endpoint.is_empty() {
                message.set_property_str(atom, Role::App, "text", "NO STATION SELECTED").unwrap();

                continue
            }

            crate::util::clipboard::set(&endpoint);

            message.set_property_str(atom, Role::App, "text", "ENDPOINT COPIED").unwrap();
        }
    });

    app.tasks.lock().push(task);

    let edit_state = editing.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while edit_active.recv().await.is_ok() {
            edit_state.store(true, std::sync::atomic::Ordering::Release);

            let atom = &mut PropertyAtomicGuard::none();

            message
                .set_property_str(atom, Role::App, "text", "REMOVE OR REORDER / DONE TO SAVE")
                .unwrap();
        }
    });

    app.tasks.lock().push(task);

    let radio = app.radio.clone();
    let edit_state = editing.clone();
    let stations = directory.clone();
    let selected_address = selected.clone();
    let menu_node = menu.clone();
    let console_node = console.clone();
    let layer_node = layer.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while let Ok(data) = selection.recv().await {
            if edit_state.load(std::sync::atomic::Ordering::Acquire) {
                continue
            }

            let Ok(item) = deserialize::<String>(&data) else { continue };
            let Some(index) = item_index(&item) else { continue };

            if radio.is_active() {
                let atom = &mut PropertyAtomicGuard::none();

                message.set_property_str(atom, Role::App, "text", "STOP RADIO FIRST").unwrap();

                continue
            }

            let endpoint = {
                let mut current = stations.lock();
                let mut next = current.clone();

                if next.select(index).is_err() || next.save().is_err() {
                    let atom = &mut PropertyAtomicGuard::none();

                    message.set_property_str(atom, Role::App, "text", "SAVE FAILED").unwrap();

                    continue
                }

                let Some(station) = next.selected() else { continue };
                let endpoint = station.endpoint.clone();

                *current = next;

                refresh(&menu_node, &current);

                endpoint
            };

            *selected_address.lock() = endpoint;

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &layer_node, false);
            set_visible(atom, &console_node, true);
        }
    });

    app.tasks.lock().push(task);

    let edit_state = editing.clone();
    let menu_node = menu.clone();

    let task = app.ex.spawn(async move {
        while done.recv().await.is_ok() {
            if edit_state.load(std::sync::atomic::Ordering::Acquire) {
                let _ = menu_node.call_method("done_edit", vec![]).await;
            }
        }
    });

    app.tasks.lock().push(task);

    let edit_state = editing.clone();
    let stations = directory.clone();
    let menu_node = menu.clone();
    let selected_address = selected.clone();
    let radio = app.radio.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while edit_done.recv().await.is_ok() {
            let items = menu_node.get_property("items").unwrap().get_str_vec().unwrap();

            let order: Option<Vec<usize>> = items.iter().map(|item| item_index(item)).collect();

            let mut current = stations.lock();
            let mut next = current.clone();

            let saved = if let Some(order) = order {
                !radio.is_active() && next.apply_order(&order).is_ok() && next.save().is_ok()
            } else {
                false
            };

            if saved {
                *selected_address.lock() =
                    next.selected().map(|station| station.endpoint.clone()).unwrap_or_default();

                *current = next;
            }

            refresh(&menu_node, &current);

            edit_state.store(false, std::sync::atomic::Ordering::Release);

            let atom = &mut PropertyAtomicGuard::none();

            message
                .set_property_str(
                    atom,
                    Role::App,
                    "text",
                    if saved { "STATIONS SAVED" } else { "CHANGES NOT SAVED" },
                )
                .unwrap();
        }
    });

    app.tasks.lock().push(task);

    let edit_state = editing.clone();
    let radio = app.radio.clone();
    let layer_node = layer.clone();
    let editor_node = editor.clone();
    let message = feedback.clone();

    for (receiver, existing) in [(add, false), (edit, true)] {
        let edit_state = editing.clone();
        let radio = app.radio.clone();
        let layer_node = layer.clone();
        let editor = editor.clone();
        let stations = directory.clone();
        let message = feedback.clone();

        let task = app.ex.spawn(async move {
            while receiver.recv().await.is_ok() {
                if edit_state.load(std::sync::atomic::Ordering::Acquire) {
                    continue
                }

                if radio.is_active() {
                    let atom = &mut PropertyAtomicGuard::none();

                    message.set_property_str(atom, Role::App, "text", "STOP RADIO FIRST").unwrap();

                    continue
                }

                let station = if existing { stations.lock().selected().cloned() } else { None };

                if existing && station.is_none() {
                    let atom = &mut PropertyAtomicGuard::none();

                    message
                        .set_property_str(atom, Role::App, "text", "NO STATION SELECTED")
                        .unwrap();

                    continue
                }

                editor.open(&layer_node, station.as_ref());
            }
        });

        app.tasks.lock().push(task);
    }

    let edit_state = editing.clone();
    let radio = app.radio.clone();
    let stations = directory.clone();
    let selected_address = selected.clone();
    let menu_node = menu.clone();
    let console_node = console.clone();
    let layer_node = layer.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while default.recv().await.is_ok() {
            if edit_state.load(std::sync::atomic::Ordering::Acquire) {
                continue
            }

            if radio.is_active() {
                let atom = &mut PropertyAtomicGuard::none();

                message.set_property_str(atom, Role::App, "text", "STOP RADIO FIRST").unwrap();

                continue
            }

            let endpoint = {
                let mut current = stations.lock();
                let mut next = current.clone();

                if next.select_default().and_then(|_| next.save()).is_err() {
                    let atom = &mut PropertyAtomicGuard::none();

                    message.set_property_str(atom, Role::App, "text", "SAVE FAILED").unwrap();

                    continue
                }

                let Some(station) = next.selected() else { continue };

                let endpoint = station.endpoint.clone();

                *current = next;

                refresh(&menu_node, &current);

                endpoint
            };

            *selected_address.lock() = endpoint;

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &layer_node, false);
            set_visible(atom, &console_node, true);
        }
    });

    app.tasks.lock().push(task);

    let edit_state = editing;
    let menu_node = menu.clone();
    let layer_node = layer.clone();
    let message = feedback.clone();

    let task = app.ex.spawn(async move {
        while back.recv().await.is_ok() {
            if edit_state.swap(false, std::sync::atomic::Ordering::AcqRel) {
                let _ = menu_node.call_method("cancel_edit", vec![]).await;

                let atom = &mut PropertyAtomicGuard::none();

                message
                    .set_property_str(atom, Role::App, "text", "TAP TO SELECT / HOLD TO EDIT")
                    .unwrap();

                continue
            }

            let atom = &mut PropertyAtomicGuard::none();

            set_visible(atom, &layer_node, false);
            set_visible(atom, &console, true);
        }
    });

    app.tasks.lock().push(task);

    layer
}

pub(super) fn refresh_directory(layer: &SceneNodePtr, directory: &StationDirectory) {
    let menu = layer.lookup_node("/station_list").unwrap();

    refresh(&menu, directory);
}
